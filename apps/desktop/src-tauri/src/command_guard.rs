use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use thiserror::Error;
use uuid::Uuid;

use crate::db;
use crate::fs_guard::{FsGuardError, FsPolicyGuard};
use crate::scrubber::SecretScrubber;

const MAX_NESTED_PARSE_DEPTH: usize = 4;

#[derive(Debug, Error)]
pub enum CommandGuardError {
    #[error("Invalid command guard input: {0}")]
    InvalidInput(String),
    #[error("HITL approval request not found: {0}")]
    NotFound(String),
    #[error("HITL approval request '{0}' was already decided")]
    AlreadyDecided(String),
    #[error("Filesystem policy error: {0}")]
    FsPolicy(#[from] FsGuardError),
    #[error("NTFS ACL operation failed: {0}")]
    AclFailed(String),
    #[error("Database error: {0}")]
    Database(String),
}

impl From<rusqlite::Error> for CommandGuardError {
    fn from(value: rusqlite::Error) -> Self {
        Self::Database(value.to_string())
    }
}

impl From<db::DbError> for CommandGuardError {
    fn from(value: db::DbError) -> Self {
        Self::Database(value.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ShellDialect {
    PowerShell,
    Bash,
    Cmd,
}

impl ShellDialect {
    pub fn parse(raw: &str) -> Result<Self, CommandGuardError> {
        match raw {
            "powershell" => Ok(Self::PowerShell),
            "bash" => Ok(Self::Bash),
            "cmd" => Ok(Self::Cmd),
            other => Err(CommandGuardError::InvalidInput(format!(
                "unsupported shell dialect: {other}"
            ))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::PowerShell => "powershell",
            Self::Bash => "bash",
            Self::Cmd => "cmd",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CommandRiskLevel {
    Read = 0,
    Write = 1,
    Network = 2,
    Destructive = 3,
}

impl CommandRiskLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Network => "network",
            Self::Destructive => "destructive",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CommandAssessment {
    pub command: String,
    pub dialect: String,
    pub working_dir: Option<String>,
    pub effective_policy_tier: Option<String>,
    pub risk_level: String,
    pub decision: String,
    pub reasons: Vec<String>,
    pub detected_commands: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HitlApprovalRequest {
    pub id: String,
    pub actor: String,
    pub dialect: String,
    pub command: String,
    pub working_dir: Option<String>,
    pub risk_level: String,
    pub reasons: Vec<String>,
    pub status: String,
    pub decision_note: Option<String>,
    pub created_at: String,
    pub decided_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CommandSubmissionResult {
    pub assessment: CommandAssessment,
    pub approval: Option<HitlApprovalRequest>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NtfsAclStatus {
    pub supported: bool,
    pub policy_id: String,
    pub root_path: String,
    pub deny_delete_active: bool,
    pub details: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsUserIdentity {
    pub account_name: String,
    pub sid: String,
}

// -----------------------------------------------------------------------------
// Shell AST Representation & Lexer / Recursive-Descent Parser
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
enum RedirectionKind {
    Truncate,
    Append,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AstArg {
    text: String,
    was_quoted: bool,
    has_shell_expansion: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AstRedirection {
    kind: RedirectionKind,
    target: Option<AstArg>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AstCommand {
    /// Canonicalized command name (module/path prefixes stripped, backtick/backslash escapes resolved).
    command_name: String,
    /// Raw command token before normalization (used to scrub secrets before lowercasing & detect dynamic `$var`).
    raw_command_token: String,
    args: Vec<AstArg>,
    redirections: Vec<AstRedirection>,
    /// True if invoked via PowerShell call operator `&` or `.` on a dynamic expression.
    dynamic_invocation: bool,
}

#[derive(Debug, Clone)]
enum Token {
    Word {
        text: String,
        was_quoted: bool,
        has_shell_expansion: bool,
    },
    Separator,
    Pipe,
    RedirectTruncate,
    RedirectAppend,
    Subshell(String),
}

struct AstParseOutput {
    commands: Vec<AstCommand>,
    syntax_error: Option<String>,
}

#[derive(Debug, Clone)]
struct CandidatePath {
    raw: String,
    has_shell_expansion: bool,
}

fn tokenize_shell(input: &str, dialect: ShellDialect) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = input.chars().collect();
    let len = chars.len();
    let mut i = 0usize;
    let mut tokens: Vec<Token> = Vec::new();
    let mut cur_word = String::new();
    let mut cur_has_word = false;
    let mut cur_was_quoted = false;
    let mut cur_has_expansion = false;

    let flush_word = |tokens: &mut Vec<Token>,
                      cur_word: &mut String,
                      cur_has_word: &mut bool,
                      cur_was_quoted: &mut bool,
                      cur_has_expansion: &mut bool| {
        if *cur_has_word {
            tokens.push(Token::Word {
                text: std::mem::take(cur_word),
                was_quoted: *cur_was_quoted,
                has_shell_expansion: *cur_has_expansion,
            });
            *cur_has_word = false;
            *cur_was_quoted = false;
            *cur_has_expansion = false;
        }
    };

    while i < len {
        let ch = chars[i];

        // Line comments
        if ch == '#' && !cur_has_word && dialect != ShellDialect::Cmd {
            while i < len && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }

        // Whitespace
        if ch == ' ' || ch == '\t' || ch == '\r' {
            flush_word(
                &mut tokens,
                &mut cur_word,
                &mut cur_has_word,
                &mut cur_was_quoted,
                &mut cur_has_expansion,
            );
            i += 1;
            continue;
        }

        // Statement separators
        if ch == '\n' || ch == ';' {
            flush_word(
                &mut tokens,
                &mut cur_word,
                &mut cur_has_word,
                &mut cur_was_quoted,
                &mut cur_has_expansion,
            );
            tokens.push(Token::Separator);
            i += 1;
            continue;
        }

        // `&&` or `&`
        if ch == '&' {
            flush_word(
                &mut tokens,
                &mut cur_word,
                &mut cur_has_word,
                &mut cur_was_quoted,
                &mut cur_has_expansion,
            );
            if i + 1 < len && chars[i + 1] == '&' {
                tokens.push(Token::Separator);
                i += 2;
            } else if i + 1 < len && chars[i + 1] == '>' {
                if i + 2 < len && chars[i + 2] == '>' {
                    tokens.push(Token::RedirectAppend);
                    i += 3;
                } else {
                    tokens.push(Token::RedirectTruncate);
                    i += 2;
                }
            } else if dialect == ShellDialect::PowerShell {
                // PowerShell call operator `&` stays a word so AST recognizes `& 'rm'` or `& $cmd`.
                tokens.push(Token::Word {
                    text: "&".to_string(),
                    was_quoted: false,
                    has_shell_expansion: false,
                });
                i += 1;
            } else {
                // Cmd `&` chains commands; Bash `&` backgrounds command -> both separate commands.
                tokens.push(Token::Separator);
                i += 1;
            }
            continue;
        }

        // `||` or `|`
        if ch == '|' {
            flush_word(
                &mut tokens,
                &mut cur_word,
                &mut cur_has_word,
                &mut cur_was_quoted,
                &mut cur_has_expansion,
            );
            if i + 1 < len && chars[i + 1] == '|' {
                tokens.push(Token::Separator);
                i += 2;
            } else {
                tokens.push(Token::Pipe);
                i += 1;
            }
            continue;
        }

        // Redirections: `>`, `>>`, `>|`, and prefixed `1>`, `2>`, `*>`
        if ch == '>' {
            if cur_has_word && matches!(cur_word.as_str(), "1" | "2" | "*") {
                cur_word.clear();
                cur_has_word = false;
                cur_was_quoted = false;
                cur_has_expansion = false;
            } else {
                flush_word(
                    &mut tokens,
                    &mut cur_word,
                    &mut cur_has_word,
                    &mut cur_was_quoted,
                    &mut cur_has_expansion,
                );
            }
            if i + 1 < len && chars[i + 1] == '>' {
                tokens.push(Token::RedirectAppend);
                i += 2;
            } else if i + 1 < len && chars[i + 1] == '|' {
                tokens.push(Token::RedirectTruncate);
                i += 2;
            } else {
                tokens.push(Token::RedirectTruncate);
                i += 1;
            }
            continue;
        }

        // Command substitution `$(...)` (PowerShell / Bash)
        if ch == '$' && dialect != ShellDialect::Cmd && i + 1 < len && chars[i + 1] == '(' {
            let (inner, next_i) = read_balanced_group(&chars, i + 2, '(', ')', dialect)?;
            tokens.push(Token::Subshell(inner));
            i = next_i;
            continue;
        }

        // PowerShell scriptblocks `{ ... }` MUST be parsed recursively so
        // `Get-ChildItem | Where-Object { Remove-Item notes.md }` is never treated as read-only!
        if ch == '{' && dialect == ShellDialect::PowerShell {
            flush_word(
                &mut tokens,
                &mut cur_word,
                &mut cur_has_word,
                &mut cur_was_quoted,
                &mut cur_has_expansion,
            );
            let (inner, next_i) = read_balanced_group(&chars, i + 1, '{', '}', dialect)?;
            tokens.push(Token::Subshell(inner));
            i = next_i;
            continue;
        }
        if ch == '}' && dialect == ShellDialect::PowerShell {
            return Err("unexpected '}' in PowerShell scriptblock".to_string());
        }

        // Bash command groups `{ cmd; }` (standalone `{` or `}` token)
        if dialect == ShellDialect::Bash && !cur_has_word && (ch == '{' || ch == '}') {
            let next_is_sep =
                i + 1 >= len || matches!(chars[i + 1], ' ' | '\t' | '\r' | '\n' | ';' | '|' | '&');
            if next_is_sep {
                tokens.push(Token::Separator);
                i += 1;
                continue;
            }
        }

        // Standalone subshell / grouping `(...)`
        if ch == '(' && !cur_has_word {
            let (inner, next_i) = read_balanced_group(&chars, i + 1, '(', ')', dialect)?;
            tokens.push(Token::Subshell(inner));
            i = next_i;
            continue;
        }

        // Bash backtick command substitution `` `...` ``
        if ch == '`' && dialect == ShellDialect::Bash {
            let start = i + 1;
            i += 1;
            let mut inner = String::new();
            let mut closed = false;
            while i < len {
                if chars[i] == '\\' && i + 1 < len {
                    inner.push(chars[i + 1]);
                    i += 2;
                    continue;
                }
                if chars[i] == '`' {
                    closed = true;
                    i += 1;
                    break;
                }
                inner.push(chars[i]);
                i += 1;
            }
            if !closed {
                return Err(format!(
                    "unterminated backtick command substitution at offset {start}"
                ));
            }
            tokens.push(Token::Subshell(inner));
            continue;
        }

        // Single-quoted literal string — ONLY in PowerShell and Bash!
        // Cmd does NOT treat `'` as a quoting character (`echo ' & del notes.md & echo '` executes `del`).
        if ch == '\'' && dialect != ShellDialect::Cmd {
            cur_has_word = true;
            cur_was_quoted = true;
            i += 1;
            let mut closed = false;
            while i < len {
                if chars[i] == '\'' {
                    if dialect == ShellDialect::PowerShell && i + 1 < len && chars[i + 1] == '\'' {
                        cur_word.push('\'');
                        i += 2;
                        continue;
                    }
                    closed = true;
                    i += 1;
                    break;
                }
                cur_word.push(chars[i]);
                i += 1;
            }
            if !closed {
                return Err("unterminated single-quoted string".to_string());
            }
            continue;
        }

        // Double-quoted string (detecting embedded `$(...)`, Bash backticks, and variable/wildcard expansion)
        if ch == '"' {
            cur_has_word = true;
            cur_was_quoted = true;
            i += 1;
            let mut closed = false;
            while i < len {
                let c = chars[i];
                if dialect == ShellDialect::PowerShell && c == '`' && i + 1 < len {
                    cur_word.push(chars[i + 1]);
                    i += 2;
                    continue;
                }
                if dialect == ShellDialect::Bash && c == '\\' && i + 1 < len {
                    let next = chars[i + 1];
                    if matches!(next, '$' | '`' | '"' | '\\' | '\n') {
                        if next != '\n' {
                            cur_word.push(next);
                        }
                        i += 2;
                        continue;
                    }
                    // POSIX Bash keeps literal backslash inside double quotes for all other chars
                    // (which also preserves Windows paths like "C:\Users\..." in Git Bash/WSL).
                    cur_word.push('\\');
                    i += 1;
                    continue;
                }
                if c == '$' && dialect != ShellDialect::Cmd && i + 1 < len && chars[i + 1] == '(' {
                    let (inner, next_i) = read_balanced_group(&chars, i + 2, '(', ')', dialect)?;
                    tokens.push(Token::Subshell(inner));
                    cur_has_expansion = true;
                    i = next_i;
                    continue;
                }
                if c == '`' && dialect == ShellDialect::Bash {
                    i += 1;
                    let mut inner = String::new();
                    let mut bt_closed = false;
                    while i < len {
                        if chars[i] == '`' {
                            bt_closed = true;
                            i += 1;
                            break;
                        }
                        inner.push(chars[i]);
                        i += 1;
                    }
                    if !bt_closed {
                        return Err("unterminated backtick inside double quotes".to_string());
                    }
                    tokens.push(Token::Subshell(inner));
                    cur_has_expansion = true;
                    continue;
                }
                if c == '"' {
                    closed = true;
                    i += 1;
                    break;
                }
                // Detect unescaped shell variable/wildcard expansion inside double quotes
                if (dialect != ShellDialect::Cmd && c == '$')
                    || (dialect == ShellDialect::Cmd && matches!(c, '%' | '!' | '*' | '?'))
                {
                    cur_has_expansion = true;
                }
                cur_word.push(c);
                i += 1;
            }
            if !closed {
                return Err("unterminated double-quoted string".to_string());
            }
            continue;
        }

        // PowerShell backtick escape outside quotes (defeats `Re`move-I`tem` obfuscation!)
        if ch == '`' && dialect == ShellDialect::PowerShell {
            if i + 1 < len {
                let next = chars[i + 1];
                if next == '\n' || next == '\r' {
                    i += 2;
                    continue;
                }
                cur_has_word = true;
                cur_word.push(next);
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }

        // Bash backslash escape outside quotes (defeats `\rm` / `r\m` obfuscation!)
        if ch == '\\' && dialect == ShellDialect::Bash && i + 1 < len {
            cur_has_word = true;
            cur_word.push(chars[i + 1]);
            i += 2;
            continue;
        }

        // Cmd caret escape outside quotes (defeats `d^e^l` obfuscation!)
        if ch == '^' && dialect == ShellDialect::Cmd && i + 1 < len {
            cur_has_word = true;
            cur_word.push(chars[i + 1]);
            i += 2;
            continue;
        }

        // Detect unquoted shell variable, tilde, or wildcard expansion
        if (dialect != ShellDialect::Cmd && matches!(ch, '$' | '*' | '?' | '['))
            || (dialect != ShellDialect::Cmd && ch == '~' && cur_word.is_empty())
            || (dialect == ShellDialect::Cmd && matches!(ch, '%' | '!' | '*' | '?'))
        {
            cur_has_expansion = true;
        }

        cur_has_word = true;
        cur_word.push(ch);
        i += 1;
    }

    flush_word(
        &mut tokens,
        &mut cur_word,
        &mut cur_has_word,
        &mut cur_was_quoted,
        &mut cur_has_expansion,
    );
    Ok(tokens)
}

fn read_balanced_group(
    chars: &[char],
    start: usize,
    open: char,
    close: char,
    dialect: ShellDialect,
) -> Result<(String, usize), String> {
    let mut i = start;
    let mut depth = 1usize;
    let mut out = String::new();
    let mut in_single = false;
    let mut in_double = false;

    while i < chars.len() {
        let ch = chars[i];
        if in_single {
            if ch == '\'' {
                if dialect == ShellDialect::PowerShell
                    && i + 1 < chars.len()
                    && chars[i + 1] == '\''
                {
                    out.push('\'');
                    out.push('\'');
                    i += 2;
                    continue;
                }
                in_single = false;
            }
            out.push(ch);
            i += 1;
            continue;
        }
        if in_double {
            if dialect == ShellDialect::PowerShell && ch == '`' && i + 1 < chars.len() {
                out.push(ch);
                out.push(chars[i + 1]);
                i += 2;
                continue;
            }
            if dialect == ShellDialect::Bash && ch == '\\' && i + 1 < chars.len() {
                out.push(ch);
                out.push(chars[i + 1]);
                i += 2;
                continue;
            }
            if ch == '"' {
                in_double = false;
            }
            out.push(ch);
            i += 1;
            continue;
        }

        // Single quotes only quote in PowerShell and Bash, never in Cmd!
        if ch == '\'' && dialect != ShellDialect::Cmd {
            in_single = true;
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == '"' {
            in_double = true;
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == open {
            depth += 1;
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == close {
            depth -= 1;
            if depth == 0 {
                return Ok((out, i + 1));
            }
            out.push(ch);
            i += 1;
            continue;
        }
        out.push(ch);
        i += 1;
    }

    Err(format!("unterminated '{open}...{close}' group"))
}

fn parse_ast(input: &str, dialect: ShellDialect, depth: usize) -> AstParseOutput {
    if depth > MAX_NESTED_PARSE_DEPTH {
        return AstParseOutput {
            commands: Vec::new(),
            syntax_error: Some("max_nested_command_depth_exceeded".to_string()),
        };
    }

    let tokens = match tokenize_shell(input, dialect) {
        Ok(toks) => toks,
        Err(err) => {
            return AstParseOutput {
                commands: Vec::new(),
                syntax_error: Some(err),
            };
        }
    };

    let mut commands: Vec<AstCommand> = Vec::new();
    let mut syntax_error: Option<String> = None;

    let mut cur_words: Vec<AstArg> = Vec::new();
    let mut cur_redirs: Vec<AstRedirection> = Vec::new();
    let mut pending_redir: Option<RedirectionKind> = None;

    let finalize_cmd = |words: &mut Vec<AstArg>,
                        redirs: &mut Vec<AstRedirection>,
                        commands: &mut Vec<AstCommand>| {
        if words.is_empty() && redirs.is_empty() {
            return;
        }

        let mut drained = std::mem::take(words);
        let drained_redirs = std::mem::take(redirs);

        // Skip leading Bash env assignments like `FOO=bar rm file`
        let mut start_idx = 0usize;
        if dialect == ShellDialect::Bash {
            while start_idx < drained.len() {
                let tok = &drained[start_idx];
                if !tok.was_quoted && is_env_assignment(&tok.text) {
                    start_idx += 1;
                } else {
                    break;
                }
            }
        }

        if start_idx >= drained.len() {
            if !drained_redirs.is_empty() {
                commands.push(AstCommand {
                    command_name: "<redirect>".to_string(),
                    raw_command_token: "<redirect>".to_string(),
                    args: Vec::new(),
                    redirections: drained_redirs,
                    dynamic_invocation: false,
                });
            }
            return;
        }

        // Unwrap PowerShell call operator `&` or dot-sourcing `.`
        let mut dynamic_invocation = false;
        let first_word = &drained[start_idx].text;
        if dialect == ShellDialect::PowerShell && matches!(first_word.as_str(), "&" | ".") {
            start_idx += 1;
            if start_idx >= drained.len() {
                commands.push(AstCommand {
                    command_name: "<dynamic>".to_string(),
                    raw_command_token: first_word.clone(),
                    args: Vec::new(),
                    redirections: drained_redirs,
                    dynamic_invocation: true,
                });
                return;
            }
            let target = &drained[start_idx];
            if target.text.starts_with('$')
                || target.text.contains('+')
                || target.has_shell_expansion
            {
                dynamic_invocation = true;
            }
        }

        // Unwrap `sudo`, `env`, `command`, `nohup`, `time` wrappers
        while start_idx + 1 < drained.len() {
            let norm = normalize_command_name(&drained[start_idx].text);
            if matches!(norm.as_str(), "sudo" | "env" | "command" | "nohup" | "time") {
                start_idx += 1;
                while start_idx < drained.len() && drained[start_idx].text.starts_with('-') {
                    start_idx += 1;
                }
            } else {
                break;
            }
        }

        if start_idx >= drained.len() {
            return;
        }

        let raw_arg = drained.remove(start_idx);
        let args: Vec<AstArg> = drained.into_iter().skip(start_idx).collect();
        if raw_arg.text.starts_with('$') || raw_arg.has_shell_expansion {
            dynamic_invocation = true;
        }
        let command_name = normalize_command_name(&raw_arg.text);

        commands.push(AstCommand {
            command_name,
            raw_command_token: raw_arg.text,
            args,
            redirections: drained_redirs,
            dynamic_invocation,
        });
    };

    for token in tokens {
        match token {
            Token::Subshell(inner) => {
                let nested = parse_ast(&inner, dialect, depth + 1);
                if nested.syntax_error.is_some() && syntax_error.is_none() {
                    syntax_error = nested.syntax_error;
                }
                commands.extend(nested.commands);
            }
            Token::Separator | Token::Pipe => {
                if let Some(kind) = pending_redir.take() {
                    cur_redirs.push(AstRedirection { kind, target: None });
                }
                finalize_cmd(&mut cur_words, &mut cur_redirs, &mut commands);
            }
            Token::RedirectTruncate => {
                pending_redir = Some(RedirectionKind::Truncate);
            }
            Token::RedirectAppend => {
                pending_redir = Some(RedirectionKind::Append);
            }
            Token::Word {
                text,
                was_quoted,
                has_shell_expansion,
            } => {
                let arg = AstArg {
                    text,
                    was_quoted,
                    has_shell_expansion,
                };
                if let Some(kind) = pending_redir.take() {
                    cur_redirs.push(AstRedirection {
                        kind,
                        target: Some(arg),
                    });
                } else {
                    cur_words.push(arg);
                }
            }
        }
    }

    if let Some(kind) = pending_redir.take() {
        cur_redirs.push(AstRedirection { kind, target: None });
    }
    finalize_cmd(&mut cur_words, &mut cur_redirs, &mut commands);

    // Recursively unpack nested shells: `bash -c "..."`, `cmd /c "..."`, `pwsh -Command "..."`
    let mut expanded_nested: Vec<AstCommand> = Vec::new();
    for cmd in &commands {
        if let Some((nested_dialect, inner_script)) = extract_nested_shell_script(cmd) {
            let nested = parse_ast(&inner_script, nested_dialect, depth + 1);
            if nested.syntax_error.is_some() && syntax_error.is_none() {
                syntax_error = nested.syntax_error;
            }
            expanded_nested.extend(nested.commands);
        }
    }
    commands.extend(expanded_nested);

    AstParseOutput {
        commands,
        syntax_error,
    }
}

fn is_env_assignment(token: &str) -> bool {
    let Some((name, _)) = token.split_once('=') else {
        return false;
    };
    !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !name.chars().next().unwrap_or('0').is_ascii_digit()
}

fn normalize_command_name(raw: &str) -> String {
    let trimmed = raw.trim();
    // Preserve .NET static calls like `[System.IO.File]::Delete`
    if trimmed.starts_with('[') && trimmed.contains("::") {
        return trimmed.to_ascii_lowercase();
    }
    // Strip path or PowerShell module prefix (`C:\Windows\System32\cmd.exe`, `/bin/rm`, `Microsoft.PowerShell.Management\Remove-Item`)
    let base = trimmed
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(trimmed)
        .to_ascii_lowercase();
    for ext in [".exe", ".cmd", ".bat", ".ps1", ".com"] {
        if let Some(stripped) = base.strip_suffix(ext) {
            return stripped.to_string();
        }
    }
    base
}

fn extract_nested_shell_script(cmd: &AstCommand) -> Option<(ShellDialect, String)> {
    match cmd.command_name.as_str() {
        "powershell" | "pwsh" => {
            for (idx, arg) in cmd.args.iter().enumerate() {
                let lower = arg.text.to_ascii_lowercase();
                if matches!(lower.as_str(), "-c" | "-command" | "/c") {
                    let rest: Vec<&str> = cmd
                        .args
                        .get(idx + 1..)?
                        .iter()
                        .map(|a| a.text.as_str())
                        .collect();
                    let joined = rest.join(" ");
                    if !joined.is_empty() {
                        return Some((ShellDialect::PowerShell, joined));
                    }
                }
            }
            None
        }
        "bash" | "sh" | "zsh" => {
            for (idx, arg) in cmd.args.iter().enumerate() {
                if arg.text == "-c" || arg.text == "-lc" {
                    if let Some(script) = cmd.args.get(idx + 1) {
                        return Some((ShellDialect::Bash, script.text.clone()));
                    }
                }
            }
            None
        }
        "cmd" => {
            for (idx, arg) in cmd.args.iter().enumerate() {
                let lower = arg.text.to_ascii_lowercase();
                if matches!(lower.as_str(), "/c" | "/k") {
                    let rest: Vec<&str> = cmd
                        .args
                        .get(idx + 1..)?
                        .iter()
                        .map(|a| a.text.as_str())
                        .collect();
                    let joined = rest.join(" ");
                    if !joined.is_empty() {
                        return Some((ShellDialect::Cmd, joined));
                    }
                }
            }
            None
        }
        _ => None,
    }
}

/// Scrubs a raw token BEFORE lowercasing/normalization so case-sensitive vault secrets
/// are always matched and redacted by `SecretScrubber`.
fn scrub_token_for_output(
    scrubber: &SecretScrubber,
    raw: &str,
    normalized_fallback: &str,
) -> String {
    let raw_scrub = scrubber.scrub(raw);
    if raw_scrub.redaction_count > 0 {
        raw_scrub.scrubbed_text
    } else {
        scrubber.scrub(normalized_fallback).scrubbed_text
    }
}

fn extract_candidate_paths_from_arg(arg: &AstArg, dialect: ShellDialect) -> Vec<CandidatePath> {
    let text = arg.text.as_str();
    if text.is_empty() || text.contains("://") {
        return Vec::new();
    }

    let mut out = Vec::new();

    // 1. Plain operand (not starting with `-` or `/`), or Unix absolute path
    let is_unix_path =
        (dialect == ShellDialect::Bash && text.starts_with('/')) || looks_like_unix_path(text);
    if (!text.starts_with('-') && !text.starts_with('/')) || is_unix_path {
        out.push(CandidatePath {
            raw: text.to_string(),
            has_shell_expansion: arg.has_shell_expansion,
        });
        return out;
    }

    // 2. Option with `=` value (e.g. `--target-directory=/work/ro`, `-o=/work/ro/file`, `/out=C:\ro`)
    if let Some((_, rhs)) = text.split_once('=') {
        if !rhs.is_empty() && !rhs.contains("://") {
            out.push(CandidatePath {
                raw: rhs.to_string(),
                has_shell_expansion: arg.has_shell_expansion,
            });
        }
        return out;
    }

    // 3. PowerShell / Cmd option with `:` value (e.g. `-Path:C:\ro\file`, `/OUT:C:\ro\file`)
    if let Some((_, rhs)) = text.split_once(':') {
        if !rhs.is_empty() && !rhs.contains("://") {
            out.push(CandidatePath {
                raw: rhs.to_string(),
                has_shell_expansion: arg.has_shell_expansion,
            });
        }
        return out;
    }

    // 4. Glued short option with attached path value (e.g. `-o/work/ro/out`, `-t/work/ro`, `-C/work/ro`)
    if text.starts_with('-') && !text.starts_with("--") && text.len() > 2 {
        let mut chars = text.chars();
        let _dash = chars.next();
        let flag = chars.next().unwrap_or_default();
        let rest = &text[2..];
        let path_flag = matches!(
            flag,
            'o' | 'O' | 't' | 'T' | 'f' | 'd' | 'D' | 'C' | 'I' | 'W'
        );
        let looks_like_path = rest.contains('/')
            || rest.contains('\\')
            || rest.contains(':')
            || rest.starts_with('.')
            || rest.starts_with('~');
        if (path_flag || looks_like_path) && !rest.contains("://") {
            out.push(CandidatePath {
                raw: rest.to_string(),
                has_shell_expansion: arg.has_shell_expansion,
            });
        }
    }

    out
}

// -----------------------------------------------------------------------------
// Command Risk Classifier & Policy Guard
// -----------------------------------------------------------------------------

struct ClassificationResult {
    risk: CommandRiskLevel,
    catastrophic: bool,
    has_delete_or_truncate: bool,
    has_unbacked_overwrite_or_move: bool,
    has_overwrite_redirect: bool,
    has_subtree_mutation: bool,
    operates_on_cwd_subtree: bool,
    has_unknown_command: bool,
    reasons: Vec<String>,
    detected_commands: Vec<String>,
    candidate_paths: Vec<CandidatePath>,
}

fn classify_ast(
    input: &str,
    dialect: ShellDialect,
    scrubber: &SecretScrubber,
) -> ClassificationResult {
    let parsed = parse_ast(input, dialect, 0);
    let mut risk = CommandRiskLevel::Read;
    let mut catastrophic = false;
    let mut has_delete_or_truncate = false;
    let mut has_unbacked_overwrite_or_move = false;
    let mut has_overwrite_redirect = false;
    let mut has_subtree_mutation = false;
    let mut operates_on_cwd_subtree = false;
    let mut has_unknown_command = false;
    let mut reasons: BTreeSet<String> = BTreeSet::new();
    let mut detected_commands: BTreeSet<String> = BTreeSet::new();
    let mut candidate_paths: Vec<CandidatePath> = Vec::new();

    if let Some(err) = parsed.syntax_error {
        risk = CommandRiskLevel::Destructive;
        catastrophic = true;
        let safe_err = scrubber.scrub(&err).scrubbed_text;
        reasons.insert(format!("unparseable_command:{safe_err}"));
    }

    if parsed.commands.is_empty() && reasons.is_empty() {
        reasons.insert("empty_command".to_string());
    }

    // Detect PowerShell .NET static calls anywhere in raw input as defense-in-depth
    let lower_input = input.to_ascii_lowercase();
    if lower_input.contains("::delete(") || lower_input.contains("::delete (") {
        risk = CommandRiskLevel::Destructive;
        has_delete_or_truncate = true;
        has_subtree_mutation = true;
        reasons.insert("dotnet_destructive_call:delete".to_string());
    }
    if lower_input.contains("::move(") || lower_input.contains("::move (") {
        risk = CommandRiskLevel::Destructive;
        has_unbacked_overwrite_or_move = true;
        has_subtree_mutation = true;
        reasons.insert("dotnet_destructive_call:move".to_string());
    }
    if lower_input.contains("::writeall") || lower_input.contains("::create(") {
        risk = risk.max(CommandRiskLevel::Write);
        has_unbacked_overwrite_or_move = true;
        reasons.insert("dotnet_file_write".to_string());
    }
    if lower_input.contains("webclient") || lower_input.contains("httpclient") {
        risk = risk.max(CommandRiskLevel::Network);
        reasons.insert("dotnet_network_client".to_string());
    }

    for cmd in &parsed.commands {
        let safe_cmd_name =
            scrub_token_for_output(scrubber, &cmd.raw_command_token, &cmd.command_name);
        detected_commands.insert(safe_cmd_name.clone());

        // Collect potential filesystem path arguments (including option-bound values) & redirection targets
        for arg in &cmd.args {
            candidate_paths.extend(extract_candidate_paths_from_arg(arg, dialect));
        }
        for redir in &cmd.redirections {
            if let Some(ref target) = redir.target {
                candidate_paths.push(CandidatePath {
                    raw: target.text.clone(),
                    has_shell_expansion: target.has_shell_expansion,
                });
            }
            match redir.kind {
                RedirectionKind::Truncate => {
                    has_overwrite_redirect = true;
                    has_unbacked_overwrite_or_move = true;
                    risk = risk.max(CommandRiskLevel::Write);
                    reasons.insert("redirect_overwrite_truncate".to_string());
                    // `: > file`, `"" > file`, `$null > file`, `echo -n > file` => truncate-to-zero!
                    if matches!(cmd.command_name.as_str(), ":" | "<redirect>" | "$null")
                        || (cmd.command_name == "echo"
                            && cmd.args.iter().all(|a| a.text == "-n" || a.text.is_empty()))
                    {
                        risk = CommandRiskLevel::Destructive;
                        has_delete_or_truncate = true;
                        reasons.insert("truncate_to_zero_redirect".to_string());
                    }
                }
                RedirectionKind::Append => {
                    risk = risk.max(CommandRiskLevel::Write);
                    reasons.insert("redirect_append".to_string());
                }
            }
        }

        if cmd.dynamic_invocation {
            risk = CommandRiskLevel::Destructive;
            has_delete_or_truncate = true;
            has_subtree_mutation = true;
            let safe_raw = scrubber.scrub(&cmd.raw_command_token).scrubbed_text;
            reasons.insert(format!("dynamic_command_invocation:{safe_raw}"));
            continue;
        }

        let name = cmd.command_name.as_str();
        let raw_args: Vec<&str> = cmd.args.iter().map(|a| a.text.as_str()).collect();
        let lower_args: Vec<String> = cmd
            .args
            .iter()
            .map(|a| a.text.to_ascii_lowercase())
            .collect();

        // Check PowerShell -EncodedCommand / dynamic eval flags
        if matches!(name, "powershell" | "pwsh") {
            if lower_args.iter().any(|a| {
                matches!(
                    a.as_str(),
                    "-e" | "-ec" | "-enc" | "-encodedcommand" | "/e" | "/enc"
                )
            }) {
                risk = CommandRiskLevel::Destructive;
                catastrophic = true;
                has_delete_or_truncate = true;
                has_subtree_mutation = true;
                reasons.insert("encoded_powershell_command".to_string());
                continue;
            }
            if lower_args
                .windows(2)
                .any(|w| matches!(w[0].as_str(), "-c" | "-command") && w[1].starts_with('$'))
            {
                risk = CommandRiskLevel::Destructive;
                has_delete_or_truncate = true;
                has_subtree_mutation = true;
                reasons.insert("dynamic_nested_shell".to_string());
                continue;
            }
        }

        // Dynamic eval builtins
        if matches!(name, "iex" | "invoke-expression" | "eval" | "xargs") {
            risk = CommandRiskLevel::Destructive;
            has_delete_or_truncate = true;
            has_subtree_mutation = true;
            reasons.insert(format!("dynamic_eval:{name}"));
            continue;
        }

        // Catastrophic disk / OS / volume commands (hard-blocked regardless of folder policy!)
        if matches!(
            name,
            "format-volume"
                | "clear-disk"
                | "initialize-disk"
                | "remove-partition"
                | "diskpart"
                | "format"
                | "mkfs"
                | "fdisk"
                | "parted"
                | "dd"
                | "bcdedit"
                | "stop-computer"
                | "restart-computer"
                | "shutdown"
                | "reboot"
        ) || name.starts_with("mkfs.")
            || name.starts_with("format-")
        {
            risk = CommandRiskLevel::Destructive;
            catastrophic = true;
            has_delete_or_truncate = true;
            has_subtree_mutation = true;
            reasons.insert(format!("catastrophic_command:{name}"));
            continue;
        }

        // Destructive filesystem / deletion / truncation commands
        if matches!(
            name,
            "remove-item"
                | "ri"
                | "rm"
                | "rmdir"
                | "del"
                | "erase"
                | "rd"
                | "unlink"
                | "shred"
                | "wipe"
                | "srm"
                | "clear-content"
                | "clc"
                | "clear-item"
                | "cli"
                | "truncate"
        ) {
            risk = CommandRiskLevel::Destructive;
            has_delete_or_truncate = true;
            has_subtree_mutation = true;
            if cmd.args.is_empty() {
                operates_on_cwd_subtree = true;
            }
            reasons.insert(format!("destructive_command:{name}"));
            // Deleting filesystem root (`rm -rf /`, `del C:\`) is catastrophic!
            if lower_args
                .iter()
                .any(|a| matches!(a.as_str(), "/" | "/*" | "c:\\" | "c:/" | "\\"))
            {
                catastrophic = true;
                reasons.insert("catastrophic_root_delete".to_string());
            }
            continue;
        }

        // Context-sensitive commands
        match name {
            "git" => {
                classify_git_command(
                    &raw_args,
                    &lower_args,
                    scrubber,
                    &mut risk,
                    &mut has_delete_or_truncate,
                    &mut has_unbacked_overwrite_or_move,
                    &mut has_subtree_mutation,
                    &mut operates_on_cwd_subtree,
                    &mut reasons,
                );
                continue;
            }
            "find" => {
                if lower_args.iter().any(|a| {
                    matches!(
                        a.as_str(),
                        "-delete" | "-exec" | "-execdir" | "-ok" | "-okdir"
                    )
                }) {
                    risk = CommandRiskLevel::Destructive;
                    has_delete_or_truncate = true;
                    has_subtree_mutation = true;
                    operates_on_cwd_subtree = true;
                    reasons.insert("destructive_find_action".to_string());
                } else if lower_args
                    .iter()
                    .any(|a| matches!(a.as_str(), "-fprint" | "-fprint0" | "-fprintf" | "-fls"))
                {
                    risk = risk.max(CommandRiskLevel::Write);
                    has_unbacked_overwrite_or_move = true;
                    reasons.insert("write_find_output".to_string());
                } else {
                    reasons.insert("read_command:find".to_string());
                }
                continue;
            }
            "sort" => {
                if lower_args
                    .iter()
                    .any(|a| a.starts_with("--compress-program"))
                {
                    risk = CommandRiskLevel::Destructive;
                    has_delete_or_truncate = true;
                    reasons.insert("destructive_sort_compress_program".to_string());
                } else if sort_writes_output_file(&lower_args) {
                    risk = risk.max(CommandRiskLevel::Write);
                    has_unbacked_overwrite_or_move = true;
                    has_delete_or_truncate = true;
                    reasons.insert("write_command:sort_output".to_string());
                } else {
                    reasons.insert("read_command:sort".to_string());
                }
                continue;
            }
            "uniq" => {
                let positional_count = lower_args
                    .iter()
                    .filter(|a| !a.starts_with('-') || a.as_str() == "-")
                    .count();
                if positional_count >= 2 {
                    risk = risk.max(CommandRiskLevel::Write);
                    has_unbacked_overwrite_or_move = true;
                    reasons.insert("write_command:uniq_output".to_string());
                } else {
                    reasons.insert("read_command:uniq".to_string());
                }
                continue;
            }
            "rustc" => {
                if raw_args.len() == 1
                    && matches!(raw_args[0], "--version" | "-V" | "--help" | "-h")
                {
                    reasons.insert("read_command:rustc".to_string());
                } else {
                    risk = risk.max(CommandRiskLevel::Write);
                    has_unbacked_overwrite_or_move = true;
                    reasons.insert("write_command:rustc".to_string());
                }
                continue;
            }
            "rg" => {
                if lower_args
                    .iter()
                    .any(|a| a == "--pre" || a.starts_with("--pre="))
                {
                    risk = CommandRiskLevel::Destructive;
                    has_delete_or_truncate = true;
                    reasons.insert("destructive_rg_preprocessor".to_string());
                } else {
                    reasons.insert("read_command:rg".to_string());
                }
                continue;
            }
            "date" | "get-date" => {
                if lower_args
                    .iter()
                    .any(|a| matches!(a.as_str(), "-s" | "--set") || a.starts_with("--set="))
                {
                    risk = risk.max(CommandRiskLevel::Write);
                    reasons.insert(format!("write_command:{name}"));
                } else {
                    reasons.insert(format!("read_command:{name}"));
                }
                continue;
            }
            "hostname" => {
                let sets_hostname = lower_args
                    .iter()
                    .any(|a| !a.starts_with('-') || matches!(a.as_str(), "-b" | "-f" | "--file"));
                if sets_hostname {
                    risk = risk.max(CommandRiskLevel::Write);
                    reasons.insert("write_command:hostname".to_string());
                } else {
                    reasons.insert("read_command:hostname".to_string());
                }
                continue;
            }
            "icacls" | "takeown" | "cacls" => {
                if lower_args.iter().any(|a| {
                    a.starts_with("/deny")
                        || a.starts_with("/remove")
                        || a.starts_with("/reset")
                        || a.starts_with("/grant")
                        || a.starts_with("/setowner")
                        || a.starts_with("/restore")
                }) || name == "takeown"
                {
                    risk = CommandRiskLevel::Destructive;
                    has_delete_or_truncate = true;
                    has_subtree_mutation = true;
                    reasons.insert(format!("acl_modification:{name}"));
                } else {
                    reasons.insert(format!("read_command:{name}"));
                }
                continue;
            }
            "vssadmin" | "wbadmin" => {
                if lower_args.iter().any(|a| a == "delete") {
                    risk = CommandRiskLevel::Destructive;
                    catastrophic = true;
                    has_delete_or_truncate = true;
                    reasons.insert(format!("shadow_copy_delete:{name}"));
                } else {
                    risk = risk.max(CommandRiskLevel::Read);
                }
                continue;
            }
            "cipher" => {
                if lower_args.iter().any(|a| a.starts_with("/w")) {
                    risk = CommandRiskLevel::Destructive;
                    catastrophic = true;
                    has_delete_or_truncate = true;
                    reasons.insert("disk_wipe:cipher".to_string());
                } else {
                    risk = risk.max(CommandRiskLevel::Read);
                }
                continue;
            }
            // Interpreters: FAIL CLOSED for all script / inline code execution whose effects
            // cannot be statically verified (only single-arg version/help flags are Read).
            "python" | "python3" | "py" | "node" | "deno" | "bun" | "perl" | "ruby" | "php"
            | "lua" | "ts-node" | "tsx" | "java" | "awk" | "gawk" => {
                classify_interpreter(
                    name,
                    &raw_args,
                    &mut risk,
                    &mut has_delete_or_truncate,
                    &mut has_subtree_mutation,
                    &mut reasons,
                );
                continue;
            }
            // Nested shells: if inline script was extracted, its AST commands are evaluated above.
            // Otherwise (e.g. `bash script.sh`, `pwsh -File script.ps1`), FAIL CLOSED as Destructive!
            "powershell" | "pwsh" | "bash" | "sh" | "zsh" | "cmd" => {
                if extract_nested_shell_script(cmd).is_none() {
                    if raw_args.len() == 1
                        && matches!(raw_args[0], "--version" | "-v" | "-V" | "--help" | "-h")
                    {
                        reasons.insert(format!("read_command:{name}"));
                    } else {
                        risk = CommandRiskLevel::Destructive;
                        has_delete_or_truncate = true;
                        has_subtree_mutation = true;
                        reasons.insert(format!("unverified_nested_shell:{name}"));
                    }
                }
                continue;
            }
            // Package managers / build tools: `npm test`, `pnpm test/check`, `cargo test/check`
            // execute project-controlled scripts/build.rs/proc-macros -> classify as Destructive!
            "npm" | "pnpm" | "yarn" | "npx" | "pnpx" | "pip" | "pip3" | "uv" | "poetry"
            | "cargo" | "make" | "cmake" | "gradle" | "mvn" | "msbuild" | "dotnet" => {
                classify_package_or_build_tool(
                    name,
                    &lower_args,
                    &mut risk,
                    &mut has_delete_or_truncate,
                    &mut has_subtree_mutation,
                    &mut reasons,
                );
                continue;
            }
            _ => {}
        }

        // Network commands
        if matches!(
            name,
            "curl"
                | "wget"
                | "invoke-webrequest"
                | "iwr"
                | "invoke-restmethod"
                | "irm"
                | "ssh"
                | "scp"
                | "sftp"
                | "rsync"
                | "nc"
                | "ncat"
                | "netcat"
                | "telnet"
                | "ftp"
                | "ping"
                | "nslookup"
                | "dig"
                | "test-netconnection"
                | "start-bitstransfer"
        ) {
            risk = risk.max(CommandRiskLevel::Network);
            reasons.insert(format!("network_command:{name}"));
            continue;
        }

        // Shell file copy / move / rename / overwrite commands that CANNOT preserve
        // FsPolicyGuard's Shadow Backup, non-truncation, or same-tree containment guarantees!
        if matches!(
            name,
            "copy-item"
                | "cp"
                | "cpi"
                | "copy"
                | "xcopy"
                | "robocopy"
                | "move-item"
                | "mv"
                | "mi"
                | "move"
                | "rename-item"
                | "rni"
                | "ren"
                | "rename"
                | "install"
                | "set-content"
                | "sc"
                | "out-file"
                | "tee"
                | "tar"
                | "unzip"
                | "expand-archive"
                | "patch"
        ) {
            risk = risk.max(CommandRiskLevel::Write);
            let is_append_only_tee = name == "tee"
                && lower_args
                    .iter()
                    .any(|a| matches!(a.as_str(), "-a" | "--append"));
            let is_append_out_file =
                name == "out-file" && lower_args.iter().any(|a| a == "-append");
            if !is_append_only_tee && !is_append_out_file {
                has_unbacked_overwrite_or_move = true;
            }
            if matches!(
                name,
                "move-item"
                    | "mv"
                    | "mi"
                    | "move"
                    | "rename-item"
                    | "rni"
                    | "ren"
                    | "rename"
                    | "robocopy"
            ) {
                has_subtree_mutation = true;
            }
            if matches!(name, "set-content" | "sc" | "out-file") && !is_append_out_file {
                has_overwrite_redirect = true;
                if lower_args
                    .windows(2)
                    .any(|w| w[0] == "-value" && (w[1].is_empty() || w[1] == "$null"))
                {
                    risk = CommandRiskLevel::Destructive;
                    has_delete_or_truncate = true;
                    reasons.insert(format!("truncate_to_zero_cmdlet:{name}"));
                    continue;
                }
            }
            reasons.insert(format!("write_command:{name}"));
            continue;
        }

        // Other write / mutation commands
        if matches!(
            name,
            "add-content"
                | "ac"
                | "new-item"
                | "ni"
                | "mkdir"
                | "md"
                | "touch"
                | "sed"
                | "chmod"
                | "chown"
                | "compress-archive"
        ) {
            risk = risk.max(CommandRiskLevel::Write);
            if matches!(name, "new-item" | "ni")
                && lower_args
                    .iter()
                    .any(|a| matches!(a.as_str(), "-force" | "-f"))
            {
                has_unbacked_overwrite_or_move = true;
            }
            if name == "sed"
                && lower_args
                    .iter()
                    .any(|a| a == "-i" || a.starts_with("-i") || a.starts_with("--in-place"))
            {
                has_unbacked_overwrite_or_move = true;
                has_delete_or_truncate = true;
            }
            if matches!(name, "chmod" | "chown") {
                has_subtree_mutation = true;
            }
            reasons.insert(format!("write_command:{name}"));
            continue;
        }

        // Known safe read-only commands (only commands that cannot mutate files via flags)
        if matches!(
            name,
            "get-childitem"
                | "gci"
                | "dir"
                | "ls"
                | "get-content"
                | "gc"
                | "cat"
                | "type"
                | "head"
                | "tail"
                | "select-string"
                | "sls"
                | "grep"
                | "pwd"
                | "get-location"
                | "gl"
                | "whoami"
                | "echo"
                | "write-output"
                | "write-host"
                | "stat"
                | "wc"
                | "which"
                | "where"
                | "get-item"
                | "gi"
                | "test-path"
                | "select-object"
                | "select"
                | "where-object"
                | "sort-object"
                | "measure-object"
                | "format-table"
                | "ft"
                | "format-list"
                | "fl"
                | "uname"
                | "<redirect>"
        ) {
            continue;
        }

        // Unknown command: fail-safe as Write + flag unknown so RO blocks it and higher tiers require HITL approval
        has_unknown_command = true;
        risk = risk.max(CommandRiskLevel::Write);
        reasons.insert(format!("unknown_command:{safe_cmd_name}"));
    }

    let scrubbed_reasons = reasons
        .into_iter()
        .map(|r| scrubber.scrub(&r).scrubbed_text)
        .collect();
    let scrubbed_detected = detected_commands
        .into_iter()
        .map(|c| scrubber.scrub(&c).scrubbed_text)
        .collect();

    ClassificationResult {
        risk,
        catastrophic,
        has_delete_or_truncate,
        has_unbacked_overwrite_or_move,
        has_overwrite_redirect,
        has_subtree_mutation,
        operates_on_cwd_subtree,
        has_unknown_command,
        reasons: scrubbed_reasons,
        detected_commands: scrubbed_detected,
        candidate_paths,
    }
}

fn sort_writes_output_file(lower_args: &[String]) -> bool {
    lower_args.iter().any(|a| {
        if a == "-o" || a == "--output" || a.starts_with("--output=") {
            return true;
        }
        // Short option cluster containing `o` (e.g. `-oout.txt`, `-uo`, `-ro`)
        if a.starts_with('-') && !a.starts_with("--") && a.len() >= 2 {
            return a[1..].contains('o');
        }
        false
    })
}

#[allow(clippy::too_many_arguments)]
fn classify_git_command(
    raw_args: &[&str],
    lower_args: &[String],
    scrubber: &SecretScrubber,
    risk: &mut CommandRiskLevel,
    has_delete_or_truncate: &mut bool,
    has_unbacked_overwrite_or_move: &mut bool,
    has_subtree_mutation: &mut bool,
    operates_on_cwd_subtree: &mut bool,
    reasons: &mut BTreeSet<String>,
) {
    // Reject `-c` / `--config-env` overrides which can inject arbitrary shell commands
    // via `core.pager`, `core.fsmonitor`, `core.sshCommand`, or aliases!
    if lower_args.iter().any(|a| {
        matches!(a.as_str(), "-c" | "--config-env")
            || a.starts_with("--config-env=")
            || (a.starts_with("-c") && a.len() > 2 && !a.starts_with("--"))
    }) {
        *risk = CommandRiskLevel::Destructive;
        *has_delete_or_truncate = true;
        *has_subtree_mutation = true;
        reasons.insert("destructive_git:config_override".to_string());
        return;
    }

    // Locate the git subcommand while skipping global flags that consume a value argument
    let mut idx = 0usize;
    while idx < lower_args.len() {
        let a = lower_args[idx].as_str();
        if matches!(a, "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace") {
            idx += 2;
            continue;
        }
        if a.starts_with('-') {
            idx += 1;
            continue;
        }
        break;
    }

    let sub = lower_args.get(idx).map(String::as_str).unwrap_or("");
    let raw_sub = raw_args.get(idx).copied().unwrap_or("");
    let sub_args = if idx < lower_args.len() {
        &lower_args[idx + 1..]
    } else {
        &[]
    };

    match sub {
        "clean" => {
            if sub_args.iter().any(|a| {
                a == "--force" || (a.starts_with('-') && !a.starts_with("--") && a.contains('f'))
            }) {
                *risk = CommandRiskLevel::Destructive;
                *has_delete_or_truncate = true;
                *has_subtree_mutation = true;
                *operates_on_cwd_subtree = true;
                reasons.insert("destructive_git:clean_force".to_string());
            } else {
                *risk = (*risk).max(CommandRiskLevel::Read);
            }
        }
        "reset" => {
            if sub_args.iter().any(|a| a == "--hard") {
                *risk = CommandRiskLevel::Destructive;
                *has_delete_or_truncate = true;
                *has_subtree_mutation = true;
                *operates_on_cwd_subtree = true;
                reasons.insert("destructive_git:reset_hard".to_string());
            } else {
                *risk = (*risk).max(CommandRiskLevel::Write);
                reasons.insert("write_git:reset".to_string());
            }
        }
        "rm" => {
            *risk = CommandRiskLevel::Destructive;
            *has_delete_or_truncate = true;
            *has_subtree_mutation = true;
            reasons.insert("destructive_git:rm".to_string());
        }
        "push" => {
            if sub_args.iter().any(|a| {
                matches!(
                    a.as_str(),
                    "-f" | "--force" | "--force-with-lease" | "--delete"
                )
            }) {
                *risk = CommandRiskLevel::Destructive;
                reasons.insert("destructive_git:force_push".to_string());
            } else {
                *risk = (*risk).max(CommandRiskLevel::Network);
                reasons.insert("network_git:push".to_string());
            }
        }
        "fetch" | "pull" | "clone" | "ls-remote" => {
            *risk = (*risk).max(CommandRiskLevel::Network);
            reasons.insert(format!("network_git:{sub}"));
        }
        "branch" => {
            if sub_args.iter().any(|a| {
                matches!(
                    a.as_str(),
                    "-d" | "-D" | "--delete" | "-M" | "-f" | "--force"
                )
            }) {
                *risk = CommandRiskLevel::Destructive;
                *has_delete_or_truncate = true;
                reasons.insert("destructive_git:branch_delete".to_string());
            } else if is_readonly_git_list_command(
                sub_args,
                &[
                    "-l",
                    "--list",
                    "-a",
                    "--all",
                    "-r",
                    "--remotes",
                    "-v",
                    "-vv",
                    "--verbose",
                    "--show-current",
                    "--contains",
                    "--no-contains",
                    "--merged",
                    "--no-merged",
                    "--points-at",
                    "--sort",
                    "--format",
                    "--color",
                    "--no-color",
                ],
                &[
                    "--contains",
                    "--no-contains",
                    "--merged",
                    "--no-merged",
                    "--points-at",
                    "--sort",
                    "--format",
                ],
                &["-l", "--list"],
            ) {
                // Pure read-only branch listing
            } else {
                *risk = (*risk).max(CommandRiskLevel::Write);
                reasons.insert("write_git:branch_mutate".to_string());
            }
        }
        "tag" => {
            if sub_args
                .iter()
                .any(|a| matches!(a.as_str(), "-d" | "--delete" | "-f" | "--force"))
            {
                *risk = CommandRiskLevel::Destructive;
                *has_delete_or_truncate = true;
                reasons.insert("destructive_git:tag_delete".to_string());
            } else if is_readonly_git_list_command(
                sub_args,
                &[
                    "-l",
                    "--list",
                    "-n",
                    "-v",
                    "--verify",
                    "--contains",
                    "--no-contains",
                    "--merged",
                    "--no-merged",
                    "--points-at",
                    "--sort",
                    "--format",
                    "--color",
                    "--no-color",
                    "--column",
                    "--no-column",
                    "-i",
                    "--ignore-case",
                ],
                &[
                    "-n",
                    "--contains",
                    "--no-contains",
                    "--merged",
                    "--no-merged",
                    "--points-at",
                    "--sort",
                    "--format",
                ],
                &["-l", "--list", "-v", "--verify"],
            ) {
                // Pure read-only tag listing / verification
            } else {
                *risk = (*risk).max(CommandRiskLevel::Write);
                reasons.insert("write_git:tag_create".to_string());
            }
        }
        "checkout" | "restore" => {
            if sub_args.iter().any(|a| a == "." || a == "--") {
                *risk = CommandRiskLevel::Destructive;
                *has_delete_or_truncate = true;
                *has_subtree_mutation = true;
                *operates_on_cwd_subtree = true;
                reasons.insert(format!("destructive_git:{sub}_discard"));
            } else {
                *risk = (*risk).max(CommandRiskLevel::Write);
                *has_unbacked_overwrite_or_move = true;
                reasons.insert(format!("write_git:{sub}"));
            }
        }
        "diff" => {
            if sub_args
                .iter()
                .any(|a| a == "--output" || a.starts_with("--output="))
            {
                *risk = (*risk).max(CommandRiskLevel::Write);
                *has_unbacked_overwrite_or_move = true;
                reasons.insert("write_git:diff_output".to_string());
            }
        }
        "status" | "log" | "show" | "rev-parse" | "describe" | "" => {}
        _ => {
            *risk = (*risk).max(CommandRiskLevel::Write);
            let safe_sub = scrub_token_for_output(scrubber, raw_sub, sub);
            reasons.insert(format!("write_git:{safe_sub}"));
        }
    }
}

/// Returns true ONLY when all arguments to `git tag` / `git branch` are strictly read-only listing/verify forms.
fn is_readonly_git_list_command(
    sub_args: &[String],
    allowed_flags: &[&str],
    value_taking_flags: &[&str],
    pattern_allowing_flags: &[&str],
) -> bool {
    if sub_args.is_empty() {
        return true;
    }
    let allows_positional_patterns = sub_args
        .iter()
        .any(|a| pattern_allowing_flags.contains(&a.as_str()));

    let mut i = 0usize;
    while i < sub_args.len() {
        let a = sub_args[i].as_str();
        if a.starts_with('-') {
            let flag_base = a.split_once('=').map(|(k, _)| k).unwrap_or(a);
            if !allowed_flags.contains(&flag_base) {
                return false;
            }
            if !a.contains('=') && value_taking_flags.contains(&flag_base) {
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        // Positional argument: allowed ONLY when explicit listing/verify flag was provided
        if !allows_positional_patterns {
            return false;
        }
        i += 1;
    }
    true
}

fn classify_interpreter(
    name: &str,
    args: &[&str],
    risk: &mut CommandRiskLevel,
    has_delete_or_truncate: &mut bool,
    has_subtree_mutation: &mut bool,
    reasons: &mut BTreeSet<String>,
) {
    if args.len() == 1 && matches!(args[0], "--version" | "-V" | "-v" | "--help" | "-h") {
        reasons.insert(format!("read_command:{name}"));
    } else {
        // Fail closed: arbitrary interpreter code (inline `-c`/`-e`, script files, or `-m`)
        // can delete, truncate, exfiltrate, or bypass filesystem policies.
        *risk = CommandRiskLevel::Destructive;
        *has_delete_or_truncate = true;
        *has_subtree_mutation = true;
        reasons.insert(format!("unverified_interpreter_execution:{name}"));
    }
}

fn classify_package_or_build_tool(
    name: &str,
    lower_args: &[String],
    risk: &mut CommandRiskLevel,
    has_delete_or_truncate: &mut bool,
    has_subtree_mutation: &mut bool,
    reasons: &mut BTreeSet<String>,
) {
    let is_pure_version_or_help = lower_args.len() == 1
        && matches!(
            lower_args[0].as_str(),
            "--version" | "-v" | "-V" | "--help" | "-h"
        );
    let is_readonly_inventory = matches!(name, "npm" | "pnpm" | "yarn" | "pip" | "pip3" | "cargo")
        && lower_args.first().is_some_and(|sub| {
            matches!(
                sub.as_str(),
                "list" | "ls" | "outdated" | "why" | "tree" | "metadata"
            )
        })
        && !lower_args
            .iter()
            .any(|a| a.contains("exec") || a.contains("script"));

    if is_pure_version_or_help || is_readonly_inventory {
        reasons.insert(format!("read_command:{name}"));
    } else {
        // `npm test`, `pnpm test/check`, `cargo test/check`, `build`, `run`, `install`, etc.
        // can execute arbitrary project-controlled scripts (`package.json`, `build.rs`, proc-macros).
        *risk = CommandRiskLevel::Destructive;
        *has_delete_or_truncate = true;
        *has_subtree_mutation = true;
        reasons.insert(format!("script_or_build_execution:{name}"));
    }
}

fn looks_like_unix_path(arg: &str) -> bool {
    arg.starts_with('/') && arg.len() > 2 && arg[1..].contains('/')
}

fn tier_strictness(tier: &str) -> u8 {
    match tier {
        "ro" => 3,
        "rw_no_delete" => 2,
        "full" => 1,
        _ => 0,
    }
}

fn resolve_candidate_path(arg: &str, working_dir: Option<&Path>) -> Option<PathBuf> {
    // Best-effort expansion of common home-dir prefixes (`~`, `$HOME`, `${HOME}`, `%USERPROFILE%`, `$env:USERPROFILE`)
    // so policy inspection catches direct hits even while `has_shell_expansion` still fails closed on mutations.
    let expanded = expand_known_home_prefix(arg);
    let p = Path::new(&expanded);
    if p.is_absolute() {
        return Some(p.to_path_buf());
    }
    working_dir.map(|cwd| cwd.join(p))
}

fn expand_known_home_prefix(arg: &str) -> String {
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .ok();
    let Some(home_dir) = home else {
        return arg.to_string();
    };
    for prefix in [
        "~/",
        "~\\",
        "$HOME/",
        "$HOME\\",
        "${HOME}/",
        "${HOME}\\",
        "$env:USERPROFILE/",
        "$env:USERPROFILE\\",
        "%USERPROFILE%/",
        "%USERPROFILE%\\",
    ] {
        if let Some(rest) = arg.strip_prefix(prefix) {
            return Path::new(&home_dir).join(rest).display().to_string();
        }
    }
    if matches!(
        arg,
        "~" | "$HOME" | "${HOME}" | "$env:USERPROFILE" | "%USERPROFILE%"
    ) {
        return home_dir;
    }
    arg.to_string()
}

// -----------------------------------------------------------------------------
// Windows NTFS ACL Parsing & Scoped App-Owned ACE Management
// -----------------------------------------------------------------------------

/// Parses `whoami /user /fo csv /nh` output (`"DOMAIN\User","S-1-5-21-..."`) into `(account_name, sid)`.
pub fn parse_whoami_csv(output: &str) -> Result<WindowsUserIdentity, CommandGuardError> {
    let line = output
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .ok_or_else(|| {
            CommandGuardError::AclFailed("empty output from whoami /user".to_string())
        })?;
    let (raw_account, raw_sid) = line.rsplit_once(',').ok_or_else(|| {
        CommandGuardError::AclFailed("failed to parse whoami CSV output".to_string())
    })?;
    let account_name = raw_account.trim().trim_matches('"').to_string();
    let sid = raw_sid.trim().trim_matches('"').to_string();
    if account_name.is_empty() || !sid.starts_with("S-1-") {
        return Err(CommandGuardError::AclFailed(
            "invalid user identity returned by whoami".to_string(),
        ));
    }
    Ok(WindowsUserIdentity { account_name, sid })
}

/// Strictly parses `icacls <path>` output and returns `true` ONLY when an explicit (non-inherited)
/// `(OI)(CI)(DENY)(DE,DC)` ACE exists for the current user's SID or account name.
pub fn is_user_deny_delete_ace_active(
    icacls_output: &str,
    root_path: &str,
    identity: &WindowsUserIdentity,
) -> bool {
    let trimmed_root = root_path.trim_end_matches(['\\', '/']);
    let lower_account = identity.account_name.to_ascii_lowercase();
    let lower_sid = identity.sid.to_ascii_lowercase();
    let lower_star_sid = format!("*{lower_sid}");

    for (line_idx, raw_line) in icacls_output.lines().enumerate() {
        let mut line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        // First line in `icacls <path>` starts with `<path> <PRINCIPAL>:(...)`
        if line_idx == 0 {
            if let Some(rest) = strip_path_prefix_case_insensitive(line, trimmed_root) {
                line = rest.trim_start();
            } else if let Some(rest) = strip_path_prefix_case_insensitive(line, root_path) {
                line = rest.trim_start();
            }
        }

        // Extract `<PRINCIPAL>:<PERMS>` where `<PERMS>` begins with `(`
        let Some(split_pos) = line.find(":(") else {
            continue;
        };
        let mut principal = line[..split_pos].trim();
        // If line 0 didn't match root_path verbatim (e.g. short vs long path), strip up to the last double-space or path separator before principal
        if line_idx == 0 && principal.len() > identity.account_name.len() + 2 {
            if let Some(idx) = principal.rfind("  ") {
                principal = principal[idx..].trim();
            } else if let Some(idx) = principal.to_ascii_lowercase().rfind(&lower_account) {
                principal = &principal[idx..];
            } else if let Some(idx) = principal.to_ascii_lowercase().rfind(&lower_star_sid) {
                principal = &principal[idx..];
            } else if let Some(idx) = principal.to_ascii_lowercase().rfind(&lower_sid) {
                principal = &principal[idx..];
            }
        }

        let perms_str = &line[split_pos + 1..];
        let lower_principal = principal.to_ascii_lowercase();
        let principal_matches = lower_principal == lower_account
            || lower_principal == lower_sid
            || lower_principal == lower_star_sid;
        if !principal_matches {
            continue;
        }

        let tokens = parse_icacls_perm_tokens(perms_str);
        let is_explicit = !tokens.contains("I");
        let is_deny = tokens.contains("DENY");
        let has_inheritance = tokens.contains("OI") && tokens.contains("CI");
        let has_delete_rights =
            (tokens.contains("DE") || tokens.contains("D")) && tokens.contains("DC");

        if is_explicit && is_deny && has_inheritance && has_delete_rights {
            return true;
        }
    }

    false
}

fn strip_path_prefix_case_insensitive<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    if prefix.is_empty() || line.len() < prefix.len() {
        return None;
    }
    let head = line.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        let rest = &line[prefix.len()..];
        if rest.is_empty() || rest.starts_with(char::is_whitespace) {
            return Some(rest);
        }
    }
    None
}

fn parse_icacls_perm_tokens(perms: &str) -> BTreeSet<String> {
    let mut tokens = BTreeSet::new();
    let mut rest = perms;
    while let Some(open) = rest.find('(') {
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find(')') else {
            break;
        };
        let group = &after_open[..close];
        for part in group.split(',') {
            let t = part.trim().to_ascii_uppercase();
            if !t.is_empty() {
                tokens.insert(t);
            }
        }
        rest = &after_open[close + 1..];
    }
    tokens
}

// -----------------------------------------------------------------------------
// CommandGuard Service (Evaluation, HITL Queue, Audit Logging, NTFS ACL)
// -----------------------------------------------------------------------------

pub trait AclCommandRunner: Send + Sync {
    fn is_windows(&self) -> bool;
    fn current_user_identity(&self) -> Result<WindowsUserIdentity, CommandGuardError>;
    fn query_icacls(&self, path: &str) -> Result<String, CommandGuardError>;
    fn add_deny_delete_ace(
        &self,
        path: &str,
        identity: &WindowsUserIdentity,
    ) -> Result<(), CommandGuardError>;
    fn remove_deny_delete_ace(
        &self,
        path: &str,
        identity: &WindowsUserIdentity,
    ) -> Result<(), CommandGuardError>;
}

pub struct SystemAclRunner;

impl AclCommandRunner for SystemAclRunner {
    fn is_windows(&self) -> bool {
        cfg!(target_os = "windows")
    }

    fn current_user_identity(&self) -> Result<WindowsUserIdentity, CommandGuardError> {
        #[cfg(target_os = "windows")]
        {
            let out = run_tool_with_timeout_and_env(
                "whoami",
                &["/user", "/fo", "csv", "/nh"],
                &[],
                std::time::Duration::from_secs(3),
            )?;
            parse_whoami_csv(&out)
        }
        #[cfg(not(target_os = "windows"))]
        {
            Err(CommandGuardError::AclFailed(
                "Windows NTFS ACLs are only supported on Windows".to_string(),
            ))
        }
    }

    fn query_icacls(&self, path: &str) -> Result<String, CommandGuardError> {
        #[cfg(target_os = "windows")]
        {
            run_tool_with_timeout_and_env("icacls", &[path], &[], std::time::Duration::from_secs(5))
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = path;
            Err(CommandGuardError::AclFailed(
                "icacls is only available on Windows".to_string(),
            ))
        }
    }

    fn add_deny_delete_ace(
        &self,
        path: &str,
        identity: &WindowsUserIdentity,
    ) -> Result<(), CommandGuardError> {
        #[cfg(target_os = "windows")]
        {
            let ace = format!("*{}:(OI)(CI)(DE,DC)", identity.sid);
            let _ = run_tool_with_timeout_and_env(
                "icacls",
                &[path, "/deny", &ace],
                &[],
                std::time::Duration::from_secs(5),
            )?;
            Ok(())
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (path, identity);
            Err(CommandGuardError::AclFailed(
                "icacls is only available on Windows".to_string(),
            ))
        }
    }

    fn remove_deny_delete_ace(
        &self,
        path: &str,
        identity: &WindowsUserIdentity,
    ) -> Result<(), CommandGuardError> {
        #[cfg(target_os = "windows")]
        {
            // Remove ONLY the exact app-owned `(OI)(CI)(DENY)(DE,DC)` ACE via .NET `RemoveAccessRuleSpecific`,
            // preserving every unrelated user DENY ACE (e.g. DENY Read or DENY Write).
            // Path and SID are passed via environment variables (never interpolated into script text).
            let script = r#"
$ErrorActionPreference = 'Stop'
$p = $env:MYAGENT_ACL_PATH
$sid = New-Object System.Security.Principal.SecurityIdentifier($env:MYAGENT_ACL_SID)
$acl = Get-Acl -LiteralPath $p
$rights = [System.Security.AccessControl.FileSystemRights]::Delete -bor [System.Security.AccessControl.FileSystemRights]::DeleteSubdirectoriesAndFiles
$inherit = [System.Security.AccessControl.InheritanceFlags]::ContainerInherit -bor [System.Security.AccessControl.InheritanceFlags]::ObjectInherit
$rule = New-Object System.Security.AccessControl.FileSystemAccessRule($sid, $rights, $inherit, [System.Security.AccessControl.PropagationFlags]::None, [System.Security.AccessControl.AccessControlType]::Deny)
[void]$acl.RemoveAccessRuleSpecific($rule)
Set-Acl -LiteralPath $p -AclObject $acl
"#;
            let _ = run_tool_with_timeout_and_env(
                "powershell.exe",
                &[
                    "-NoProfile",
                    "-NonInteractive",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-Command",
                    script,
                ],
                &[
                    ("MYAGENT_ACL_PATH", path),
                    ("MYAGENT_ACL_SID", &identity.sid),
                ],
                std::time::Duration::from_secs(6),
            )?;
            Ok(())
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (path, identity);
            Err(CommandGuardError::AclFailed(
                "Windows NTFS ACLs are only supported on Windows".to_string(),
            ))
        }
    }
}

#[cfg(target_os = "windows")]
fn run_tool_with_timeout_and_env(
    program: &str,
    args: &[&str],
    envs: &[(&str, &str)],
    timeout: std::time::Duration,
) -> Result<String, CommandGuardError> {
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);
    for (k, v) in envs {
        cmd.env(k, v);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| CommandGuardError::AclFailed(format!("spawn {program}: {e}")))?;

    let stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| CommandGuardError::AclFailed("missing stdout pipe".to_string()))?;
    let stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| CommandGuardError::AclFailed("missing stderr pipe".to_string()))?;

    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut r = stdout_pipe;
        let _ = r.read_to_end(&mut buf);
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut r = stderr_pipe;
        let _ = r.read_to_end(&mut buf);
        buf
    });

    let started = Instant::now();
    loop {
        if started.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            let _ = out_handle.join();
            let _ = err_handle.join();
            return Err(CommandGuardError::AclFailed(format!(
                "{program} timed out after {}s",
                timeout.as_secs()
            )));
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                let out_bytes = out_handle.join().unwrap_or_default();
                let err_bytes = err_handle.join().unwrap_or_default();
                if !status.success() {
                    let msg = String::from_utf8_lossy(&err_bytes);
                    let out_msg = String::from_utf8_lossy(&out_bytes);
                    return Err(CommandGuardError::AclFailed(format!(
                        "{program} exited with {status}: {} {}",
                        msg.trim(),
                        out_msg.trim()
                    )));
                }
                return Ok(String::from_utf8_lossy(&out_bytes).into_owned());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_handle.join();
                let _ = err_handle.join();
                return Err(CommandGuardError::AclFailed(format!("wait {program}: {e}")));
            }
        }
    }
}

pub struct CommandGuard {
    acl_runner: Box<dyn AclCommandRunner>,
}

impl Default for CommandGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl CommandGuard {
    pub fn new() -> Self {
        Self {
            acl_runner: Box::new(SystemAclRunner),
        }
    }

    #[cfg(test)]
    pub fn with_acl_runner(acl_runner: Box<dyn AclCommandRunner>) -> Self {
        Self { acl_runner }
    }

    /// Evaluates a shell command through the AST parser and against active `FsPolicyGuard`
    /// folder tiers (checking working directory, option-bound & positional path arguments,
    /// shell expansions, `.myagent` ancestry, and protected descendant policy roots).
    pub fn evaluate_command(
        &self,
        conn: &Connection,
        fs_guard: &FsPolicyGuard,
        scrubber: &SecretScrubber,
        dialect: &str,
        raw_command: &str,
        working_dir: Option<&str>,
    ) -> Result<CommandAssessment, CommandGuardError> {
        let dialect = ShellDialect::parse(dialect)?;
        let trimmed_cmd = raw_command.trim();
        if trimmed_cmd.is_empty() {
            return Err(CommandGuardError::InvalidInput(
                "command cannot be empty".to_string(),
            ));
        }

        let mut classification = classify_ast(trimmed_cmd, dialect, scrubber);
        let raw_cwd = working_dir
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        let cwd_path = raw_cwd.as_deref().map(Path::new);

        let mut effective_tier: Option<String> = None;
        let mut touches_protected_data_dir = false;
        let mut touches_protected_descendant = false;
        let mut has_unresolved_dynamic_path = false;

        let mut elevate_tier = |tier: &str| {
            let stricter = effective_tier
                .as_deref()
                .is_none_or(|cur| tier_strictness(tier) > tier_strictness(cur));
            if stricter {
                effective_tier = Some(tier.to_string());
            }
        };

        // 1. Inspect working directory policy tier and CWD-wide subtree mutations
        if let Some(cwd) = cwd_path {
            if fs_guard.is_protected_data_path(cwd, classification.operates_on_cwd_subtree) {
                touches_protected_data_dir = true;
            }
            if let Some(policy) = fs_guard.effective_policy_for_path(conn, cwd)? {
                elevate_tier(&policy.tier);
            }
            if classification.operates_on_cwd_subtree {
                let descendants = fs_guard.descendant_policies_for_path(conn, cwd)?;
                if !descendants.is_empty() {
                    touches_protected_descendant = true;
                    for d in &descendants {
                        elevate_tier(&d.tier);
                    }
                }
            }
        }

        // 2. Inspect every path-like operand, option-bound path, and redirection target
        for candidate in &classification.candidate_paths {
            if candidate.has_shell_expansion {
                has_unresolved_dynamic_path = true;
            }
            if let Some(resolved_candidate) = resolve_candidate_path(&candidate.raw, cwd_path) {
                if fs_guard.is_protected_data_path(
                    &resolved_candidate,
                    classification.has_subtree_mutation || classification.has_delete_or_truncate,
                ) {
                    touches_protected_data_dir = true;
                }
                if let Some(policy) =
                    fs_guard.effective_policy_for_path(conn, &resolved_candidate)?
                {
                    elevate_tier(&policy.tier);
                }
                if classification.has_subtree_mutation {
                    let descendants =
                        fs_guard.descendant_policies_for_path(conn, &resolved_candidate)?;
                    if !descendants.is_empty() {
                        touches_protected_descendant = true;
                        for d in &descendants {
                            elevate_tier(&d.tier);
                        }
                    }
                }
            }
        }

        let decision = if touches_protected_data_dir && classification.risk > CommandRiskLevel::Read
        {
            classification
                .reasons
                .push("protected_data_dir_blocked".to_string());
            "block"
        } else if touches_protected_descendant && classification.risk > CommandRiskLevel::Read {
            classification
                .reasons
                .push("protected_descendant_policy_blocked".to_string());
            "block"
        } else if has_unresolved_dynamic_path && classification.risk > CommandRiskLevel::Read {
            classification
                .reasons
                .push("unresolved_dynamic_path_in_mutation".to_string());
            "block"
        } else if classification.catastrophic {
            "block"
        } else {
            match effective_tier.as_deref() {
                Some("ro") => {
                    if classification.risk == CommandRiskLevel::Read {
                        "allow"
                    } else {
                        classification
                            .reasons
                            .push("ro_policy_blocks_mutation".to_string());
                        "block"
                    }
                }
                Some("rw_no_delete") => {
                    if classification.risk == CommandRiskLevel::Destructive
                        || classification.has_delete_or_truncate
                    {
                        classification
                            .reasons
                            .push("rw_no_delete_blocks_delete".to_string());
                        "block"
                    } else if classification.has_unbacked_overwrite_or_move
                        || classification.has_overwrite_redirect
                    {
                        classification.reasons.push(
                            "rw_no_delete_blocks_unbacked_shell_overwrite_or_move".to_string(),
                        );
                        "block"
                    } else if classification.risk == CommandRiskLevel::Network
                        || classification.has_unknown_command
                    {
                        "require_approval"
                    } else {
                        "allow"
                    }
                }
                Some("full") => {
                    if classification.risk >= CommandRiskLevel::Network
                        || classification.has_unknown_command
                    {
                        "require_approval"
                    } else {
                        "allow"
                    }
                }
                _ => {
                    // Outside any configured policy root: only pure read-only commands auto-allow;
                    // writes, network, and destructive commands require HITL approval.
                    if classification.risk == CommandRiskLevel::Read {
                        "allow"
                    } else {
                        "require_approval"
                    }
                }
            }
        };

        // Scrub ALL returned and persisted text fields!
        let safe_command = scrubber.scrub(trimmed_cmd).scrubbed_text;
        let safe_working_dir = raw_cwd.map(|d| scrubber.scrub(&d).scrubbed_text);
        let safe_reasons: Vec<String> = classification
            .reasons
            .into_iter()
            .map(|r| scrubber.scrub(&r).scrubbed_text)
            .collect();
        let safe_detected: Vec<String> = classification
            .detected_commands
            .into_iter()
            .map(|c| scrubber.scrub(&c).scrubbed_text)
            .collect();

        Ok(CommandAssessment {
            command: safe_command,
            dialect: dialect.as_str().to_string(),
            working_dir: safe_working_dir,
            effective_policy_tier: effective_tier,
            risk_level: classification.risk.as_str().to_string(),
            decision: decision.to_string(),
            reasons: safe_reasons,
            detected_commands: safe_detected,
        })
    }

    /// Evaluates a command, logs the security decision to immutable SQLite `audit_logs`,
    /// and enqueues a pending Human-in-the-Loop (HITL) approval request when `decision == "require_approval"`.
    #[allow(clippy::too_many_arguments)]
    pub fn submit_command(
        &self,
        conn: &mut Connection,
        fs_guard: &FsPolicyGuard,
        scrubber: &SecretScrubber,
        actor: &str,
        dialect: &str,
        raw_command: &str,
        working_dir: Option<&str>,
    ) -> Result<CommandSubmissionResult, CommandGuardError> {
        let assessment =
            self.evaluate_command(conn, fs_guard, scrubber, dialect, raw_command, working_dir)?;

        let raw_details = format!(
            "dialect={};risk={};tier={};reasons={}",
            assessment.dialect,
            assessment.risk_level,
            assessment
                .effective_policy_tier
                .as_deref()
                .unwrap_or("none"),
            assessment.reasons.join(",")
        );
        let details = scrubber.scrub(&raw_details).scrubbed_text;

        let approval = match assessment.decision.as_str() {
            "block" => {
                db::record_audit_log(
                    conn,
                    actor,
                    "command.evaluate",
                    Some(&assessment.command),
                    "denied",
                    Some(&details),
                )?;
                None
            }
            "require_approval" => {
                let id = Uuid::new_v4().to_string();
                let reasons_json = serde_json::to_string(&assessment.reasons)
                    .map_err(|e| CommandGuardError::Database(e.to_string()))?;
                let tx = conn.transaction()?;
                tx.execute(
                    "INSERT INTO hitl_approvals
                     (id, actor, dialect, command, working_dir, risk_level, reasons_json, status)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending')",
                    rusqlite::params![
                        &id,
                        actor,
                        &assessment.dialect,
                        &assessment.command,
                        &assessment.working_dir,
                        &assessment.risk_level,
                        &reasons_json
                    ],
                )?;
                db::record_audit_log(
                    &tx,
                    actor,
                    "command.hitl_queued",
                    Some(&assessment.command),
                    "pending",
                    Some(&details),
                )?;
                tx.commit()?;
                load_hitl_by_id(conn, &id)?
            }
            _ => {
                db::record_audit_log(
                    conn,
                    actor,
                    "command.evaluate",
                    Some(&assessment.command),
                    "ok",
                    Some(&details),
                )?;
                None
            }
        };

        Ok(CommandSubmissionResult {
            assessment,
            approval,
        })
    }

    pub fn list_hitl_approvals(
        &self,
        conn: &Connection,
        status_filter: Option<&str>,
        limit: usize,
    ) -> Result<Vec<HitlApprovalRequest>, CommandGuardError> {
        let clamped = limit.clamp(1, 200) as i64;
        let mut results = Vec::new();
        if let Some(status) = status_filter {
            if !matches!(status, "pending" | "approved" | "rejected" | "expired") {
                return Err(CommandGuardError::InvalidInput(format!(
                    "unsupported HITL status filter: {status}"
                )));
            }
            let mut stmt = conn.prepare(
                "SELECT id, actor, dialect, command, working_dir, risk_level, reasons_json, status, decision_note, created_at, decided_at
                 FROM hitl_approvals
                 WHERE status = ?1
                 ORDER BY created_at DESC, rowid DESC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(rusqlite::params![status, clamped], map_hitl_row)?;
            for row in rows {
                results.push(row?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, actor, dialect, command, working_dir, risk_level, reasons_json, status, decision_note, created_at, decided_at
                 FROM hitl_approvals
                 ORDER BY CASE WHEN status = 'pending' THEN 0 ELSE 1 END, created_at DESC, rowid DESC
                 LIMIT ?1",
            )?;
            let rows = stmt.query_map([clamped], map_hitl_row)?;
            for row in rows {
                results.push(row?);
            }
        }
        Ok(results)
    }

    /// Approves or rejects a pending Human-in-the-Loop shell command request.
    /// Rejects replay/modification of already-decided requests, scrubs any secrets from
    /// `decision_note`, and logs the decision to immutable `audit_logs`.
    pub fn decide_hitl_approval(
        &self,
        conn: &mut Connection,
        scrubber: &SecretScrubber,
        approval_id: &str,
        approved: bool,
        decision_note: Option<&str>,
    ) -> Result<HitlApprovalRequest, CommandGuardError> {
        let existing = load_hitl_by_id(conn, approval_id)?
            .ok_or_else(|| CommandGuardError::NotFound(approval_id.to_string()))?;
        if existing.status != "pending" {
            return Err(CommandGuardError::AlreadyDecided(approval_id.to_string()));
        }

        let next_status = if approved { "approved" } else { "rejected" };
        let audit_action = if approved {
            "command.hitl_approve"
        } else {
            "command.hitl_reject"
        };
        let normalized_note = decision_note
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|note| scrubber.scrub(note).scrubbed_text);

        let tx = conn.transaction()?;
        let affected = tx.execute(
            "UPDATE hitl_approvals
             SET status = ?1,
                 decision_note = ?2,
                 decided_at = datetime('now')
             WHERE id = ?3 AND status = 'pending'",
            rusqlite::params![next_status, &normalized_note, approval_id],
        )?;
        if affected == 0 {
            return Err(CommandGuardError::AlreadyDecided(approval_id.to_string()));
        }
        db::record_audit_log(
            &tx,
            "user",
            audit_action,
            Some(&existing.command),
            next_status,
            normalized_note.as_deref().or(Some(approval_id)),
        )?;
        tx.commit()?;

        load_hitl_by_id(conn, approval_id)?
            .ok_or_else(|| CommandGuardError::NotFound(approval_id.to_string()))
    }

    /// Queries whether Windows NTFS ACL `DENY Delete` (`(OI)(CI)(DENY)(DE,DC)`) is currently active
    /// for the current user on a policy folder without holding `db_conn` across subprocess execution.
    pub fn get_ntfs_deny_delete_status_shared(
        &self,
        db_conn: &std::sync::Mutex<Connection>,
        fs_guard: &FsPolicyGuard,
        policy_id: &str,
    ) -> Result<NtfsAclStatus, CommandGuardError> {
        let policy = {
            let conn = db_conn
                .lock()
                .map_err(|e| CommandGuardError::Database(e.to_string()))?;
            let (p, _) = fs_guard.get_validated_policy_by_id(&conn, policy_id)?;
            p
        };

        if !self.acl_runner.is_windows() {
            return Ok(NtfsAclStatus {
                supported: false,
                policy_id: policy.id,
                root_path: policy.root_path,
                deny_delete_active: false,
                details: "NTFS ACL enforcement is only available on Windows".to_string(),
            });
        }

        let identity = self.acl_runner.current_user_identity()?;
        let output = self.acl_runner.query_icacls(&policy.root_path)?;
        let active = is_user_deny_delete_ace_active(&output, &policy.root_path, &identity);

        // Reconcile stale DB tracking row if the ACE was externally removed from disk
        if !active {
            if let Ok(conn) = db_conn.lock() {
                let _ = conn.execute(
                    "DELETE FROM fs_policy_ntfs_acls WHERE policy_id = ?1",
                    [&policy.id],
                );
            }
        }

        Ok(NtfsAclStatus {
            supported: true,
            policy_id: policy.id,
            root_path: policy.root_path,
            deny_delete_active: active,
            details: if active {
                "Windows NTFS DENY (OI)(CI)(DE,DC) ACE active".to_string()
            } else {
                "No DENY Delete ACE configured".to_string()
            },
        })
    }

    /// Enables or disables optional Windows NTFS ACL `DENY Delete` (`(OI)(CI)(DE,DC)`) on a
    /// validated policy folder without holding `db_conn` during OS ACL tool execution.
    /// - Enabling is only allowed for `RO` and `RW-NoDelete` tiers.
    /// - Disabling is ALWAYS allowed regardless of current tier so switching to `Full` never traps
    ///   the folder with a stuck ACE, and removes ONLY the app-owned `(OI)(CI)(DENY)(DE,DC)` ACE
    ///   while preserving any unrelated user DENY ACEs.
    pub fn set_ntfs_deny_delete_shared(
        &self,
        db_conn: &std::sync::Mutex<Connection>,
        fs_guard: &FsPolicyGuard,
        policy_id: &str,
        enabled: bool,
    ) -> Result<NtfsAclStatus, CommandGuardError> {
        let (policy, tracked_sid) = {
            let conn = db_conn
                .lock()
                .map_err(|e| CommandGuardError::Database(e.to_string()))?;
            let (p, _) = fs_guard.get_validated_policy_by_id(&conn, policy_id)?;
            let tracked: Option<String> = conn
                .query_row(
                    "SELECT user_sid FROM fs_policy_ntfs_acls WHERE policy_id = ?1",
                    [&p.id],
                    |row| row.get(0),
                )
                .optional()?;
            (p, tracked)
        };

        if enabled && policy.tier == "full" {
            return Err(CommandGuardError::InvalidInput(
                "NTFS DENY Delete is only applicable to RO or RW-NoDelete policy folders"
                    .to_string(),
            ));
        }

        if !self.acl_runner.is_windows() {
            return Ok(NtfsAclStatus {
                supported: false,
                policy_id: policy.id,
                root_path: policy.root_path,
                deny_delete_active: false,
                details: "NTFS ACL enforcement is only available on Windows".to_string(),
            });
        }

        let identity = self.acl_runner.current_user_identity()?;

        if enabled {
            let current_acl = self.acl_runner.query_icacls(&policy.root_path)?;
            let already_present =
                is_user_deny_delete_ace_active(&current_acl, &policy.root_path, &identity);

            if !already_present {
                self.acl_runner
                    .add_deny_delete_ace(&policy.root_path, &identity)?;
                let conn = db_conn
                    .lock()
                    .map_err(|e| CommandGuardError::Database(e.to_string()))?;
                conn.execute(
                    "INSERT INTO fs_policy_ntfs_acls (policy_id, user_sid)
                     VALUES (?1, ?2)
                     ON CONFLICT(policy_id) DO UPDATE SET user_sid = excluded.user_sid, enabled_at = datetime('now')",
                    rusqlite::params![&policy.id, &identity.sid],
                )?;
            } else if tracked_sid.is_none() {
                // Pre-existing user-configured ACE: report active without claiming ownership
                // so disabling won't unexpectedly strip a pre-existing manual OS policy.
                return Ok(NtfsAclStatus {
                    supported: true,
                    policy_id: policy.id,
                    root_path: policy.root_path,
                    deny_delete_active: true,
                    details: "Pre-existing Windows NTFS DENY (OI)(CI)(DE,DC) ACE detected"
                        .to_string(),
                });
            }
        } else {
            if tracked_sid.is_none() {
                let current_acl = self.acl_runner.query_icacls(&policy.root_path)?;
                if is_user_deny_delete_ace_active(&current_acl, &policy.root_path, &identity) {
                    return Err(CommandGuardError::InvalidInput(
                        "Cannot remove pre-existing NTFS DENY Delete ACE not created by MyAgent"
                            .to_string(),
                    ));
                }
                return Ok(NtfsAclStatus {
                    supported: true,
                    policy_id: policy.id,
                    root_path: policy.root_path,
                    deny_delete_active: false,
                    details: "No managed DENY Delete ACE configured".to_string(),
                });
            }

            let target_identity = WindowsUserIdentity {
                account_name: identity.account_name.clone(),
                sid: tracked_sid.unwrap_or_else(|| identity.sid.clone()),
            };
            self.acl_runner
                .remove_deny_delete_ace(&policy.root_path, &target_identity)?;

            let conn = db_conn
                .lock()
                .map_err(|e| CommandGuardError::Database(e.to_string()))?;
            conn.execute(
                "DELETE FROM fs_policy_ntfs_acls WHERE policy_id = ?1",
                [&policy.id],
            )?;
        }

        let action = if enabled {
            "fs.acl.deny_delete_enable"
        } else {
            "fs.acl.deny_delete_disable"
        };
        let conn = db_conn
            .lock()
            .map_err(|e| CommandGuardError::Database(e.to_string()))?;
        db::record_audit_log(
            &conn,
            "user",
            action,
            Some(&policy.root_path),
            "ok",
            Some(&policy.tier),
        )?;

        Ok(NtfsAclStatus {
            supported: true,
            policy_id: policy.id,
            root_path: policy.root_path,
            deny_delete_active: enabled,
            details: if enabled {
                "Applied Windows NTFS DENY (OI)(CI)(DE,DC) ACE".to_string()
            } else {
                "Removed app-owned Windows NTFS DENY (OI)(CI)(DE,DC) ACE".to_string()
            },
        })
    }
}

fn map_hitl_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<HitlApprovalRequest> {
    let reasons_json: String = row.get(6)?;
    let reasons: Vec<String> = serde_json::from_str(&reasons_json).unwrap_or_default();
    Ok(HitlApprovalRequest {
        id: row.get(0)?,
        actor: row.get(1)?,
        dialect: row.get(2)?,
        command: row.get(3)?,
        working_dir: row.get(4)?,
        risk_level: row.get(5)?,
        reasons,
        status: row.get(7)?,
        decision_note: row.get(8)?,
        created_at: row.get(9)?,
        decided_at: row.get(10)?,
    })
}

fn load_hitl_by_id(
    conn: &Connection,
    id: &str,
) -> Result<Option<HitlApprovalRequest>, CommandGuardError> {
    conn.query_row(
        "SELECT id, actor, dialect, command, working_dir, risk_level, reasons_json, status, decision_note, created_at, decided_at
         FROM hitl_approvals
         WHERE id = ?1",
        [id],
        map_hitl_row,
    )
    .optional()
    .map_err(CommandGuardError::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::{Arc, Mutex};

    #[derive(Debug, Clone)]
    struct MockAceEntry {
        principal: String,
        perms: String,
    }

    struct MockAclRunner {
        windows: bool,
        identity: WindowsUserIdentity,
        aces: Arc<Mutex<Vec<MockAceEntry>>>,
        ops: Arc<Mutex<Vec<String>>>,
    }

    impl AclCommandRunner for MockAclRunner {
        fn is_windows(&self) -> bool {
            self.windows
        }

        fn current_user_identity(&self) -> Result<WindowsUserIdentity, CommandGuardError> {
            Ok(self.identity.clone())
        }

        fn query_icacls(&self, path: &str) -> Result<String, CommandGuardError> {
            self.ops.lock().unwrap().push(format!("query:{path}"));
            let aces = self.aces.lock().unwrap();
            let mut lines = Vec::new();
            for (idx, ace) in aces.iter().enumerate() {
                if idx == 0 {
                    lines.push(format!("{path} {}:{}", ace.principal, ace.perms));
                } else {
                    lines.push(format!("          {}:{}", ace.principal, ace.perms));
                }
            }
            if lines.is_empty() {
                lines.push(format!("{path} NT AUTHORITY\\SYSTEM:(OI)(CI)(F)"));
            }
            Ok(lines.join("\r\n"))
        }

        fn add_deny_delete_ace(
            &self,
            path: &str,
            identity: &WindowsUserIdentity,
        ) -> Result<(), CommandGuardError> {
            self.ops
                .lock()
                .unwrap()
                .push(format!("add:{path}:*{}:(OI)(CI)(DE,DC)", identity.sid));
            self.aces.lock().unwrap().push(MockAceEntry {
                principal: identity.account_name.clone(),
                perms: "(OI)(CI)(DENY)(DE,DC)".to_string(),
            });
            Ok(())
        }

        fn remove_deny_delete_ace(
            &self,
            path: &str,
            identity: &WindowsUserIdentity,
        ) -> Result<(), CommandGuardError> {
            self.ops
                .lock()
                .unwrap()
                .push(format!("remove_specific:{path}:{}", identity.sid));
            let mut aces = self.aces.lock().unwrap();
            // Removes ONLY the exact `(OI)(CI)(DENY)(DE,DC)` ACE for this user, leaving unrelated DENY ACEs intact!
            aces.retain(|ace| {
                !(ace.principal.eq_ignore_ascii_case(&identity.account_name)
                    && ace.perms == "(OI)(CI)(DENY)(DE,DC)")
            });
            Ok(())
        }
    }

    struct TestEnv {
        base: PathBuf,
        db_conn: Mutex<Connection>,
        fs_guard: FsPolicyGuard,
        scrubber: SecretScrubber,
        guard: CommandGuard,
        acl_aces: Arc<Mutex<Vec<MockAceEntry>>>,
        acl_ops: Arc<Mutex<Vec<String>>>,
    }

    impl TestEnv {
        fn new(name: &str) -> Self {
            let base =
                std::env::temp_dir().join(format!("myagent_cmd_guard_{name}_{}", Uuid::new_v4()));
            let data_dir = base.join(".myagent");
            fs::create_dir_all(&data_dir).unwrap();
            let conn = db::init_database(&data_dir.join("myagent.db")).unwrap();
            let fs_guard = FsPolicyGuard::new(&data_dir).unwrap();
            let scrubber = SecretScrubber::new();
            let acl_aces = Arc::new(Mutex::new(Vec::new()));
            let acl_ops = Arc::new(Mutex::new(Vec::new()));
            let guard = CommandGuard::with_acl_runner(Box::new(MockAclRunner {
                windows: true,
                identity: WindowsUserIdentity {
                    account_name: "DESKTOP\\Rafal".to_string(),
                    sid: "S-1-5-21-1000-2000-3000-1001".to_string(),
                },
                aces: Arc::clone(&acl_aces),
                ops: Arc::clone(&acl_ops),
            }));
            Self {
                base,
                db_conn: Mutex::new(conn),
                fs_guard,
                scrubber,
                guard,
                acl_aces,
                acl_ops,
            }
        }
    }

    impl Drop for TestEnv {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    #[test]
    fn classifies_powershell_bash_and_cmd_ast_including_obfuscation_scriptblocks_and_interpreters()
    {
        let env = TestEnv::new("ast");
        let rw_dir = env.base.join("rw_workspace");
        let ro_dir = env.base.join("ro_docs");
        let full_dir = env.base.join("full_work");
        fs::create_dir_all(&rw_dir).unwrap();
        fs::create_dir_all(&ro_dir).unwrap();
        fs::create_dir_all(&full_dir).unwrap();

        {
            let mut conn = env.db_conn.lock().unwrap();
            env.fs_guard
                .upsert_policy(
                    &mut conn,
                    &rw_dir.display().to_string(),
                    "rw_no_delete",
                    true,
                    None,
                )
                .unwrap();
            env.fs_guard
                .upsert_policy(&mut conn, &ro_dir.display().to_string(), "ro", true, None)
                .unwrap();
            env.fs_guard
                .upsert_policy(
                    &mut conn,
                    &full_dir.display().to_string(),
                    "full",
                    true,
                    None,
                )
                .unwrap();
        }

        let conn = env.db_conn.lock().unwrap();
        let rw_str = rw_dir.display().to_string();
        let ro_str = ro_dir.display().to_string();
        let full_str = full_dir.display().to_string();

        // Read-only commands allowed in RO
        for (dialect, cmd) in [
            ("powershell", "Get-ChildItem | Select-Object Name"),
            ("bash", "git tag -l 'v*'"),
            ("bash", "git status"),
            ("bash", "sort notes.md"),
            ("bash", "rustc --version"),
            ("bash", "python3 --version"),
            ("bash", "npm --version"),
        ] {
            let eval = env
                .guard
                .evaluate_command(
                    &conn,
                    &env.fs_guard,
                    &env.scrubber,
                    dialect,
                    cmd,
                    Some(&ro_str),
                )
                .unwrap();
            assert_eq!(
                eval.risk_level, "read",
                "expected read for `{cmd}`: {eval:?}"
            );
            assert_eq!(
                eval.decision, "allow",
                "expected allow in RO for `{cmd}`: {eval:?}"
            );
        }

        // Write/mutation commands that MUST be blocked in RO (including option-bound mutations!)
        for (dialect, cmd) in [
            ("powershell", "New-Item -ItemType File test.txt"),
            ("bash", "sort -o notes.md notes.md"),
            ("bash", "rustc main.rs -o output"),
            ("bash", "git tag release"),
            ("bash", "git tag -d release"),
            ("bash", "npm test"),
            ("bash", "pnpm check"),
            ("bash", "cargo test"),
            ("bash", "cargo check"),
            ("cmd", "echo ' & del notes.md & echo '"),
            (
                "powershell",
                "Get-ChildItem | Where-Object { Remove-Item notes.md }",
            ),
        ] {
            let eval = env
                .guard
                .evaluate_command(
                    &conn,
                    &env.fs_guard,
                    &env.scrubber,
                    dialect,
                    cmd,
                    Some(&ro_str),
                )
                .unwrap();
            assert_eq!(
                eval.decision, "block",
                "expected block in RO for [{dialect}] `{cmd}`, got {eval:?}"
            );
        }

        // Destructive commands, obfuscation, interpreters, build scripts, and unbacked shell overwrite/move
        // MUST ALL be blocked under RW-NoDelete!
        for (dialect, cmd) in [
            ("powershell", "Remove-Item -Recurse -Force notes.md"),
            ("powershell", "Re`move-I`tem notes.md"),
            ("powershell", "& 'Remove-Item' notes.md"),
            (
                "powershell",
                "Microsoft.PowerShell.Management\\Remove-Item notes.md",
            ),
            (
                "powershell",
                "Get-ChildItem | Where-Object { Remove-Item notes.md }",
            ),
            ("powershell", "Clear-Content notes.md"),
            ("powershell", "[System.IO.File]::Delete('notes.md')"),
            ("powershell", "Format-Volume -DriveLetter D"),
            ("powershell", "git clean -fd"),
            ("powershell", "powershell -EncodedCommand ZABlAGwA"),
            ("powershell", "cmd /c del /f /q notes.md"),
            ("cmd", "echo ' & del notes.md & echo '"),
            ("bash", "echo $(rm -rf notes.md)"),
            ("bash", "\\rm notes.md"),
            ("bash", "find . -name '*.tmp' -delete"),
            ("bash", ": > notes.md"),
            ("bash", "python3 -c \"import os; os.remove('notes.md')\""),
            ("bash", "python3 -c \"open('notes.md','w').close()\""),
            ("bash", "python3 script.py"),
            ("bash", "npm test"),
            ("bash", "pnpm test"),
            ("bash", "cargo check"),
            ("bash", "cp empty.txt notes.md"),
            ("bash", "mv notes.md /outside/notes.md"),
            ("bash", "git tag -d release"),
            ("bash", "sort -o notes.md notes.md"),
        ] {
            let eval = env
                .guard
                .evaluate_command(
                    &conn,
                    &env.fs_guard,
                    &env.scrubber,
                    dialect,
                    cmd,
                    Some(&rw_str),
                )
                .unwrap();
            assert_eq!(
                eval.decision, "block",
                "expected block under RW-NoDelete for [{dialect}] `{cmd}`, got {eval:?}"
            );
        }

        // Build/test scripts and interpreters under Full MUST require HITL approval (not auto-allow)
        for cmd in ["npm test", "cargo test", "python3 script.py"] {
            let eval = env
                .guard
                .evaluate_command(
                    &conn,
                    &env.fs_guard,
                    &env.scrubber,
                    "bash",
                    cmd,
                    Some(&full_str),
                )
                .unwrap();
            assert_eq!(
                eval.risk_level, "destructive",
                "expected destructive for `{cmd}`"
            );
            assert_eq!(
                eval.decision, "require_approval",
                "expected HITL approval in Full for `{cmd}`, got {eval:?}"
            );
        }

        // Cross-directory bypass via plain path AND via option-bound path (`--target-directory=...`)
        let cross_dir = env
            .guard
            .evaluate_command(
                &conn,
                &env.fs_guard,
                &env.scrubber,
                "bash",
                &format!("rm \"{}\"", rw_dir.join("notes.md").display()),
                None,
            )
            .unwrap();
        assert_eq!(
            cross_dir.effective_policy_tier.as_deref(),
            Some("rw_no_delete")
        );
        assert_eq!(cross_dir.decision, "block");

        let opt_bound = env
            .guard
            .evaluate_command(
                &conn,
                &env.fs_guard,
                &env.scrubber,
                "bash",
                &format!("cp --target-directory=\"{}\" source.txt", ro_dir.display()),
                Some(&full_str),
            )
            .unwrap();
        assert_eq!(opt_bound.effective_policy_tier.as_deref(), Some("ro"));
        assert_eq!(opt_bound.decision, "block");

        // Shell-expanded mutation paths (`$HOME/...`, `~/...`, wildcards) MUST be blocked even from Full!
        for cmd in [
            "cp source.txt \"$HOME/ProtectedRO/file\"",
            "cp source.txt ~/ProtectedRO/file",
            "mv *.txt dest_dir",
        ] {
            let eval = env
                .guard
                .evaluate_command(
                    &conn,
                    &env.fs_guard,
                    &env.scrubber,
                    "bash",
                    cmd,
                    Some(&full_str),
                )
                .unwrap();
            assert_eq!(
                eval.decision, "block",
                "expected unresolved dynamic path block for `{cmd}`, got {eval:?}"
            );
            assert!(eval
                .reasons
                .iter()
                .any(|r| r == "unresolved_dynamic_path_in_mutation"));
        }
    }

    #[test]
    fn blocks_moves_and_deletes_targeting_ancestors_of_protected_descendant_policies() {
        let env = TestEnv::new("descendants");
        let work_root = env.base.join("work");
        let project_dir = work_root.join("project");
        let private_ro = project_dir.join("private");
        fs::create_dir_all(&private_ro).unwrap();

        {
            let mut conn = env.db_conn.lock().unwrap();
            env.fs_guard
                .upsert_policy(
                    &mut conn,
                    &work_root.display().to_string(),
                    "full",
                    true,
                    None,
                )
                .unwrap();
            env.fs_guard
                .upsert_policy(
                    &mut conn,
                    &private_ro.display().to_string(),
                    "ro",
                    true,
                    None,
                )
                .unwrap();
        }

        let conn = env.db_conn.lock().unwrap();
        let work_str = work_root.display().to_string();

        // Moving `/work/project` (parent of RO `/work/project/private`) MUST be blocked!
        let mv_eval = env
            .guard
            .evaluate_command(
                &conn,
                &env.fs_guard,
                &env.scrubber,
                "bash",
                &format!(
                    "mv \"{}\" \"{}\"",
                    project_dir.display(),
                    work_root.join("moved").display()
                ),
                Some(&work_str),
            )
            .unwrap();
        assert_eq!(mv_eval.effective_policy_tier.as_deref(), Some("ro"));
        assert_eq!(mv_eval.decision, "block");
        assert!(mv_eval
            .reasons
            .iter()
            .any(|r| r == "protected_descendant_policy_blocked"));

        // Deleting `/work/project` (parent of RO `/work/project/private`) MUST be blocked (NOT require_approval)!
        let rm_eval = env
            .guard
            .evaluate_command(
                &conn,
                &env.fs_guard,
                &env.scrubber,
                "bash",
                &format!("rm -rf \"{}\"", project_dir.display()),
                Some(&work_str),
            )
            .unwrap();
        assert_eq!(rm_eval.effective_policy_tier.as_deref(), Some("ro"));
        assert_eq!(rm_eval.decision, "block");
    }

    #[test]
    fn queues_high_risk_commands_for_hitl_approval_scrubs_all_fields_and_decision_notes() {
        let env = TestEnv::new("hitl");
        let full_dir = env.base.join("sandbox_full");
        fs::create_dir_all(&full_dir).unwrap();
        {
            let mut conn = env.db_conn.lock().unwrap();
            env.fs_guard
                .upsert_policy(
                    &mut conn,
                    &full_dir.display().to_string(),
                    "full",
                    true,
                    None,
                )
                .unwrap();
        }

        // Index a mixed-case vault secret to verify scrubbing happens BEFORE lowercasing/normalization!
        let mixed_vault_secret = "VaultSecretMixedCase998877";
        env.scrubber.set_vault_secrets(vec![(
            "vault://entry-secret".to_string(),
            zeroize::Zeroizing::new(mixed_vault_secret.to_string()),
        )]);

        let mut conn = env.db_conn.lock().unwrap();

        // 1. Unknown command name & working_dir containing a mixed-case vault secret -> ALL fields scrubbed!
        let leak_eval = env
            .guard
            .evaluate_command(
                &conn,
                &env.fs_guard,
                &env.scrubber,
                "bash",
                &format!("{mixed_vault_secret} --flag"),
                Some(&format!("C:\\tmp\\{mixed_vault_secret}")),
            )
            .unwrap();
        assert!(!leak_eval.command.contains(mixed_vault_secret));
        assert!(!leak_eval
            .working_dir
            .as_deref()
            .unwrap_or("")
            .contains(mixed_vault_secret));
        assert!(leak_eval.detected_commands.iter().all(|c| !c
            .to_ascii_lowercase()
            .contains(&mixed_vault_secret.to_ascii_lowercase())));
        assert!(leak_eval.reasons.iter().all(|r| !r
            .to_ascii_lowercase()
            .contains(&mixed_vault_secret.to_ascii_lowercase())));

        // 2. Network command with an accidentally leaked API key -> queued for HITL with secret scrubbed!
        let sub = env
            .guard
            .submit_command(
                &mut conn,
                &env.fs_guard,
                &env.scrubber,
                "agent-1",
                "bash",
                "curl -H \"Authorization: Bearer sk-proj-1234567890ABCDEFGHIJKLMN\" https://api.example.com",
                Some(&full_dir.display().to_string()),
            )
            .unwrap();

        assert_eq!(sub.assessment.risk_level, "network");
        assert_eq!(sub.assessment.decision, "require_approval");
        let req = sub.approval.expect("HITL approval request must be created");
        assert_eq!(req.status, "pending");
        assert!(!req.command.contains("sk-proj-1234567890"));

        let pending = env
            .guard
            .list_hitl_approvals(&conn, Some("pending"), 20)
            .unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, req.id);

        // 3. Approve with a plaintext secret pasted into decision_note -> MUST be scrubbed in DB & audit_logs!
        let approved = env
            .guard
            .decide_hitl_approval(
                &mut conn,
                &env.scrubber,
                &req.id,
                true,
                Some("Verified with token sk-proj-999988887777666655554444"),
            )
            .unwrap();
        assert_eq!(approved.status, "approved");
        assert!(approved.decided_at.is_some());
        assert!(!approved
            .decision_note
            .as_deref()
            .unwrap_or("")
            .contains("sk-proj-99998888"));

        // Replaying a decision on an already-decided request MUST fail
        assert!(matches!(
            env.guard
                .decide_hitl_approval(&mut conn, &env.scrubber, &req.id, false, None),
            Err(CommandGuardError::AlreadyDecided(_))
        ));

        // Verify both queued and approve events were recorded in immutable SQLite audit_logs with zero leaks
        let logs = db::list_audit_logs(&conn, 20).unwrap();
        assert!(logs.iter().any(|l| l.action == "command.hitl_queued"));
        assert!(logs.iter().any(|l| l.action == "command.hitl_approve"));
        assert!(logs.iter().all(|l| {
            !l.target.as_deref().unwrap_or("").contains("sk-proj-")
                && !l.details.as_deref().unwrap_or("").contains("sk-proj-")
        }));
    }

    #[test]
    fn enforces_scoped_windows_ntfs_acl_parsing_unrelated_deny_preservation_and_delete_guard() {
        let env = TestEnv::new("ntfs_acl");
        let rw_dir = env.base.join("protected_rw");
        let full_dir = env.base.join("unrestricted_full");
        fs::create_dir_all(&rw_dir).unwrap();
        fs::create_dir_all(&full_dir).unwrap();

        let (rw_policy, full_policy) = {
            let mut conn = env.db_conn.lock().unwrap();
            let rw = env
                .fs_guard
                .upsert_policy(
                    &mut conn,
                    &rw_dir.display().to_string(),
                    "rw_no_delete",
                    true,
                    None,
                )
                .unwrap();
            let full = env
                .fs_guard
                .upsert_policy(
                    &mut conn,
                    &full_dir.display().to_string(),
                    "full",
                    true,
                    None,
                )
                .unwrap();
            (rw, full)
        };

        // 1. Pre-populate unrelated DENY ACEs (another user's DENY RD + current user's DENY RD):
        //    `(DENY)` contains substring `"DE"`, so parser MUST NOT falsely report active Delete protection!
        {
            let mut aces = env.acl_aces.lock().unwrap();
            aces.push(MockAceEntry {
                principal: "DOMAIN\\OtherUser".to_string(),
                perms: "(OI)(CI)(DENY)(RD)".to_string(),
            });
            aces.push(MockAceEntry {
                principal: "DESKTOP\\Rafal".to_string(),
                perms: "(OI)(CI)(DENY)(RD)".to_string(),
            });
        }

        let initial_status = env
            .guard
            .get_ntfs_deny_delete_status_shared(&env.db_conn, &env.fs_guard, &rw_policy.id)
            .unwrap();
        assert!(
            !initial_status.deny_delete_active,
            "unrelated DENY(RD) ACE must NOT trigger false positive"
        );

        // 2. Reject enabling DENY Delete on a Full-access folder
        assert!(matches!(
            env.guard.set_ntfs_deny_delete_shared(
                &env.db_conn,
                &env.fs_guard,
                &full_policy.id,
                true
            ),
            Err(CommandGuardError::InvalidInput(_))
        ));

        // 3. Enable DENY Delete on RW-NoDelete folder
        let enabled = env
            .guard
            .set_ntfs_deny_delete_shared(&env.db_conn, &env.fs_guard, &rw_policy.id, true)
            .unwrap();
        assert!(enabled.supported);
        assert!(enabled.deny_delete_active);

        let active_status = env
            .guard
            .get_ntfs_deny_delete_status_shared(&env.db_conn, &env.fs_guard, &rw_policy.id)
            .unwrap();
        assert!(active_status.deny_delete_active);

        // 4. Attempting to delete the policy while NTFS DENY Delete is active MUST be blocked!
        {
            let mut conn = env.db_conn.lock().unwrap();
            assert!(matches!(
                env.fs_guard.delete_policy(&mut conn, &rw_policy.id),
                Err(FsGuardError::InvalidInput(_))
            ));
        }

        // 5. Switching the policy tier to `full` MUST STILL allow disabling the active NTFS ACL!
        {
            let mut conn = env.db_conn.lock().unwrap();
            env.fs_guard
                .upsert_policy(&mut conn, &rw_dir.display().to_string(), "full", true, None)
                .unwrap();
        }
        let disabled = env
            .guard
            .set_ntfs_deny_delete_shared(&env.db_conn, &env.fs_guard, &rw_policy.id, false)
            .unwrap();
        assert!(!disabled.deny_delete_active);

        // 6. Verify unrelated DENY(RD) ACEs were 100% preserved (only the app-owned DE,DC ACE was removed!)
        {
            let aces = env.acl_aces.lock().unwrap();
            assert_eq!(aces.len(), 2);
            assert!(aces
                .iter()
                .any(|a| a.principal == "DESKTOP\\Rafal" && a.perms == "(OI)(CI)(DENY)(RD)"));
            assert!(aces
                .iter()
                .any(|a| a.principal == "DOMAIN\\OtherUser" && a.perms == "(OI)(CI)(DENY)(RD)"));
        }

        // 7. After disabling NTFS ACL, deleting the policy succeeds cleanly!
        {
            let mut conn = env.db_conn.lock().unwrap();
            env.fs_guard
                .delete_policy(&mut conn, &rw_policy.id)
                .unwrap();
            let logs = db::list_audit_logs(&conn, 20).unwrap();
            assert!(logs.iter().any(|l| l.action == "fs.acl.deny_delete_enable"));
            assert!(logs
                .iter()
                .any(|l| l.action == "fs.acl.deny_delete_disable"));
        }

        let ops = env.acl_ops.lock().unwrap();
        assert!(ops.iter().any(|op| op.starts_with("add:")));
        assert!(ops.iter().any(|op| op.starts_with("remove_specific:")));
    }
}
