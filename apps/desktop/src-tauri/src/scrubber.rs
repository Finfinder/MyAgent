use aho_corasick::{AhoCorasick, AhoCorasickBuilder, MatchKind};
use base64::Engine;
use regex::Regex;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, OnceLock, RwLock};
use zeroize::Zeroizing;

use crate::db;
use crate::vault::{CredentialVault, VaultError};

const ALLOWED_SCRUB_CHANNELS: &[&str] = &[
    "terminal_stream",
    "browser_output",
    "http_response",
    "tool_result",
    "llm_prompt",
    "log_output",
];

const MIN_RAW_VAULT_SECRET_LEN: usize = 4;
const MIN_ENCODED_VAULT_SECRET_LEN: usize = 6;
const DEFAULT_STREAM_HOLDBACK_BYTES: usize = 256;
const PEM_END_TAIL_BYTES: usize = 128;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScrubResult {
    pub scrubbed_text: String,
    pub redaction_count: usize,
    pub matched_categories: Vec<String>,
    pub matched_vault_handles: Vec<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultHandleRef {
    pub raw: String,
    pub id: String,
    pub field: Option<String>,
}

struct VaultMatcher {
    automaton: AhoCorasick,
    pattern_handles: Vec<String>,
    max_pattern_len: usize,
}

struct PatternRules {
    pem_private_key: Regex,
    pem_private_key_begin: Regex,
    pem_private_key_end: Regex,
    pem_private_key_unterminated: Regex,
    url_credentials: Regex,
    auth_header: Regex,
    anthropic_key: Regex,
    openai_key: Regex,
    github_token: Regex,
    aws_access_key: Regex,
    google_api_key: Regex,
    huggingface_token: Regex,
    slack_token: Regex,
    jwt_token: Regex,
    generic_secret_kv: Regex,
    vault_handle: Regex,
    safe_placeholder_full: Regex,
}

fn pattern_rules() -> &'static PatternRules {
    static RULES: OnceLock<PatternRules> = OnceLock::new();
    RULES.get_or_init(|| PatternRules {
        pem_private_key: Regex::new(
            r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z0-9 ]*PRIVATE KEY-----",
        )
        .expect("valid pem regex"),
        pem_private_key_begin: Regex::new(r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----")
            .expect("valid pem begin regex"),
        pem_private_key_end: Regex::new(r"-----END [A-Z0-9 ]*PRIVATE KEY-----")
            .expect("valid pem end regex"),
        pem_private_key_unterminated: Regex::new(r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*$")
            .expect("valid pem unterminated regex"),
        url_credentials: Regex::new(
            r"(?i)\b(https?|wss?|ftp|imaps?|smtps?)://([^/\s:@]+):([^/\s@]+)@",
        )
        .expect("valid url credentials regex"),
        auth_header: Regex::new(
            r#"(?i)(authorization["']?\s*[:=]\s*["']?(?:bearer|basic|token)\s+)([^\s\x22';,\r\n]+)"#,
        )
        .expect("valid auth header regex"),
        anthropic_key: Regex::new(r"\bsk-ant-[A-Za-z0-9_-]{20,}\b")
            .expect("valid anthropic regex"),
        openai_key: Regex::new(r"\bsk-(?:proj-|svcacct-|live-)?[A-Za-z0-9_-]{20,}\b")
            .expect("valid openai regex"),
        github_token: Regex::new(
            r"\b(?:(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,})\b",
        )
        .expect("valid github regex"),
        aws_access_key: Regex::new(r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b").expect("valid aws regex"),
        google_api_key: Regex::new(r"\bAIza[0-9A-Za-z_-]{35}\b").expect("valid google regex"),
        huggingface_token: Regex::new(r"\bhf_[A-Za-z0-9]{20,}\b").expect("valid hf regex"),
        slack_token: Regex::new(r"\bxox[baprs]-[A-Za-z0-9-]{10,}\b").expect("valid slack regex"),
        jwt_token: Regex::new(
            r"\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b",
        )
        .expect("valid jwt regex"),
        // Matches both unquoted (`password=secret`) and JSON/quoted (`"password": "secret"`) keys.
        // Bare values consume balanced `[...]` segments (e.g. `[REDACTED]trailingSecret`) without
        // swallowing an unmatched closing `]` from surrounding delimiters like `[password=secret]`.
        generic_secret_kv: Regex::new(
            r#"(?i)\b(api[_-]?key|access[_-]?token|refresh[_-]?token|client[_-]?secret|password|passwd|secret[_-]?key|private[_-]?key|totp[_-]?seed)(["']?\s*[:=]\s*)("([^"\r\n]{4,})"|'([^'\r\n]{4,})'|((?:[^\s,;'"\}\[\]]|\[[^\s,;'"\}\[\]]*\])+(?:\[[^\s,;'"\}\[\]]*)?|\[[^\s,;'"\}\[\]]+))"#,
        )
        .expect("valid kv regex"),
        vault_handle: Regex::new(r"vault://([A-Za-z0-9_-]+)(?:#([A-Za-z0-9_.-]+))?")
            .expect("valid vault handle regex"),
        safe_placeholder_full: Regex::new(
            r"^(?:vault://[A-Za-z0-9_-]+(?:#[A-Za-z0-9_.-]+)?|\[REDACTED:(?:vault://[A-Za-z0-9_-]+(?:#[A-Za-z0-9_.-]+)?|[a-z0-9_]+)\])$",
        )
        .expect("valid safe placeholder regex"),
    })
}

/// Exempts ONLY complete valid opaque `vault://<id>` handles or generated `[REDACTED:...]`
/// markers — never values that merely start with a safe-looking prefix followed by plaintext.
fn is_safe_placeholder(value: &str) -> bool {
    pattern_rules().safe_placeholder_full.is_match(value)
}

fn find_handle_spans(text: &str) -> Vec<(usize, usize)> {
    pattern_rules()
        .vault_handle
        .find_iter(text)
        .map(|m| (m.start(), m.end()))
        .collect()
}

fn merge_spans(mut spans: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    if spans.len() <= 1 {
        return spans;
    }
    spans.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(spans.len());
    for (start, end) in spans {
        if let Some(last) = merged.last_mut() {
            if start <= last.1 {
                last.1 = last.1.max(end);
                continue;
            }
        }
        merged.push((start, end));
    }
    merged
}

/// Spans protected from exact-secret Aho-Corasick rewriting in Pass 1:
/// 1. Complete opaque `vault://<id>` / `vault://<id>#<field>` handles (so short secrets like
///    `"pass"` never corrupt `#password`).
/// 2. Key-label prefixes of `generic_secret_kv` and `auth_header` (e.g. `password":`, `Authorization: Bearer `)
///    so short vault secrets never corrupt key names and disable Pass 2 redaction of the value.
fn find_pass1_protected_spans(text: &str) -> Vec<(usize, usize)> {
    let rules = pattern_rules();
    let mut spans = find_handle_spans(text);
    for caps in rules.generic_secret_kv.captures_iter(text) {
        if let (Some(k), Some(sep)) = (caps.get(1), caps.get(2)) {
            spans.push((k.start(), sep.end()));
        }
    }
    for caps in rules.auth_header.captures_iter(text) {
        if let Some(prefix) = caps.get(1) {
            spans.push((prefix.start(), prefix.end()));
        }
    }
    merge_spans(spans)
}

fn overlaps_any_span(start: usize, end: usize, spans: &[(usize, usize)]) -> bool {
    spans
        .iter()
        .any(|&(s_start, s_end)| start < s_end && end > s_start)
}

fn percent_encode_secret(input: &str) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(input.len() * 3));
    for byte in input.as_bytes() {
        let is_unreserved =
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if is_unreserved {
            out.push(*byte as char);
        } else {
            out.push('%');
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out
}

/// Extracts all opaque `vault://<id>` and `vault://<id>#<field>` handles referenced in text.
#[allow(dead_code)]
pub fn extract_vault_handles(text: &str) -> Vec<VaultHandleRef> {
    let rules = pattern_rules();
    rules
        .vault_handle
        .captures_iter(text)
        .map(|caps| VaultHandleRef {
            raw: caps[0].to_string(),
            id: caps[1].to_string(),
            field: caps.get(2).map(|m| m.as_str().to_string()),
        })
        .collect()
}

/// High-speed Secret Scrubber combining a live Aho-Corasick automaton (populated from the
/// unlocked Credential Vault) with compiled regex detectors for leaked credential formats.
///
/// Enforces the Zero-Secret-in-Prompt policy across terminal streams, browser outputs,
/// HTTP responses, tool results, logs, and LLM prompts.
pub struct SecretScrubber {
    vault_matcher: RwLock<Option<VaultMatcher>>,
}

impl Default for SecretScrubber {
    fn default() -> Self {
        Self::new()
    }
}

impl SecretScrubber {
    pub fn new() -> Self {
        Self {
            vault_matcher: RwLock::new(None),
        }
    }

    /// Rebuilds the in-memory Aho-Corasick matcher from the currently unlocked vault entries.
    /// When the vault is locked, clears all vault secret patterns from RAM.
    pub fn refresh_from_vault(
        &self,
        vault: &CredentialVault,
        conn: &Connection,
    ) -> Result<usize, VaultError> {
        let entries = vault.export_scrubber_entries(conn)?;
        let count = entries.len();
        self.set_vault_secrets(entries);
        Ok(count)
    }

    /// Drops all vault secret patterns from memory (invoked when the vault is locked).
    pub fn clear_vault_secrets(&self) {
        if let Ok(mut guard) = self.vault_matcher.write() {
            *guard = None;
        }
    }

    /// Compiles a fresh `LeftmostLongest` Aho-Corasick matcher from `(vault://<id>, secret)` pairs,
    /// also indexing Base64 and URL-encoded variants so encoded leaks are caught.
    pub fn set_vault_secrets(&self, entries: Vec<(String, Zeroizing<String>)>) {
        let mut patterns: Vec<Zeroizing<String>> = Vec::new();
        let mut pattern_handles: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut max_pattern_len = 0usize;

        for (handle, secret) in entries {
            if secret.len() < MIN_RAW_VAULT_SECRET_LEN {
                continue;
            }

            let mut candidates: Vec<Zeroizing<String>> = Vec::with_capacity(4);
            candidates.push(secret);

            if candidates[0].len() >= MIN_ENCODED_VAULT_SECRET_LEN {
                let raw_bytes = candidates[0].as_bytes();
                let b64_std =
                    Zeroizing::new(base64::engine::general_purpose::STANDARD.encode(raw_bytes));
                let b64_url = Zeroizing::new(
                    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw_bytes),
                );
                let pct = percent_encode_secret(&candidates[0]);
                candidates.push(b64_std);
                candidates.push(b64_url);
                if *pct != *candidates[0] {
                    candidates.push(pct);
                }
            }

            for candidate in candidates {
                if candidate.len() >= MIN_RAW_VAULT_SECRET_LEN && seen.insert((*candidate).clone())
                {
                    max_pattern_len = max_pattern_len.max(candidate.len());
                    patterns.push(candidate);
                    pattern_handles.push(handle.clone());
                }
            }
        }

        // Wipe the dedup hash set's keys on exit.
        for key in seen {
            drop(Zeroizing::new(key));
        }

        let matcher = if patterns.is_empty() {
            None
        } else {
            let pattern_slices: Vec<&str> = patterns.iter().map(|s| s.as_str()).collect();
            AhoCorasickBuilder::new()
                .match_kind(MatchKind::LeftmostLongest)
                .build(&pattern_slices)
                .ok()
                .map(|automaton| VaultMatcher {
                    automaton,
                    pattern_handles,
                    max_pattern_len,
                })
        };

        if let Ok(mut guard) = self.vault_matcher.write() {
            *guard = matcher;
        }
    }

    fn max_vault_pattern_len(&self) -> usize {
        self.vault_matcher
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(|m| m.max_pattern_len))
            .unwrap_or(0)
    }

    /// Collects all sensitive match spans and opaque `vault://` handle spans across `input`
    /// so `StreamScrubber` never splits a secret or handle across a flush boundary.
    fn find_boundary_spans(&self, input: &str) -> Vec<(usize, usize)> {
        let rules = pattern_rules();
        let mut spans = find_handle_spans(input);

        if let Ok(guard) = self.vault_matcher.read() {
            if let Some(matcher) = guard.as_ref() {
                for m in matcher.automaton.find_iter(input) {
                    spans.push((m.start(), m.end()));
                }
            }
        }

        for regex in [
            &rules.pem_private_key,
            &rules.pem_private_key_begin,
            &rules.url_credentials,
            &rules.auth_header,
            &rules.anthropic_key,
            &rules.openai_key,
            &rules.github_token,
            &rules.aws_access_key,
            &rules.google_api_key,
            &rules.huggingface_token,
            &rules.slack_token,
            &rules.jwt_token,
            &rules.generic_secret_kv,
        ] {
            for m in regex.find_iter(input) {
                spans.push((m.start(), m.end()));
            }
        }

        spans
    }

    /// Scrubs all known vault secrets (exact, Base64, URL-encoded) and regex credential patterns
    /// while preserving complete opaque `vault://<id>` / `vault://<id>#<field>` handles untouched.
    pub fn scrub(&self, input: &str) -> ScrubResult {
        let mut redaction_count = 0usize;
        let mut categories: BTreeSet<String> = BTreeSet::new();
        let mut vault_handles: BTreeSet<String> = BTreeSet::new();

        // Pass 1: O(n) Aho-Corasick scan over unprotected segments, preserving complete vault:// handles
        // and credential key-label prefixes so Pass 2 still recognizes secret values.
        let mut current = String::with_capacity(input.len());
        if let Ok(guard) = self.vault_matcher.read() {
            if let Some(matcher) = guard.as_ref() {
                let protected_spans = find_pass1_protected_spans(input);
                let mut cursor = 0usize;
                for (p_start, p_end) in protected_spans {
                    if p_start > cursor {
                        scrub_segment_with_matcher(
                            &input[cursor..p_start],
                            matcher,
                            &mut current,
                            &mut redaction_count,
                            &mut categories,
                            &mut vault_handles,
                        );
                    }
                    // Preserve the protected span intact.
                    current.push_str(&input[p_start..p_end]);
                    cursor = p_end;
                }
                if cursor < input.len() {
                    scrub_segment_with_matcher(
                        &input[cursor..],
                        matcher,
                        &mut current,
                        &mut redaction_count,
                        &mut categories,
                        &mut vault_handles,
                    );
                }
            } else {
                current.push_str(input);
            }
        } else {
            current.push_str(input);
        }

        // Pass 2: Compiled regex detectors for PEMs (complete & truncated), URLs, headers, provider keys, KV pairs
        let rules = pattern_rules();

        current = apply_simple_regex(
            &current,
            &rules.pem_private_key,
            "pem_private_key",
            "[REDACTED:pem_private_key]",
            &mut redaction_count,
            &mut categories,
        );
        current = apply_simple_regex(
            &current,
            &rules.pem_private_key_unterminated,
            "pem_private_key",
            "[REDACTED:pem_private_key]",
            &mut redaction_count,
            &mut categories,
        );

        current = apply_url_credentials_regex(
            &current,
            &rules.url_credentials,
            &mut redaction_count,
            &mut categories,
        );

        current = apply_auth_header_regex(
            &current,
            &rules.auth_header,
            &mut redaction_count,
            &mut categories,
        );

        for (regex, cat, replacement) in [
            (
                &rules.anthropic_key,
                "anthropic_key",
                "[REDACTED:anthropic_key]",
            ),
            (&rules.openai_key, "openai_key", "[REDACTED:openai_key]"),
            (
                &rules.github_token,
                "github_token",
                "[REDACTED:github_token]",
            ),
            (
                &rules.aws_access_key,
                "aws_access_key",
                "[REDACTED:aws_access_key]",
            ),
            (
                &rules.google_api_key,
                "google_api_key",
                "[REDACTED:google_api_key]",
            ),
            (
                &rules.huggingface_token,
                "huggingface_token",
                "[REDACTED:huggingface_token]",
            ),
            (&rules.slack_token, "slack_token", "[REDACTED:slack_token]"),
            (&rules.jwt_token, "jwt_token", "[REDACTED:jwt_token]"),
        ] {
            current = apply_simple_regex(
                &current,
                regex,
                cat,
                replacement,
                &mut redaction_count,
                &mut categories,
            );
        }

        current = apply_generic_kv_regex(
            &current,
            &rules.generic_secret_kv,
            &mut redaction_count,
            &mut categories,
        );

        ScrubResult {
            scrubbed_text: current,
            redaction_count,
            matched_categories: categories.into_iter().collect(),
            matched_vault_handles: vault_handles.into_iter().collect(),
        }
    }

    /// Scrubs text for a specific output/prompt channel and records any redactions
    /// (without secret values) in the immutable SQLite `audit_logs` table.
    pub fn sanitize_for_llm_context(
        &self,
        conn: &Connection,
        channel: &str,
        actor: &str,
        input: &str,
    ) -> Result<ScrubResult, VaultError> {
        if !ALLOWED_SCRUB_CHANNELS.contains(&channel) {
            return Err(VaultError::InvalidInput(format!(
                "unsupported scrub channel: {channel}"
            )));
        }
        let result = self.scrub(input);
        if result.redaction_count > 0 {
            let details = format!(
                "count={};categories={}",
                result.redaction_count,
                result.matched_categories.join(",")
            );
            db::record_audit_log(
                conn,
                actor,
                "scrubber.redact",
                Some(channel),
                "ok",
                Some(&details),
            )?;
        }
        Ok(result)
    }

    /// Trusted native-layer resolution of `vault://<id>` and `vault://<id>#<field>` handles
    /// inside an execution template (e.g. HTTP headers, SMTP auth, CLI env).
    /// Every resolution is recorded in SQLite `audit_logs`; returned buffer is `Zeroizing`
    /// and must NEVER be sent to an LLM prompt or frontend IPC.
    #[allow(dead_code)]
    pub fn resolve_handles_for_trusted_execution(
        vault: &CredentialVault,
        conn: &Connection,
        template: &str,
        actor: &str,
    ) -> Result<Zeroizing<String>, VaultError> {
        let rules = pattern_rules();
        let mut output = Zeroizing::new(String::with_capacity(template.len()));
        let mut last_end = 0usize;

        for caps in rules.vault_handle.captures_iter(template) {
            let full = caps.get(0).expect("group 0 always exists");
            output.push_str(&template[last_end..full.start()]);
            let id = &caps[1];
            let field = caps.get(2).map(|m| m.as_str());
            let secret = vault.resolve_secret_field(conn, id, field, actor)?;
            output.push_str(&secret);
            last_end = full.end();
        }
        output.push_str(&template[last_end..]);
        Ok(output)
    }
}

