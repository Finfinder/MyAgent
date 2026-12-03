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

// -----------------------------------------------------------------------------
// Shell AST Representation & Lexer / Recursive-Descent Parser
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
enum RedirectionKind {
    Truncate,
    Append,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AstRedirection {
    kind: RedirectionKind,
    target: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AstCommand {
    /// Canonicalized command name (module/path prefixes stripped, backtick/backslash escapes resolved).
    command_name: String,
    /// Raw command token before normalization (to detect dynamic `$var` or expression invocations).
    raw_command_token: String,
    args: Vec<String>,
    redirections: Vec<AstRedirection>,
    /// True if invoked via PowerShell call operator `&` or `.` on a dynamic expression.
    dynamic_invocation: bool,
}

#[derive(Debug, Clone)]
enum Token {
    Word { text: String, was_quoted: bool },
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

fn tokenize_shell(input: &str, dialect: ShellDialect) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = input.chars().collect();
    let len = chars.len();
    let mut i = 0usize;
    let mut tokens: Vec<Token> = Vec::new();
    let mut cur_word = String::new();
    let mut cur_has_word = false;
    let mut cur_was_quoted = false;

    let flush_word = |tokens: &mut Vec<Token>,
                      cur_word: &mut String,
                      cur_has_word: &mut bool,
                      cur_was_quoted: &mut bool| {
        if *cur_has_word {
            tokens.push(Token::Word {
                text: std::mem::take(cur_word),
                was_quoted: *cur_was_quoted,
            });
            *cur_has_word = false;
            *cur_was_quoted = false;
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
            } else {
                flush_word(
                    &mut tokens,
                    &mut cur_word,
                    &mut cur_has_word,
                    &mut cur_was_quoted,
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

        // Command substitution `$(...)`
        if ch == '$' && i + 1 < len && chars[i + 1] == '(' {
            let (inner, next_i) = read_balanced_group(&chars, i + 2, '(', ')', dialect)?;
            tokens.push(Token::Subshell(inner));
            i = next_i;
            continue;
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

        // Single-quoted literal string
        if ch == '\'' {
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

        // Double-quoted string (detecting embedded `$(...)` and Bash backtick substitutions!)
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
                if c == '$' && i + 1 < len && chars[i + 1] == '(' {
                    let (inner, next_i) = read_balanced_group(&chars, i + 2, '(', ')', dialect)?;
                    tokens.push(Token::Subshell(inner));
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
                    continue;
                }
                if c == '"' {
                    closed = true;
                    i += 1;
                    break;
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
                    // Line continuation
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

        cur_has_word = true;
        cur_word.push(ch);
        i += 1;
    }

    flush_word(
        &mut tokens,
        &mut cur_word,
        &mut cur_has_word,
        &mut cur_was_quoted,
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

        if ch == '\'' {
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

    let mut cur_words: Vec<(String, bool)> = Vec::new();
    let mut cur_redirs: Vec<AstRedirection> = Vec::new();
    let mut pending_redir: Option<RedirectionKind> = None;

    let finalize_cmd = |words: &mut Vec<(String, bool)>,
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
                let (ref tok, quoted) = drained[start_idx];
                if !quoted && is_env_assignment(tok) {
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
        let first_word = &drained[start_idx].0;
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
            let target = &drained[start_idx].0;
            if target.starts_with('$') || target.contains('+') {
                dynamic_invocation = true;
            }
        }

        // Unwrap `sudo`, `env`, `command`, `nohup`, `nice`, `time`, `xargs` wrappers
        while start_idx + 1 < drained.len() {
            let norm = normalize_command_name(&drained[start_idx].0);
            if matches!(norm.as_str(), "sudo" | "env" | "command" | "nohup" | "time") {
                start_idx += 1;
                while start_idx < drained.len() && drained[start_idx].0.starts_with('-') {
                    start_idx += 1;
                }
            } else {
                break;
            }
        }

        if start_idx >= drained.len() {
            return;
        }

        let (raw_cmd, _) = drained.remove(start_idx);
        let args: Vec<String> = drained
            .into_iter()
            .skip(start_idx)
            .map(|(w, _)| w)
            .collect();
        if raw_cmd.starts_with('$') {
            dynamic_invocation = true;
        }
        let command_name = normalize_command_name(&raw_cmd);

        commands.push(AstCommand {
            command_name,
            raw_command_token: raw_cmd,
            args,
            redirections: drained_redirs,
            dynamic_invocation,
        });
    };

    for token in tokens {
        match token {
            Token::Subshell(inner) => {
                // If this was part of `& (...)` in PowerShell, flag dynamic invocation if needed.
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
            Token::Word { text, was_quoted } => {
                if let Some(kind) = pending_redir.take() {
                    cur_redirs.push(AstRedirection {
                        kind,
                        target: Some(text),
                    });
                } else {
                    cur_words.push((text, was_quoted));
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
                let lower = arg.to_ascii_lowercase();
                if matches!(lower.as_str(), "-c" | "-command" | "/c") {
                    if let Some(script) = cmd.args.get(idx + 1) {
                        return Some((ShellDialect::PowerShell, script.clone()));
                    }
                }
            }
            None
        }
        "bash" | "sh" | "zsh" => {
            for (idx, arg) in cmd.args.iter().enumerate() {
                if arg == "-c" || arg == "-lc" {
                    if let Some(script) = cmd.args.get(idx + 1) {
                        return Some((ShellDialect::Bash, script.clone()));
                    }
                }
            }
            None
        }
        "cmd" => {
            for (idx, arg) in cmd.args.iter().enumerate() {
                let lower = arg.to_ascii_lowercase();
                if matches!(lower.as_str(), "/c" | "/k") {
                    let rest = cmd.args.get(idx + 1..)?.join(" ");
                    if !rest.is_empty() {
                        return Some((ShellDialect::Cmd, rest));
                    }
                }
            }
            None
        }
        _ => None,
    }
}

// -----------------------------------------------------------------------------
// Command Risk Classifier & Policy Guard
// -----------------------------------------------------------------------------

struct ClassificationResult {
    risk: CommandRiskLevel,
    catastrophic: bool,
    has_delete_or_truncate: bool,
    has_overwrite_redirect: bool,
    has_unknown_command: bool,
    reasons: Vec<String>,
    detected_commands: Vec<String>,
    candidate_paths: Vec<String>,
}

fn classify_ast(input: &str, dialect: ShellDialect) -> ClassificationResult {
    let parsed = parse_ast(input, dialect, 0);
    let mut risk = CommandRiskLevel::Read;
    let mut catastrophic = false;
    let mut has_delete_or_truncate = false;
    let mut has_overwrite_redirect = false;
    let mut has_unknown_command = false;
    let mut reasons: BTreeSet<String> = BTreeSet::new();
    let mut detected_commands: BTreeSet<String> = BTreeSet::new();
    let mut candidate_paths: Vec<String> = Vec::new();

    if let Some(err) = parsed.syntax_error {
        risk = CommandRiskLevel::Destructive;
        catastrophic = true;
        reasons.insert(format!("unparseable_command:{err}"));
    }

    if parsed.commands.is_empty() && reasons.is_empty() {
        reasons.insert("empty_command".to_string());
    }

    // Detect PowerShell .NET static calls anywhere in raw input as defense-in-depth
    let lower_input = input.to_ascii_lowercase();
    if lower_input.contains("::delete(") || lower_input.contains("::delete (") {
        risk = CommandRiskLevel::Destructive;
        has_delete_or_truncate = true;
        reasons.insert("dotnet_destructive_call:delete".to_string());
    }
    if lower_input.contains("::writeall") || lower_input.contains("::create(") {
        risk = risk.max(CommandRiskLevel::Write);
        reasons.insert("dotnet_file_write".to_string());
    }
    if lower_input.contains("webclient") || lower_input.contains("httpclient") {
        risk = risk.max(CommandRiskLevel::Network);
        reasons.insert("dotnet_network_client".to_string());
    }

    for cmd in &parsed.commands {
        detected_commands.insert(cmd.command_name.clone());

        // Collect potential filesystem path arguments & redirection targets for policy tier inspection
        for arg in &cmd.args {
            if ((!arg.starts_with('-') && !arg.starts_with('/')) || looks_like_unix_path(arg))
                && !arg.is_empty()
                && !arg.contains("://")
            {
                candidate_paths.push(arg.clone());
            }
        }
        for redir in &cmd.redirections {
            if let Some(ref target) = redir.target {
                candidate_paths.push(target.clone());
            }
            match redir.kind {
                RedirectionKind::Truncate => {
                    has_overwrite_redirect = true;
                    risk = risk.max(CommandRiskLevel::Write);
                    reasons.insert("redirect_overwrite_truncate".to_string());
                    // `: > file`, `"" > file`, `$null > file`, `echo -n > file` => truncate-to-zero!
                    if matches!(cmd.command_name.as_str(), ":" | "<redirect>" | "$null")
                        || (cmd.command_name == "echo"
                            && cmd.args.iter().all(|a| a == "-n" || a.is_empty()))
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
            reasons.insert(format!(
                "dynamic_command_invocation:{}",
                cmd.raw_command_token
            ));
            continue;
        }

        let name = cmd.command_name.as_str();
        let lower_args: Vec<String> = cmd.args.iter().map(|a| a.to_ascii_lowercase()).collect();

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
                reasons.insert("encoded_powershell_command".to_string());
                continue;
            }
            // If -Command is given a dynamic variable (`$cmd`), fail closed.
            if lower_args
                .windows(2)
                .any(|w| matches!(w[0].as_str(), "-c" | "-command") && w[1].starts_with('$'))
            {
                risk = CommandRiskLevel::Destructive;
                has_delete_or_truncate = true;
                reasons.insert("dynamic_nested_shell".to_string());
                continue;
            }
        }

        // Dynamic eval builtins
        if matches!(name, "iex" | "invoke-expression" | "eval") {
            risk = CommandRiskLevel::Destructive;
            has_delete_or_truncate = true;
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

        // Context-sensitive commands: `git`, `find`, `icacls`, `vssadmin`, `wbadmin`, `cipher`, `python`/`node`
        match name {
            "git" => {
                classify_git_command(
                    &lower_args,
                    &mut risk,
                    &mut has_delete_or_truncate,
                    &mut reasons,
                );
                continue;
            }
            "find" => {
                if lower_args
                    .iter()
                    .any(|a| matches!(a.as_str(), "-delete" | "-exec" | "-execdir" | "-ok"))
                {
                    risk = CommandRiskLevel::Destructive;
                    has_delete_or_truncate = true;
                    reasons.insert("destructive_find_action".to_string());
                } else {
                    reasons.insert("read_command:find".to_string());
                }
                continue;
            }
            "icacls" | "takeown" | "cacls" => {
                if lower_args.iter().any(|a| {
                    a.starts_with("/deny")
                        || a.starts_with("/remove")
                        || a.starts_with("/reset")
                        || a.starts_with("/grant")
                }) || name == "takeown"
                {
                    risk = CommandRiskLevel::Destructive;
                    has_delete_or_truncate = true;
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
            "python" | "python3" | "py" | "node" | "perl" | "ruby" => {
                classify_inline_interpreter(
                    name,
                    &cmd.args,
                    &mut risk,
                    &mut has_delete_or_truncate,
                    &mut reasons,
                );
                continue;
            }
            "powershell" | "pwsh" | "bash" | "sh" | "zsh" | "cmd" => {
                // Nested script was already extracted and parsed above; if no script flag was passed, treat as write.
                if extract_nested_shell_script(cmd).is_none() {
                    risk = risk.max(CommandRiskLevel::Write);
                    reasons.insert(format!("nested_shell:{name}"));
                }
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

        // Write / mutation commands
        if matches!(
            name,
            "set-content"
                | "sc"
                | "add-content"
                | "ac"
                | "out-file"
                | "new-item"
                | "ni"
                | "copy-item"
                | "cp"
                | "cpi"
                | "move-item"
                | "mv"
                | "mi"
                | "rename-item"
                | "rni"
                | "mkdir"
                | "md"
                | "touch"
                | "tee"
                | "sed"
                | "chmod"
                | "chown"
                | "npm"
                | "pnpm"
                | "pip"
                | "pip3"
                | "cargo"
                | "tar"
                | "unzip"
                | "expand-archive"
                | "compress-archive"
        ) {
            // Check for `Set-Content -Value ""` truncate-to-zero or `Out-File` overwrite
            if matches!(name, "set-content" | "sc" | "out-file") {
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
            if matches!(name, "npm" | "pnpm" | "pip" | "pip3" | "cargo")
                && lower_args.first().is_some_and(|sub| {
                    matches!(
                        sub.as_str(),
                        "--version" | "-v" | "list" | "ls" | "test" | "check"
                    )
                })
            {
                reasons.insert(format!("read_command:{name}"));
            } else {
                risk = risk.max(CommandRiskLevel::Write);
                reasons.insert(format!("write_command:{name}"));
            }
            continue;
        }

        // Known safe read-only commands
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
                | "rg"
                | "pwd"
                | "get-location"
                | "gl"
                | "whoami"
                | "hostname"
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
                | "sort"
                | "uniq"
                | "measure-object"
                | "format-table"
                | "ft"
                | "format-list"
                | "fl"
                | "get-date"
                | "date"
                | "uname"
                | "rustc"
                | "<redirect>"
        ) {
            continue;
        }

        // Unknown command: fail-safe as Write + flag unknown so RO blocks it and higher tiers require HITL approval
        has_unknown_command = true;
        risk = risk.max(CommandRiskLevel::Write);
        reasons.insert(format!("unknown_command:{name}"));
    }

    ClassificationResult {
        risk,
        catastrophic,
        has_delete_or_truncate,
        has_overwrite_redirect,
        has_unknown_command,
        reasons: reasons.into_iter().collect(),
        detected_commands: detected_commands.into_iter().collect(),
        candidate_paths,
    }
}

fn classify_git_command(
    lower_args: &[String],
    risk: &mut CommandRiskLevel,
    has_delete_or_truncate: &mut bool,
    reasons: &mut BTreeSet<String>,
) {
    let sub = lower_args
        .iter()
        .find(|a| !a.starts_with('-'))
        .map(String::as_str)
        .unwrap_or("");

    match sub {
        "clean" => {
            if lower_args
                .iter()
                .any(|a| a == "--force" || (a.starts_with('-') && a.contains('f')))
            {
                *risk = CommandRiskLevel::Destructive;
                *has_delete_or_truncate = true;
                reasons.insert("destructive_git:clean_force".to_string());
            } else {
                *risk = (*risk).max(CommandRiskLevel::Read);
            }
        }
        "reset" => {
            if lower_args.iter().any(|a| a == "--hard") {
                *risk = CommandRiskLevel::Destructive;
                *has_delete_or_truncate = true;
                reasons.insert("destructive_git:reset_hard".to_string());
            } else {
                *risk = (*risk).max(CommandRiskLevel::Write);
                reasons.insert("write_git:reset".to_string());
            }
        }
        "rm" => {
            *risk = CommandRiskLevel::Destructive;
            *has_delete_or_truncate = true;
            reasons.insert("destructive_git:rm".to_string());
        }
        "push" => {
            if lower_args
                .iter()
                .any(|a| matches!(a.as_str(), "-f" | "--force" | "--force-with-lease"))
            {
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
            if lower_args
                .iter()
                .any(|a| matches!(a.as_str(), "-d" | "-D" | "--delete"))
            {
                *risk = CommandRiskLevel::Destructive;
                *has_delete_or_truncate = true;
                reasons.insert("destructive_git:branch_delete".to_string());
            }
        }
        "checkout" | "restore" => {
            if lower_args.iter().any(|a| a == "." || a == "--") {
                *risk = CommandRiskLevel::Destructive;
                *has_delete_or_truncate = true;
                reasons.insert(format!("destructive_git:{sub}_discard"));
            } else {
                *risk = (*risk).max(CommandRiskLevel::Write);
                reasons.insert(format!("write_git:{sub}"));
            }
        }
        "status" | "log" | "diff" | "show" | "rev-parse" | "describe" | "tag" => {}
        _ => {
            *risk = (*risk).max(CommandRiskLevel::Write);
            reasons.insert(format!("write_git:{sub}"));
        }
    }
}

fn classify_inline_interpreter(
    name: &str,
    args: &[String],
    risk: &mut CommandRiskLevel,
    has_delete_or_truncate: &mut bool,
    reasons: &mut BTreeSet<String>,
) {
    let mut inline_code: Option<&str> = None;
    for (idx, arg) in args.iter().enumerate() {
        if matches!(arg.as_str(), "-c" | "-e" | "--eval") {
            inline_code = args.get(idx + 1).map(String::as_str);
            break;
        }
    }

    if let Some(code) = inline_code {
        let lower = code.to_ascii_lowercase();
        let destructive_patterns = [
            "os.remove",
            "os.unlink",
            "os.rmdir",
            "shutil.rmtree",
            "path.unlink",
            "fs.rm",
            "rmsync",
            "unlinksync",
            "rmdirsync",
            "unlink(",
            "truncate(",
            "rimraf",
        ];
        if destructive_patterns.iter().any(|pat| lower.contains(pat)) {
            *risk = CommandRiskLevel::Destructive;
            *has_delete_or_truncate = true;
            reasons.insert(format!("destructive_inline_script:{name}"));
        } else {
            *risk = (*risk).max(CommandRiskLevel::Write);
            reasons.insert(format!("inline_script:{name}"));
        }
    } else if args
        .first()
        .is_some_and(|a| matches!(a.as_str(), "--version" | "-V" | "-v"))
    {
        reasons.insert(format!("read_command:{name}"));
    } else {
        *risk = (*risk).max(CommandRiskLevel::Write);
        reasons.insert(format!("script_execution:{name}"));
    }
}

fn looks_like_unix_path(arg: &str) -> bool {
    arg.starts_with('/') && arg.len() > 1 && arg.contains('/')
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
    let p = Path::new(arg);
    if p.is_absolute() {
        return Some(p.to_path_buf());
    }
    working_dir.map(|cwd| cwd.join(p))
}

// -----------------------------------------------------------------------------
// CommandGuard Service (Evaluation, HITL Queue, Audit Logging, NTFS ACL)
// -----------------------------------------------------------------------------

pub trait AclCommandRunner: Send + Sync {
    fn is_windows(&self) -> bool;
    fn current_user_sid(&self) -> Result<String, CommandGuardError>;
    fn run_icacls(&self, args: &[String]) -> Result<String, CommandGuardError>;
}

pub struct SystemAclRunner;

impl AclCommandRunner for SystemAclRunner {
    fn is_windows(&self) -> bool {
        cfg!(target_os = "windows")
    }

    fn current_user_sid(&self) -> Result<String, CommandGuardError> {
        #[cfg(target_os = "windows")]
        {
            let out = run_tool_with_timeout(
                "whoami",
                &["/user", "/fo", "csv", "/nh"],
                std::time::Duration::from_secs(3),
            )?;
            // Output format: `"DOMAIN\User","S-1-5-21-..."`
            let sid = out
                .trim()
                .rsplit(',')
                .next()
                .map(|s| s.trim().trim_matches('"').to_string())
                .filter(|s| s.starts_with("S-1-"))
                .ok_or_else(|| {
                    CommandGuardError::AclFailed(
                        "failed to parse current user SID from whoami".to_string(),
                    )
                })?;
            Ok(sid)
        }
        #[cfg(not(target_os = "windows"))]
        {
            Err(CommandGuardError::AclFailed(
                "Windows NTFS ACLs are only supported on Windows".to_string(),
            ))
        }
    }

    fn run_icacls(&self, args: &[String]) -> Result<String, CommandGuardError> {
        #[cfg(target_os = "windows")]
        {
            let str_args: Vec<&str> = args.iter().map(String::as_str).collect();
            run_tool_with_timeout("icacls", &str_args, std::time::Duration::from_secs(5))
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = args;
            Err(CommandGuardError::AclFailed(
                "icacls is only available on Windows".to_string(),
            ))
        }
    }
}

#[cfg(target_os = "windows")]
fn run_tool_with_timeout(
    program: &str,
    args: &[&str],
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

    /// Evaluates a shell command via the AST classifier against active `FsPolicyGuard` rules.
    /// Does not enqueue a HITL request (use `submit_command` to enqueue and audit execution intent).
    pub fn evaluate_command(
        &self,
        conn: &Connection,
        fs_guard: &FsPolicyGuard,
        scrubber: &SecretScrubber,
        dialect_str: &str,
        raw_command: &str,
        working_dir: Option<&str>,
    ) -> Result<CommandAssessment, CommandGuardError> {
        let dialect = ShellDialect::parse(dialect_str)?;
        let trimmed_cmd = raw_command.trim();
        if trimmed_cmd.is_empty() {
            return Err(CommandGuardError::InvalidInput(
                "command cannot be empty".to_string(),
            ));
        }

        let normalized_cwd = working_dir
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        let cwd_path = normalized_cwd.as_deref().map(Path::new);

        let mut classification = classify_ast(trimmed_cmd, dialect);
        let mut effective_tier: Option<String> = None;
        let mut touches_protected_data_dir = false;

        // Inspect working directory policy tier
        if let Some(cwd) = cwd_path {
            if fs_guard.is_protected_data_path(cwd, classification.has_delete_or_truncate) {
                touches_protected_data_dir = true;
            }
            if let Some(policy) = fs_guard.effective_policy_for_path(conn, cwd)? {
                effective_tier = Some(policy.tier);
            }
        }

        // Inspect every path-like argument and redirection target so agents cannot escape
        // a stricter policy (e.g. `RW-NoDelete`) by running from another working directory!
        for raw_arg in &classification.candidate_paths {
            if let Some(resolved_candidate) = resolve_candidate_path(raw_arg, cwd_path) {
                if fs_guard.is_protected_data_path(
                    &resolved_candidate,
                    classification.has_delete_or_truncate,
                ) {
                    touches_protected_data_dir = true;
                }
                if let Some(policy) =
                    fs_guard.effective_policy_for_path(conn, &resolved_candidate)?
                {
                    let stricter = effective_tier
                        .as_deref()
                        .is_none_or(|cur| tier_strictness(&policy.tier) > tier_strictness(cur));
                    if stricter {
                        effective_tier = Some(policy.tier);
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
                    } else if classification.risk == CommandRiskLevel::Network
                        || classification.has_overwrite_redirect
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

        // Scrub any accidental plaintext secrets before returning or persisting command text!
        let safe_command = scrubber.scrub(trimmed_cmd).scrubbed_text;

        Ok(CommandAssessment {
            command: safe_command,
            dialect: dialect.as_str().to_string(),
            working_dir: normalized_cwd,
            effective_policy_tier: effective_tier,
            risk_level: classification.risk.as_str().to_string(),
            decision: decision.to_string(),
            reasons: classification.reasons,
            detected_commands: classification.detected_commands,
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

        let details = format!(
            "dialect={};risk={};tier={};reasons={}",
            assessment.dialect,
            assessment.risk_level,
            assessment
                .effective_policy_tier
                .as_deref()
                .unwrap_or("none"),
            assessment.reasons.join(",")
        );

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
    /// Rejects replay/modification of already-decided requests and logs the decision to `audit_logs`.
    pub fn decide_hitl_approval(
        &self,
        conn: &mut Connection,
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
            .map(ToOwned::to_owned);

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

    /// Queries whether Windows NTFS ACL `DENY Delete` (`DE,DC`) is currently active on a policy folder
    /// without holding `db_conn` across subprocess execution.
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

        let output = self
            .acl_runner
            .run_icacls(std::slice::from_ref(&policy.root_path))?;
        let active = output.contains("(DENY)") && (output.contains("DE") || output.contains("DC"));
        Ok(NtfsAclStatus {
            supported: true,
            policy_id: policy.id,
            root_path: policy.root_path,
            deny_delete_active: active,
            details: if active {
                "Windows NTFS DENY (DE,DC) ACE active".to_string()
            } else {
                "No DENY Delete ACE configured".to_string()
            },
        })
    }

    /// Enables or disables optional Windows NTFS ACL `DENY Delete` (`(OI)(CI)(DE,DC)`) on a
    /// validated `RO` or `RW-NoDelete` policy folder without holding `db_conn` during `whoami`/`icacls`.
    pub fn set_ntfs_deny_delete_shared(
        &self,
        db_conn: &std::sync::Mutex<Connection>,
        fs_guard: &FsPolicyGuard,
        policy_id: &str,
        enabled: bool,
    ) -> Result<NtfsAclStatus, CommandGuardError> {
        let policy = {
            let conn = db_conn
                .lock()
                .map_err(|e| CommandGuardError::Database(e.to_string()))?;
            let (p, _) = fs_guard.get_validated_policy_by_id(&conn, policy_id)?;
            p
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

        let sid = self.acl_runner.current_user_sid()?;
        let principal = format!("*{sid}");
        let args = if enabled {
            vec![
                policy.root_path.clone(),
                "/deny".to_string(),
                format!("{principal}:(OI)(CI)(DE,DC)"),
            ]
        } else {
            vec![policy.root_path.clone(), "/remove:d".to_string(), principal]
        };

        self.acl_runner.run_icacls(&args)?;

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
                "Removed Windows NTFS DENY ACE".to_string()
            },
        })
    }

    #[cfg(test)]
    pub fn set_ntfs_deny_delete(
        &self,
        conn: &Connection,
        fs_guard: &FsPolicyGuard,
        policy_id: &str,
        enabled: bool,
    ) -> Result<NtfsAclStatus, CommandGuardError> {
        let (policy, _) = fs_guard.get_validated_policy_by_id(conn, policy_id)?;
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

        let sid = self.acl_runner.current_user_sid()?;
        let principal = format!("*{sid}");
        let args = if enabled {
            vec![
                policy.root_path.clone(),
                "/deny".to_string(),
                format!("{principal}:(OI)(CI)(DE,DC)"),
            ]
        } else {
            vec![policy.root_path.clone(), "/remove:d".to_string(), principal]
        };

        self.acl_runner.run_icacls(&args)?;

        let action = if enabled {
            "fs.acl.deny_delete_enable"
        } else {
            "fs.acl.deny_delete_disable"
        };
        db::record_audit_log(
            conn,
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
                "Removed Windows NTFS DENY ACE".to_string()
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

    struct MockAclRunner {
        windows: bool,
        calls: Arc<Mutex<Vec<Vec<String>>>>,
    }

    impl AclCommandRunner for MockAclRunner {
        fn is_windows(&self) -> bool {
            self.windows
        }

        fn current_user_sid(&self) -> Result<String, CommandGuardError> {
            Ok("S-1-5-21-1000-2000-3000-1001".to_string())
        }

        fn run_icacls(&self, args: &[String]) -> Result<String, CommandGuardError> {
            self.calls.lock().unwrap().push(args.to_vec());
            Ok("C:\\Work NT AUTHORITY\\USER:(OI)(CI)(DENY)(DE,DC)".to_string())
        }
    }

    struct TestEnv {
        base: PathBuf,
        conn: Connection,
        fs_guard: FsPolicyGuard,
        scrubber: SecretScrubber,
        guard: CommandGuard,
        acl_calls: Arc<Mutex<Vec<Vec<String>>>>,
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
            let acl_calls = Arc::new(Mutex::new(Vec::new()));
            let guard = CommandGuard::with_acl_runner(Box::new(MockAclRunner {
                windows: true,
                calls: Arc::clone(&acl_calls),
            }));
            Self {
                base,
                conn,
                fs_guard,
                scrubber,
                guard,
                acl_calls,
            }
        }
    }

    impl Drop for TestEnv {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    #[test]
    fn classifies_powershell_and_bash_ast_risk_levels_including_obfuscation_and_subshells() {
        let mut env = TestEnv::new("ast");
        let rw_dir = env.base.join("rw_workspace");
        let ro_dir = env.base.join("ro_docs");
        fs::create_dir_all(&rw_dir).unwrap();
        fs::create_dir_all(&ro_dir).unwrap();

        env.fs_guard
            .upsert_policy(
                &mut env.conn,
                &rw_dir.display().to_string(),
                "rw_no_delete",
                true,
                None,
            )
            .unwrap();
        env.fs_guard
            .upsert_policy(
                &mut env.conn,
                &ro_dir.display().to_string(),
                "ro",
                true,
                None,
            )
            .unwrap();

        let rw_str = rw_dir.display().to_string();
        let ro_str = ro_dir.display().to_string();

        // Read-only commands allowed in RO and RW-NoDelete
        let read_eval = env
            .guard
            .evaluate_command(
                &env.conn,
                &env.fs_guard,
                &env.scrubber,
                "powershell",
                "Get-ChildItem | Select-Object Name",
                Some(&ro_str),
            )
            .unwrap();
        assert_eq!(read_eval.risk_level, "read");
        assert_eq!(read_eval.decision, "allow");

        // Write command blocked in RO
        let ro_write = env
            .guard
            .evaluate_command(
                &env.conn,
                &env.fs_guard,
                &env.scrubber,
                "powershell",
                "New-Item -ItemType File test.txt",
                Some(&ro_str),
            )
            .unwrap();
        assert_eq!(ro_write.risk_level, "write");
        assert_eq!(ro_write.decision, "block");

        // Destructive commands (plain, obfuscated with backticks, call operator, subshell, git clean -fd, .NET, nested cmd/bash)
        // MUST ALL be blocked under RW-NoDelete!
        for (dialect, cmd) in [
            ("powershell", "Remove-Item -Recurse -Force notes.md"),
            ("powershell", "Re`move-I`tem notes.md"),
            ("powershell", "& 'Remove-Item' notes.md"),
            (
                "powershell",
                "Microsoft.PowerShell.Management\\Remove-Item notes.md",
            ),
            ("powershell", "Clear-Content notes.md"),
            ("powershell", "[System.IO.File]::Delete('notes.md')"),
            ("powershell", "Format-Volume -DriveLetter D"),
            ("powershell", "git clean -fd"),
            ("powershell", "powershell -EncodedCommand ZABlAGwA"),
            ("powershell", "cmd /c del /f /q notes.md"),
            ("bash", "echo $(rm -rf notes.md)"),
            ("bash", "\\rm notes.md"),
            ("bash", "find . -name '*.tmp' -delete"),
            ("bash", ": > notes.md"),
            ("bash", "python3 -c \"import os; os.remove('notes.md')\""),
        ] {
            let eval = env
                .guard
                .evaluate_command(
                    &env.conn,
                    &env.fs_guard,
                    &env.scrubber,
                    dialect,
                    cmd,
                    Some(&rw_str),
                )
                .unwrap();
            assert_eq!(
                eval.risk_level, "destructive",
                "expected destructive for [{dialect}] `{cmd}`, got {:?}",
                eval
            );
            assert_eq!(
                eval.decision, "block",
                "expected block under RW-NoDelete for [{dialect}] `{cmd}`, got {:?}",
                eval
            );
        }

        // Cross-directory bypass: running from an unrelated dir targeting an RW-NoDelete file MUST STILL BE BLOCKED!
        let cross_dir = env
            .guard
            .evaluate_command(
                &env.conn,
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
    }

    #[test]
    fn queues_high_risk_commands_for_hitl_approval_scrubs_secrets_and_audits_decisions() {
        let mut env = TestEnv::new("hitl");
        let full_dir = env.base.join("sandbox_full");
        fs::create_dir_all(&full_dir).unwrap();
        env.fs_guard
            .upsert_policy(
                &mut env.conn,
                &full_dir.display().to_string(),
                "full",
                true,
                None,
            )
            .unwrap();

        // Network command with an accidentally leaked API key -> queued for HITL with secret scrubbed!
        let sub = env
            .guard
            .submit_command(
                &mut env.conn,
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
            .list_hitl_approvals(&env.conn, Some("pending"), 20)
            .unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, req.id);

        // Approve the request
        let approved = env
            .guard
            .decide_hitl_approval(&mut env.conn, &req.id, true, Some("Verified endpoint"))
            .unwrap();
        assert_eq!(approved.status, "approved");
        assert_eq!(approved.decision_note.as_deref(), Some("Verified endpoint"));
        assert!(approved.decided_at.is_some());

        // Replaying a decision on an already-decided request MUST fail
        assert!(matches!(
            env.guard
                .decide_hitl_approval(&mut env.conn, &req.id, false, None),
            Err(CommandGuardError::AlreadyDecided(_))
        ));

        // Verify both queued and approve events were recorded in immutable SQLite audit_logs
        let logs = db::list_audit_logs(&env.conn, 20).unwrap();
        assert!(logs.iter().any(|l| l.action == "command.hitl_queued"));
        assert!(logs.iter().any(|l| l.action == "command.hitl_approve"));
        assert!(logs.iter().all(|l| !l
            .target
            .as_deref()
            .unwrap_or("")
            .contains("sk-proj-1234567890")));
    }

    #[test]
    fn enforces_optional_windows_ntfs_acl_deny_delete_on_protected_folders() {
        let mut env = TestEnv::new("ntfs_acl");
        let rw_dir = env.base.join("protected_rw");
        let full_dir = env.base.join("unrestricted_full");
        fs::create_dir_all(&rw_dir).unwrap();
        fs::create_dir_all(&full_dir).unwrap();

        let rw_policy = env
            .fs_guard
            .upsert_policy(
                &mut env.conn,
                &rw_dir.display().to_string(),
                "rw_no_delete",
                true,
                None,
            )
            .unwrap();
        let full_policy = env
            .fs_guard
            .upsert_policy(
                &mut env.conn,
                &full_dir.display().to_string(),
                "full",
                true,
                None,
            )
            .unwrap();

        // Reject enabling DENY Delete on a Full-access folder
        assert!(matches!(
            env.guard
                .set_ntfs_deny_delete(&env.conn, &env.fs_guard, &full_policy.id, true),
            Err(CommandGuardError::InvalidInput(_))
        ));

        // Enable DENY Delete on RW-NoDelete folder -> invokes icacls /deny *SID:(OI)(CI)(DE,DC)
        let enabled = env
            .guard
            .set_ntfs_deny_delete(&env.conn, &env.fs_guard, &rw_policy.id, true)
            .unwrap();
        assert!(enabled.supported);
        assert!(enabled.deny_delete_active);

        // Disable DENY Delete -> invokes icacls /remove:d *SID
        let disabled = env
            .guard
            .set_ntfs_deny_delete(&env.conn, &env.fs_guard, &rw_policy.id, false)
            .unwrap();
        assert!(!disabled.deny_delete_active);

        let calls = env.acl_calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0][1], "/deny");
        assert!(calls[0][2].ends_with(":(OI)(CI)(DE,DC)"));
        assert_eq!(calls[1][1], "/remove:d");

        let logs = db::list_audit_logs(&env.conn, 20).unwrap();
        assert!(logs.iter().any(|l| l.action == "fs.acl.deny_delete_enable"));
        assert!(logs
            .iter()
            .any(|l| l.action == "fs.acl.deny_delete_disable"));
    }
}