fn scrub_segment_with_matcher(
    segment: &str,
    matcher: &VaultMatcher,
    out: &mut String,
    redaction_count: &mut usize,
    categories: &mut BTreeSet<String>,
    vault_handles: &mut BTreeSet<String>,
) {
    let mut last_end = 0usize;
    for m in matcher.automaton.find_iter(segment) {
        out.push_str(&segment[last_end..m.start()]);
        let handle = &matcher.pattern_handles[m.pattern().as_usize()];
        out.push_str("[REDACTED:");
        out.push_str(handle);
        out.push(']');
        last_end = m.end();
        *redaction_count += 1;
        categories.insert("vault_secret".to_string());
        vault_handles.insert(handle.clone());
    }
    out.push_str(&segment[last_end..]);
}

/// Chunk-safe streaming scrubber for terminal `stdout`/`stderr` and HTTP/SSE streams.
///
/// - Tracks active PEM private-key blocks so huge or truncated keys never release plaintext.
/// - Scans with lookahead still attached and emits only through a boundary that does not
///   intersect any sensitive match or opaque `vault://` handle.
#[allow(dead_code)]
pub struct StreamScrubber {
    scrubber: Arc<SecretScrubber>,
    pending: Zeroizing<String>,
    in_pem_block: bool,
    pem_end_tail: Zeroizing<String>,
    total_redactions: usize,
    matched_categories: BTreeSet<String>,
    matched_vault_handles: BTreeSet<String>,
}

#[allow(dead_code)]
impl StreamScrubber {
    pub fn new(scrubber: Arc<SecretScrubber>) -> Self {
        Self {
            scrubber,
            pending: Zeroizing::new(String::new()),
            in_pem_block: false,
            pem_end_tail: Zeroizing::new(String::new()),
            total_redactions: 0,
            matched_categories: BTreeSet::new(),
            matched_vault_handles: BTreeSet::new(),
        }
    }

    /// Pushes a raw stream chunk and returns the scrubbed prefix guaranteed safe to emit.
    pub fn push_chunk(&mut self, chunk: &str) -> String {
        let rules = pattern_rules();
        let mut emitted = String::new();

        if self.in_pem_block {
            self.pem_end_tail.push_str(chunk);
            if let Some(end_m) = rules.pem_private_key_end.find(&self.pem_end_tail) {
                let after_end = self.pem_end_tail[end_m.end()..].to_string();
                self.pem_end_tail.clear();
                self.in_pem_block = false;
                self.pending.push_str(&after_end);
            } else {
                // Keep only a short zeroized tail to detect a split END footer; discard key body.
                if self.pem_end_tail.len() > PEM_END_TAIL_BYTES {
                    let keep_from = ceil_char_boundary(
                        &self.pem_end_tail,
                        self.pem_end_tail.len() - PEM_END_TAIL_BYTES,
                    );
                    let tail = self.pem_end_tail[keep_from..].to_string();
                    *self.pem_end_tail = tail;
                }
                return emitted;
            }
        } else {
            self.pending.push_str(chunk);
        }

        // Enter active PEM discard mode as soon as an unterminated PRIVATE KEY header appears.
        let unterminated_begin = rules
            .pem_private_key_begin
            .find_iter(&self.pending)
            .find(|begin_m| {
                rules
                    .pem_private_key_end
                    .find(&self.pending[begin_m.end()..])
                    .is_none()
            })
            .map(|m| (m.start(), m.end()));

        if let Some((begin_start, begin_end)) = unterminated_begin {
            // Unterminated PEM private-key block: scrub/emit everything before it, emit marker,
            // and discard the key body without ever releasing plaintext.
            if begin_start > 0 {
                emitted.push_str(&self.flush_exact_prefix(begin_start));
            }
            emitted.push_str("[REDACTED:pem_private_key]");
            self.total_redactions += 1;
            self.matched_categories
                .insert("pem_private_key".to_string());
            self.in_pem_block = true;

            let pem_body_start = begin_end - begin_start;
            let pem_body = &self.pending[pem_body_start..];
            let keep_from = if pem_body.len() > PEM_END_TAIL_BYTES {
                ceil_char_boundary(pem_body, pem_body.len() - PEM_END_TAIL_BYTES)
            } else {
                0
            };
            *self.pem_end_tail = pem_body[keep_from..].to_string();
            self.pending.clear();
            return emitted;
        }

        let holdback = self
            .scrubber
            .max_vault_pattern_len()
            .max(DEFAULT_STREAM_HOLDBACK_BYTES);

        if self.pending.len() <= holdback {
            return emitted;
        }

        let mut safe_cut = floor_char_boundary(&self.pending, self.pending.len() - holdback);
        let spans = self.scrubber.find_boundary_spans(&self.pending);

        // Shrink safe_cut to a fixed point so NO secret or opaque handle crosses the cut boundary.
        loop {
            let mut shrunk = false;
            for &(start, end) in &spans {
                if start < safe_cut && end > safe_cut {
                    safe_cut = start;
                    shrunk = true;
                }
            }
            if !shrunk {
                break;
            }
        }

        if safe_cut > 0 {
            emitted.push_str(&self.flush_exact_prefix(safe_cut));
        }

        emitted
    }

    /// Flushes any remaining buffered tail at end-of-stream and returns the cumulative summary.
    /// Any unfinished PEM private-key block is discarded without releasing plaintext.
    pub fn finish(mut self) -> ScrubResult {
        if self.in_pem_block {
            self.pem_end_tail.clear();
            self.pending.clear();
            return ScrubResult {
                scrubbed_text: String::new(),
                redaction_count: self.total_redactions,
                matched_categories: self.matched_categories.into_iter().collect(),
                matched_vault_handles: self.matched_vault_handles.into_iter().collect(),
            };
        }

        let res = self.scrubber.scrub(&self.pending);
        self.pending.clear();
        self.total_redactions += res.redaction_count;
        for cat in res.matched_categories {
            self.matched_categories.insert(cat);
        }
        for h in res.matched_vault_handles {
            self.matched_vault_handles.insert(h);
        }

        ScrubResult {
            scrubbed_text: res.scrubbed_text,
            redaction_count: self.total_redactions,
            matched_categories: self.matched_categories.into_iter().collect(),
            matched_vault_handles: self.matched_vault_handles.into_iter().collect(),
        }
    }

    fn flush_exact_prefix(&mut self, split_idx: usize) -> String {
        let prefix = Zeroizing::new(self.pending[..split_idx].to_string());
        let remainder = self.pending[split_idx..].to_string();
        *self.pending = remainder;

        let res = self.scrubber.scrub(&prefix);
        self.total_redactions += res.redaction_count;
        for cat in res.matched_categories {
            self.matched_categories.insert(cat);
        }
        for h in res.matched_vault_handles {
            self.matched_vault_handles.insert(h);
        }
        res.scrubbed_text
    }
}

fn floor_char_boundary(s: &str, mut index: usize) -> usize {
    if index >= s.len() {
        return s.len();
    }
    while index > 0 && !s.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn ceil_char_boundary(s: &str, mut index: usize) -> usize {
    if index >= s.len() {
        return s.len();
    }
    while index < s.len() && !s.is_char_boundary(index) {
        index += 1;
    }
    index
}

fn apply_simple_regex(
    input: &str,
    regex: &Regex,
    category: &str,
    replacement: &str,
    redaction_count: &mut usize,
    categories: &mut BTreeSet<String>,
) -> String {
    let handle_spans = find_handle_spans(input);
    let mut out = String::with_capacity(input.len());
    let mut last_end = 0usize;
    let mut matched = false;
    for m in regex.find_iter(input) {
        if overlaps_any_span(m.start(), m.end(), &handle_spans) {
            continue;
        }
        out.push_str(&input[last_end..m.start()]);
        out.push_str(replacement);
        last_end = m.end();
        *redaction_count += 1;
        matched = true;
    }
    if !matched {
        return input.to_string();
    }
    out.push_str(&input[last_end..]);
    categories.insert(category.to_string());
    out
}

fn apply_url_credentials_regex(
    input: &str,
    regex: &Regex,
    redaction_count: &mut usize,
    categories: &mut BTreeSet<String>,
) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last_end = 0usize;
    let mut matched = false;
    for caps in regex.captures_iter(input) {
        let full = caps.get(0).expect("group 0");
        let scheme = &caps[1];
        let user = &caps[2];
        let pass = &caps[3];
        if is_safe_placeholder(pass) {
            continue;
        }
        out.push_str(&input[last_end..full.start()]);
        out.push_str(scheme);
        out.push_str("://");
        out.push_str(user);
        out.push_str(":[REDACTED:url_password]@");
        last_end = full.end();
        *redaction_count += 1;
        matched = true;
    }
    if !matched {
        return input.to_string();
    }
    out.push_str(&input[last_end..]);
    categories.insert("url_password".to_string());
    out
}

fn apply_auth_header_regex(
    input: &str,
    regex: &Regex,
    redaction_count: &mut usize,
    categories: &mut BTreeSet<String>,
) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last_end = 0usize;
    let mut matched = false;
    for caps in regex.captures_iter(input) {
        let full = caps.get(0).expect("group 0");
        let prefix = &caps[1];
        let token = &caps[2];
        if is_safe_placeholder(token) {
            continue;
        }
        out.push_str(&input[last_end..full.start()]);
        out.push_str(prefix);
        out.push_str("[REDACTED:auth_token]");
        last_end = full.end();
        *redaction_count += 1;
        matched = true;
    }
    if !matched {
        return input.to_string();
    }
    out.push_str(&input[last_end..]);
    categories.insert("auth_token".to_string());
    out
}

fn apply_generic_kv_regex(
    input: &str,
    regex: &Regex,
    redaction_count: &mut usize,
    categories: &mut BTreeSet<String>,
) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last_end = 0usize;
    let mut matched = false;
    for caps in regex.captures_iter(input) {
        let full = caps.get(0).expect("group 0");
        let key = &caps[1];
        let sep = &caps[2];
        let (quote, inner_val) = if let Some(m) = caps.get(4) {
            ("\"", m.as_str())
        } else if let Some(m) = caps.get(5) {
            ("'", m.as_str())
        } else if let Some(m) = caps.get(6) {
            ("", m.as_str())
        } else {
            continue;
        };

        if inner_val.len() < 4 || is_safe_placeholder(inner_val) {
            continue;
        }

        out.push_str(&input[last_end..full.start()]);
        out.push_str(key);
        out.push_str(sep);
        out.push_str(quote);
        out.push_str("[REDACTED:secret_value]");
        out.push_str(quote);
        last_end = full.end();
        *redaction_count += 1;
        matched = true;
    }
    if !matched {
        return input.to_string();
    }
    out.push_str(&input[last_end..]);
    categories.insert("secret_value".to_string());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::{ConsentVerifier, KeyStore, VaultEntryInput};
    use std::collections::BTreeMap;
    use std::fs;
    use std::sync::Mutex;
    use uuid::Uuid;

    struct TestKeyStore {
        keys: Mutex<BTreeMap<String, Zeroizing<[u8; 32]>>>,
    }

    impl TestKeyStore {
        fn new() -> Self {
            Self {
                keys: Mutex::new(BTreeMap::new()),
            }
        }
    }

    impl KeyStore for TestKeyStore {
        fn load_mek(&self, vault_id: &str) -> Result<Option<Zeroizing<[u8; 32]>>, VaultError> {
            Ok(self.keys.lock().unwrap().get(vault_id).map(|k| {
                let mut copy = Zeroizing::new([0u8; 32]);
                copy.copy_from_slice(&**k);
                copy
            }))
        }

        fn save_mek(&self, vault_id: &str, mek: &[u8; 32]) -> Result<(), VaultError> {
            let mut copy = Zeroizing::new([0u8; 32]);
            copy.copy_from_slice(mek);
            self.keys.lock().unwrap().insert(vault_id.to_string(), copy);
            Ok(())
        }

        fn delete_mek(&self, vault_id: &str) -> Result<(), VaultError> {
            self.keys.lock().unwrap().remove(vault_id);
            Ok(())
        }
    }

    struct NoopConsent;
    impl ConsentVerifier for NoopConsent {
        fn is_available(&self) -> bool {
            false
        }
        fn verify(&self, _message: &str) -> Result<bool, VaultError> {
            Ok(false)
        }
    }

    fn temp_vault(name: &str) -> (std::path::PathBuf, Connection, CredentialVault) {
        let dir =
            std::env::temp_dir().join(format!("myagent_scrubber_test_{name}_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let conn = db::init_database(&dir.join("myagent.db")).unwrap();
        let vault = CredentialVault::initialize_with(
            &conn,
            Box::new(TestKeyStore::new()),
            Box::new(NoopConsent),
        )
        .unwrap();
        (dir, conn, vault)
    }

    #[test]
    fn scrubs_vault_secrets_raw_base64_and_urlencoded_while_preserving_handles() {
        let (dir, mut conn, vault) = temp_vault("vault_sync");
        let raw_secret = "MyUltraSecret!Pass+2026";
        let entry = vault
            .create_entry(
                &mut conn,
                &VaultEntryInput {
                    entry_type: "website_login".to_string(),
                    name: "Corp Portal".to_string(),
                    service_url: Some("https://portal.example.com".to_string()),
                    secrets: BTreeMap::from([
                        ("username".to_string(), "rafal".to_string()),
                        ("password".to_string(), raw_secret.to_string()),
                    ]),
                },
            )
            .unwrap();

        let scrubber = SecretScrubber::new();
        assert_eq!(scrubber.refresh_from_vault(&vault, &conn).unwrap(), 1);

        let b64 = base64::engine::general_purpose::STANDARD.encode(raw_secret.as_bytes());
        let pct = percent_encode_secret(raw_secret);
        let sample = format!(
            "user=rafal handle={} raw={raw_secret} b64={b64} url={} api_key={}",
            entry.handle, *pct, entry.handle
        );

        let result = scrubber
            .sanitize_for_llm_context(&conn, "terminal_stream", "agent", &sample)
            .unwrap();

        assert!(!result.scrubbed_text.contains(raw_secret));
        assert!(!result.scrubbed_text.contains(&b64));
        assert!(!result.scrubbed_text.contains(&*pct));
        // Non-sensitive username and opaque vault:// handles remain intact
        assert!(result.scrubbed_text.contains("user=rafal"));
        assert!(result
            .scrubbed_text
            .contains(&format!("handle={}", entry.handle)));
        assert!(result
            .scrubbed_text
            .contains(&format!("api_key={}", entry.handle)));
        assert!(result.redaction_count >= 3);
        assert!(result.matched_vault_handles.contains(&entry.handle));

        // Verify redaction audit event was logged without leaking plaintext
        let logs = db::list_audit_logs(&conn, 10).unwrap();
        let redact_log = logs.iter().find(|l| l.action == "scrubber.redact").unwrap();
        assert_eq!(redact_log.target.as_deref(), Some("terminal_stream"));
        assert!(!redact_log
            .details
            .as_deref()
            .unwrap_or("")
            .contains(raw_secret));

        // Locking vault clears live vault secrets from scrubber memory
        vault.lock(&conn).unwrap();
        scrubber.clear_vault_secrets();
        assert_eq!(scrubber.refresh_from_vault(&vault, &conn).unwrap(), 0);

        drop(conn);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn scrubs_json_keys_prefix_bypass_attempts_and_protects_handles_from_short_secrets() {
        let scrubber = SecretScrubber::new();
        // Stored password "pass" is a prefix of "#password" in vault://<id>#password!
        scrubber.set_vault_secrets(vec![(
            "vault://entry-short".to_string(),
            Zeroizing::new("pass".to_string()),
        )]);

        let sample = concat!(
            r#"{"password":"PlaintextPassword!","api_key":"vault://entry-short#password"}"#,
            "\n",
            r#"bypass1 password="vault://entry actualPlaintextPassword!""#,
            "\n",
            r#"bypass2 password="[REDACTED]actualPlaintextPassword!""#,
            "\n",
            "bypass3 password=[REDACTED]actualPlaintextPassword!\n",
            "bypass4 Authorization: Bearer vault://entry:leakedToken\n",
            "raw_leak=pass handle=vault://entry-short#password\n",
        );

        let result = scrubber.scrub(sample);

        // JSON secret masked without breaking JSON syntax; valid JSON handle preserved
        assert!(result.scrubbed_text.contains(
            r#"{"password":"[REDACTED:secret_value]","api_key":"vault://entry-short#password"}"#
        ));
        assert!(!result.scrubbed_text.contains("PlaintextPassword!"));

        // Prefix-bypass attempts must all be redacted
        assert!(!result.scrubbed_text.contains("actualPlaintextPassword!"));
        assert!(!result.scrubbed_text.contains("leakedToken"));

        // Exact-secret scan must redact raw "pass" while leaving vault://entry-short#password intact
        assert!(result
            .scrubbed_text
            .contains("raw_leak=[REDACTED:vault://entry-short]"));
        assert!(result
            .scrubbed_text
            .contains("handle=vault://entry-short#password"));
    }

    #[test]
    fn scrubs_provider_keys_headers_urls_pems_jwts_and_preserves_vault_handles() {
        let scrubber = SecretScrubber::new();
        let leaked = concat!(
            "OPENAI=sk-proj-1234567890ABCDEFGHIJKLMN\n",
            "ANTHROPIC=sk-ant-api03-1234567890ABCDEFGHIJKLMN\n",
            "GH=ghp_1234567890abcdefghij1234567890\n",
            "AWS=AKIAIOSFODNN7EXAMPLE\n",
            "Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.abcDEF1234567890\n",
            "DB=https://admin:SuperSecretDbPass@db.internal:5432/prod\n",
            "-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEAtestkeydata\n-----END RSA PRIVATE KEY-----\n",
            "SAFE_HEADER=Authorization: Bearer vault://entry-safe-1\n",
            "SAFE_KV=api_key=vault://entry-safe-1#apiKey\n",
        );

        let result = scrubber.scrub(leaked);
        assert!(!result.scrubbed_text.contains("sk-proj-1234567890"));
        assert!(!result.scrubbed_text.contains("sk-ant-api03-"));
        assert!(!result.scrubbed_text.contains("ghp_1234567890"));
        assert!(!result.scrubbed_text.contains("AKIAIOSFODNN7EXAMPLE"));
        assert!(!result.scrubbed_text.contains("SuperSecretDbPass"));
        assert!(!result.scrubbed_text.contains("MIIEowIBAAKCAQEAtestkeydata"));
        assert!(!result.scrubbed_text.contains("eyJhbGciOiJIUzI1NiJ9"));

        // Safe opaque handles MUST survive untouched for LLM orchestration
        assert!(result
            .scrubbed_text
            .contains("Authorization: Bearer vault://entry-safe-1"));
        assert!(result
            .scrubbed_text
            .contains("api_key=vault://entry-safe-1#apiKey"));
        assert!(result.redaction_count >= 7);
    }

    #[test]
    fn stream_scrubber_catches_secrets_crossing_flush_boundary_and_unfinished_pems() {
        let scrubber = Arc::new(SecretScrubber::new());
        scrubber.set_vault_secrets(vec![(
            "vault://split-1".to_string(),
            Zeroizing::new("SUPER_BOUNDARY_TOKEN_998877".to_string()),
        )]);

        // Regression case: secret lands directly across the holdback flush boundary (300 + 27 + 244 = 571, cut ~ 315)
        let mut stream = StreamScrubber::new(Arc::clone(&scrubber));
        let crossing_chunk = format!(
            "{}SUPER_BOUNDARY_TOKEN_998877{}",
            " ".repeat(300),
            " ".repeat(244)
        );
        let emitted = stream.push_chunk(&crossing_chunk);
        let final_res = stream.finish();
        let combined = format!("{emitted}{}", final_res.scrubbed_text);
        assert!(!combined.contains("SUPER_BOUNDARY_TOKEN_998877"));
        assert!(combined.contains("[REDACTED:vault://split-1]"));
        assert_eq!(final_res.redaction_count, 1);

        // Regression case: huge (>16 KiB) AND truncated PEM private key must never leak any plaintext
        let mut pem_stream = StreamScrubber::new(Arc::clone(&scrubber));
        let mut pem_out = String::new();
        pem_out
            .push_str(&pem_stream.push_chunk("prefix before key\n-----BEGIN PRIVATE KEY-----\n"));
        let key_line = "MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQCsecretKeyMaterial\n";
        for _ in 0..300 {
            // > 20 KiB of key body without END marker
            pem_out.push_str(&pem_stream.push_chunk(key_line));
        }
        let pem_final = pem_stream.finish();
        pem_out.push_str(&pem_final.scrubbed_text);
        assert!(pem_out.contains("prefix before key\n[REDACTED:pem_private_key]"));
        assert!(!pem_out.contains("secretKeyMaterial"));
        assert!(!pem_out.contains("MIIEvQIBADAN"));
        assert_eq!(pem_final.redaction_count, 1);

        // Regression case: huge PEM that DOES eventually terminate resumes normal scrubbing afterward
        let mut closed_pem_stream = StreamScrubber::new(Arc::clone(&scrubber));
        let mut closed_out = String::new();
        closed_out
            .push_str(&closed_pem_stream.push_chunk("start\n-----BEGIN RSA PRIVATE KEY-----\n"));
        for _ in 0..300 {
            closed_out.push_str(&closed_pem_stream.push_chunk(key_line));
        }
        closed_out.push_str(&closed_pem_stream.push_chunk("-----END RSA "));
        closed_out.push_str(
            &closed_pem_stream.push_chunk("PRIVATE KEY-----\nafter=SUPER_BOUNDARY_TOKEN_998877\n"),
        );
        let closed_final = closed_pem_stream.finish();
        closed_out.push_str(&closed_final.scrubbed_text);
        assert!(!closed_out.contains("secretKeyMaterial"));
        assert!(!closed_out.contains("SUPER_BOUNDARY_TOKEN_998877"));
        assert!(closed_out.contains("start\n[REDACTED:pem_private_key]"));
        assert!(closed_out.contains("after=[REDACTED:vault://split-1]"));
        assert_eq!(closed_final.redaction_count, 2);
    }

    #[test]
    fn resolves_vault_handles_in_trusted_layer_and_audits_access() {
        let (dir, mut conn, vault) = temp_vault("resolve_trusted");
        let entry = vault
            .create_entry(
                &mut conn,
                &VaultEntryInput {
                    entry_type: "api_key".to_string(),
                    name: "Anthropic".to_string(),
                    service_url: None,
                    secrets: BTreeMap::from([(
                        "apiKey".to_string(),
                        "sk-ant-trusted-real-secret-value".to_string(),
                    )]),
                },
            )
            .unwrap();

        let template = format!("Authorization: Bearer {}#apiKey", entry.handle);
        let handles = extract_vault_handles(&template);
        assert_eq!(handles.len(), 1);
        assert_eq!(handles[0].id, entry.id);
        assert_eq!(handles[0].field.as_deref(), Some("apiKey"));

        let resolved = SecretScrubber::resolve_handles_for_trusted_execution(
            &vault,
            &conn,
            &template,
            "http_connector",
        )
        .unwrap();
        assert_eq!(
            &*resolved,
            "Authorization: Bearer sk-ant-trusted-real-secret-value"
        );

        // Missing field must return InvalidInput cleanly (and zeroize decrypted map on drop)
        let missing = vault.resolve_secret_field(&conn, &entry.id, Some("nonexistent"), "tester");
        assert!(matches!(missing, Err(VaultError::InvalidInput(_))));

        let logs = db::list_audit_logs(&conn, 10).unwrap();
        let resolve_log = logs
            .iter()
            .find(|l| l.action == "vault.resolve" && l.actor == "http_connector")
            .unwrap();
        assert_eq!(resolve_log.target.as_deref(), Some(entry.handle.as_str()));
        assert_eq!(resolve_log.status, "ok");

        drop(conn);
        let _ = fs::remove_dir_all(&dir);
    }
}
