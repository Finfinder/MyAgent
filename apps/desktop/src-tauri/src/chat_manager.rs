use base64::Engine as _;
use flate2::read::ZlibDecoder;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use thiserror::Error;
use uuid::Uuid;

use crate::db;
use crate::llama_manager::LlamaManager;
use crate::scrubber::SecretScrubber;
use crate::telemetry::HardwareTelemetry;

const MAX_ATTACHMENT_BYTES: usize = 20 * 1024 * 1024; // 20 MiB per attachment
const MAX_EXTRACTED_TEXT_CHARS: usize = 64_000;

#[derive(Debug, Error)]
pub enum ChatError {
    #[error("Invalid chat input: {0}")]
    InvalidInput(String),
    #[error("Resource not found: {0}")]
    NotFound(String),
    #[error("Database error: {0}")]
    Database(String),
    #[error("I/O error: {0}")]
    Io(String),
    #[error("Streaming error: {0}")]
    Stream(String),
}

impl From<rusqlite::Error> for ChatError {
    fn from(value: rusqlite::Error) -> Self {
        Self::Database(value.to_string())
    }
}

impl From<db::DbError> for ChatError {
    fn from(value: db::DbError) -> Self {
        Self::Database(value.to_string())
    }
}

impl From<std::io::Error> for ChatError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value.to_string())
    }
}

// -----------------------------------------------------------------------------
// Public DTOs (camelCase matching packages/shared/src/contracts.ts)
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChatToolCall {
    pub id: String,
    pub name: String,
    pub arguments_json: String,
    pub result: Option<String>,
    pub status: String,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChatAttachment {
    pub id: String,
    pub name: String,
    pub mime_type: String,
    pub kind: String,
    pub size_bytes: u64,
    pub data_url: Option<String>,
    pub text_content: Option<String>,
    pub language: Option<String>,
    pub line_count: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChatFolder {
    pub id: String,
    pub name: String,
    pub color: String,
    pub sort_order: i32,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChatConversation {
    pub id: String,
    pub title: String,
    pub folder_id: Option<String>,
    pub is_pinned: bool,
    pub model_config_id: Option<String>,
    pub secondary_model_config_id: Option<String>,
    pub split_view_enabled: bool,
    pub execution_mode: String,
    pub system_prompt: Option<String>,
    pub active_leaf_message_id: Option<String>,
    pub message_count: u32,
    pub last_message_preview: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub id: String,
    pub conversation_id: String,
    pub parent_id: Option<String>,
    pub role: String,
    pub content: String,
    pub reasoning_content: Option<String>,
    pub tool_calls: Vec<ChatToolCall>,
    pub attachments: Vec<ChatAttachment>,
    pub model_name: Option<String>,
    pub arena_side: String,
    pub prompt_tokens: Option<u32>,
    pub completion_tokens: Option<u32>,
    pub tokens_per_sec: Option<f64>,
    pub status: String,
    pub error_message: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChatConversationDetail {
    pub conversation: ChatConversation,
    pub messages: Vec<ChatMessage>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChatSearchHit {
    pub conversation_id: String,
    pub conversation_title: String,
    pub message_id: String,
    pub role: String,
    pub snippet: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChatStreamStatus {
    pub stream_id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub arena_side: String,
    pub model_name: Option<String>,
    pub status: String,
    pub content: String,
    pub reasoning_content: Option<String>,
    pub tool_calls: Vec<ChatToolCall>,
    pub prompt_tokens: Option<u32>,
    pub completion_tokens: Option<u32>,
    pub tokens_per_sec: Option<f64>,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChatSendResult {
    pub user_message: ChatMessage,
    pub assistant_messages: Vec<ChatMessage>,
    pub stream_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChatExportPayload {
    pub filename: String,
    pub mime_type: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ChatConversationPatch {
    pub title: Option<String>,
    #[serde(default)]
    pub folder_id: Option<Option<String>>,
    pub is_pinned: Option<bool>,
    #[serde(default)]
    pub model_config_id: Option<Option<String>>,
    #[serde(default)]
    pub secondary_model_config_id: Option<Option<String>>,
    pub split_view_enabled: Option<bool>,
    pub execution_mode: Option<String>,
    #[serde(default)]
    pub system_prompt: Option<Option<String>>,
    #[serde(default)]
    pub active_leaf_message_id: Option<Option<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSendRequest {
    pub conversation_id: String,
    pub parent_id: Option<String>,
    pub content: String,
    #[serde(default)]
    pub attachments: Vec<ChatAttachment>,
    pub model_config_id: Option<String>,
    pub secondary_model_config_id: Option<String>,
    #[serde(default)]
    pub split_view_enabled: bool,
}

// -----------------------------------------------------------------------------
// Streaming <think> / <thought> Tag Parser (handles arbitrary token splits)
// -----------------------------------------------------------------------------

#[derive(Debug, Default)]
pub struct ThinkStreamParser {
    in_think: bool,
    pending: String,
    pub reasoning: String,
    pub content: String,
}

impl ThinkStreamParser {
    const OPEN_TAGS: &'static [&'static str] = &["<think>", "<thought>"];
    const CLOSE_TAGS: &'static [&'static str] = &["</think>", "</thought>"];

    pub fn push_reasoning(&mut self, delta: &str) {
        if !delta.is_empty() {
            self.reasoning.push_str(delta);
        }
    }

    pub fn push_content(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        self.pending.push_str(delta);
        self.drain(false);
    }

    pub fn finish(&mut self) {
        self.drain(true);
    }

    fn drain(&mut self, flush_all: bool) {
        loop {
            if self.in_think {
                if let Some((idx, tag_len)) = find_earliest_tag(&self.pending, Self::CLOSE_TAGS) {
                    self.reasoning.push_str(&self.pending[..idx]);
                    self.pending.drain(..idx + tag_len);
                    self.in_think = false;
                    continue;
                }
                if flush_all {
                    self.reasoning.push_str(&self.pending);
                    self.pending.clear();
                } else {
                    let keep = partial_tag_suffix_len(&self.pending, Self::CLOSE_TAGS);
                    let emit_len = self.pending.len().saturating_sub(keep);
                    if emit_len > 0 {
                        self.reasoning.push_str(&self.pending[..emit_len]);
                        self.pending.drain(..emit_len);
                    }
                }
                break;
            } else {
                if let Some((idx, tag_len)) = find_earliest_tag(&self.pending, Self::OPEN_TAGS) {
                    self.content.push_str(&self.pending[..idx]);
                    self.pending.drain(..idx + tag_len);
                    self.in_think = true;
                    continue;
                }
                if flush_all {
                    self.content.push_str(&self.pending);
                    self.pending.clear();
                } else {
                    let keep = partial_tag_suffix_len(&self.pending, Self::OPEN_TAGS);
                    let emit_len = self.pending.len().saturating_sub(keep);
                    if emit_len > 0 {
                        self.content.push_str(&self.pending[..emit_len]);
                        self.pending.drain(..emit_len);
                    }
                }
                break;
            }
        }
    }
}

fn find_earliest_tag(haystack: &str, tags: &[&str]) -> Option<(usize, usize)> {
    let lower = haystack.to_ascii_lowercase();
    let mut best: Option<(usize, usize)> = None;
    for tag in tags {
        if let Some(idx) = lower.find(tag) {
            if best.is_none_or(|(b_idx, _)| idx < b_idx) {
                best = Some((idx, tag.len()));
            }
        }
    }
    best
}

fn partial_tag_suffix_len(haystack: &str, tags: &[&str]) -> usize {
    let lower = haystack.to_ascii_lowercase();
    let mut max_keep = 0usize;
    for tag in tags {
        let max_check = tag.len().saturating_sub(1).min(lower.len());
        for len in (1..=max_check).rev() {
            if lower.ends_with(&tag[..len]) {
                max_keep = max_keep.max(len);
                break;
            }
        }
    }
    max_keep
}

// -----------------------------------------------------------------------------
// Attachment Handling (Images for VLM, Code/Text, Pure-Rust PDF Text Extraction)
// -----------------------------------------------------------------------------

pub fn detect_code_language(ext: &str) -> Option<&'static str> {
    match ext {
        "rs" => Some("rust"),
        "ts" | "mts" | "cts" => Some("typescript"),
        "tsx" => Some("tsx"),
        "js" | "mjs" | "cjs" => Some("javascript"),
        "jsx" => Some("jsx"),
        "py" => Some("python"),
        "go" => Some("go"),
        "java" => Some("java"),
        "kt" | "kts" => Some("kotlin"),
        "c" | "h" => Some("c"),
        "cpp" | "cc" | "cxx" | "hpp" => Some("cpp"),
        "cs" => Some("csharp"),
        "json" | "jsonl" => Some("json"),
        "toml" => Some("toml"),
        "yaml" | "yml" => Some("yaml"),
        "xml" | "svg" => Some("xml"),
        "html" | "htm" => Some("html"),
        "css" | "scss" => Some("css"),
        "sql" => Some("sql"),
        "sh" | "bash" | "zsh" => Some("bash"),
        "ps1" => Some("powershell"),
        "md" | "markdown" => Some("markdown"),
        "dockerfile" => Some("dockerfile"),
        _ => None,
    }
}

pub fn mime_from_extension(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "pdf" => "application/pdf",
        "json" => "application/json",
        "md" | "markdown" => "text/markdown",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "xml" => "application/xml",
        _ => "text/plain",
    }
}

/// Lightweight offline PDF text extractor supporting raw and FlateDecode streams.
pub fn extract_pdf_text_bytes(pdf_bytes: &[u8]) -> String {
    let mut collected = String::new();

    // 1. Scan raw content streams + FlateDecode compressed streams between `stream` and `endstream`
    let mut cursor = 0usize;
    while let Some(pos) = find_subslice(&pdf_bytes[cursor..], b"stream") {
        let stream_kw = cursor + pos;
        let mut data_start = stream_kw + 6;
        if data_start < pdf_bytes.len() && pdf_bytes[data_start] == b'\r' {
            data_start += 1;
        }
        if data_start < pdf_bytes.len() && pdf_bytes[data_start] == b'\n' {
            data_start += 1;
        }
        let Some(end_rel) = find_subslice(&pdf_bytes[data_start..], b"endstream") else {
            break;
        };
        let raw_slice = &pdf_bytes[data_start..data_start + end_rel];
        cursor = data_start + end_rel + 9;

        // Try zlib decompression first (standard PDF FlateDecode)
        let mut inflated = Vec::new();
        let text_source: &[u8] = if ZlibDecoder::new(raw_slice).read_to_end(&mut inflated).is_ok()
            && !inflated.is_empty()
        {
            &inflated
        } else {
            raw_slice
        };

        extract_pdf_text_operators(text_source, &mut collected);
        if collected.len() >= MAX_EXTRACTED_TEXT_CHARS {
            break;
        }
    }

    // 2. Fallback: scan top-level bytes directly if no stream markers were found
    if collected.trim().is_empty() {
        extract_pdf_text_operators(pdf_bytes, &mut collected);
    }

    let trimmed = collected.trim().to_string();
    if trimmed.chars().count() > MAX_EXTRACTED_TEXT_CHARS {
        trimmed.chars().take(MAX_EXTRACTED_TEXT_CHARS).collect()
    } else {
        trimmed
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn extract_pdf_text_operators(stream: &[u8], out: &mut String) {
    let mut i = 0usize;
    let len = stream.len();
    let mut inside_bt = false;

    while i < len {
        if i + 2 <= len && &stream[i..i + 2] == b"BT" {
            let prev_ws = i == 0 || stream[i - 1].is_ascii_whitespace();
            let next_ws = i + 2 == len || stream[i + 2].is_ascii_whitespace();
            if prev_ws && next_ws {
                inside_bt = true;
                i += 2;
                continue;
            }
        }
        if i + 2 <= len && &stream[i..i + 2] == b"ET" {
            let prev_ws = i == 0 || stream[i - 1].is_ascii_whitespace();
            let next_ws = i + 2 == len || stream[i + 2].is_ascii_whitespace();
            if prev_ws && next_ws {
                inside_bt = false;
                if !out.ends_with('\n') && !out.is_empty() {
                    out.push('\n');
                }
                i += 2;
                continue;
            }
        }

        if inside_bt && stream[i] == b'(' {
            i += 1;
            let mut depth = 1usize;
            let mut buf = Vec::new();
            while i < len && depth > 0 {
                let b = stream[i];
                if b == b'\\' && i + 1 < len {
                    i += 1;
                    let esc = stream[i];
                    match esc {
                        b'n' => buf.push(b'\n'),
                        b'r' => buf.push(b'\r'),
                        b't' => buf.push(b'\t'),
                        b'(' | b')' | b'\\' => buf.push(esc),
                        _ => buf.push(esc),
                    }
                    i += 1;
                    continue;
                }
                if b == b'(' {
                    depth += 1;
                    buf.push(b);
                } else if b == b')' {
                    depth -= 1;
                    if depth > 0 {
                        buf.push(b);
                    }
                } else {
                    buf.push(b);
                }
                i += 1;
            }
            let piece = String::from_utf8_lossy(&buf);
            if !piece.is_empty() {
                out.push_str(&piece);
                out.push(' ');
            }
            continue;
        }
        i += 1;
    }
}

pub fn prepare_attachment_from_bytes(
    name: &str,
    mime_hint: Option<&str>,
    bytes: &[u8],
) -> Result<ChatAttachment, ChatError> {
    if bytes.len() > MAX_ATTACHMENT_BYTES {
        return Err(ChatError::InvalidInput(format!(
            "attachment '{name}' exceeds maximum size of 20 MiB"
        )));
    }
    let clean_name = Path::new(name)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(name)
        .trim()
        .to_string();
    if clean_name.is_empty() {
        return Err(ChatError::InvalidInput("attachment name is empty".to_string()));
    }

    let ext = Path::new(&clean_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let mime = mime_hint
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| mime_from_extension(&ext))
        .to_string();

    let id = Uuid::new_v4().to_string();
    let size_bytes = bytes.len() as u64;

    if mime.starts_with("image/") || matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif")
    {
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        let img_mime = if mime.starts_with("image/") {
            mime
        } else {
            mime_from_extension(&ext).to_string()
        };
        return Ok(ChatAttachment {
            id,
            name: clean_name,
            mime_type: img_mime.clone(),
            kind: "image".to_string(),
            size_bytes,
            data_url: Some(format!("data:{img_mime};base64,{encoded}")),
            text_content: None,
            language: None,
            line_count: None,
        });
    }

    if ext == "pdf" || mime == "application/pdf" {
        let extracted = extract_pdf_text_bytes(bytes);
        let line_count = if extracted.is_empty() {
            0
        } else {
            extracted.lines().count() as u32
        };
        return Ok(ChatAttachment {
            id,
            name: clean_name,
            mime_type: "application/pdf".to_string(),
            kind: "pdf".to_string(),
            size_bytes,
            data_url: None,
            text_content: Some(extracted),
            language: None,
            line_count: Some(line_count),
        });
    }

    let text_raw = String::from_utf8_lossy(bytes).to_string();
    let text_content: String = if text_raw.chars().count() > MAX_EXTRACTED_TEXT_CHARS {
        text_raw.chars().take(MAX_EXTRACTED_TEXT_CHARS).collect()
    } else {
        text_raw
    };
    let line_count = text_content.lines().count() as u32;
    let language = detect_code_language(&ext).map(ToString::to_string);
    let kind = if language.is_some() { "code" } else { "text" };

    Ok(ChatAttachment {
        id,
        name: clean_name,
        mime_type: mime,
        kind: kind.to_string(),
        size_bytes,
        data_url: None,
        text_content: Some(text_content),
        language,
        line_count: Some(line_count),
    })
}

pub fn prepare_attachment_from_path(path: &Path) -> Result<ChatAttachment, ChatError> {
    let meta = fs::metadata(path)?;
    if meta.len() as usize > MAX_ATTACHMENT_BYTES {
        return Err(ChatError::InvalidInput(format!(
            "file '{}' exceeds maximum size of 20 MiB",
            path.display()
        )));
    }
    let bytes = fs::read(path)?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("attachment");
    prepare_attachment_from_bytes(name, None, &bytes)
}

// -----------------------------------------------------------------------------
// ChatManager — Stateful Service for SQLite Persistence, FTS5 & SSE Streaming
// -----------------------------------------------------------------------------

struct ActiveStreamEntry {
    status: ChatStreamStatus,
    cancel: Arc<AtomicBool>,
}

pub struct ChatManager {
    streams: Arc<Mutex<HashMap<String, ActiveStreamEntry>>>,
}

impl Default for ChatManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ChatManager {
    pub fn new() -> Self {
        Self {
            streams: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    // -------------------------------------------------------------------------
    // Folders CRUD
    // -------------------------------------------------------------------------

    pub fn list_folders(&self, conn: &Connection) -> Result<Vec<ChatFolder>, ChatError> {
        let mut stmt = conn.prepare(
            "SELECT id, name, color, sort_order, created_at, updated_at
             FROM chat_folders
             ORDER BY sort_order ASC, name COLLATE NOCASE ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(ChatFolder {
                id: row.get(0)?,
                name: row.get(1)?,
                color: row.get(2)?,
                sort_order: row.get(3)?,
                created_at: row.get(4)?,
                updated_at: row.get(5)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn create_folder(
        &self,
        conn: &Connection,
        name: &str,
        color: Option<&str>,
    ) -> Result<ChatFolder, ChatError> {
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.chars().count() > 80 {
            return Err(ChatError::InvalidInput(
                "folder name must be between 1 and 80 characters".to_string(),
            ));
        }
        let id = Uuid::new_v4().to_string();
        let col = color.unwrap_or("indigo").trim();
        let col = if col.is_empty() { "indigo" } else { col };
        let next_order: i32 = conn
            .query_row(
                "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM chat_folders",
                [],
                |row| row.get(0),
            )
            .unwrap_or(0);
        conn.execute(
            "INSERT INTO chat_folders (id, name, color, sort_order) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![&id, trimmed, col, next_order],
        )?;
        self.load_folder(conn, &id)?
            .ok_or(ChatError::NotFound(id))
    }

    pub fn update_folder(
        &self,
        conn: &Connection,
        id: &str,
        name: &str,
        color: Option<&str>,
    ) -> Result<ChatFolder, ChatError> {
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.chars().count() > 80 {
            return Err(ChatError::InvalidInput(
                "folder name must be between 1 and 80 characters".to_string(),
            ));
        }
        let col = color.unwrap_or("indigo").trim();
        let updated = conn.execute(
            "UPDATE chat_folders SET name = ?1, color = ?2, updated_at = datetime('now') WHERE id = ?3",
            rusqlite::params![trimmed, col, id],
        )?;
        if updated == 0 {
            return Err(ChatError::NotFound(format!("folder {id}")));
        }
        self.load_folder(conn, id)?
            .ok_or_else(|| ChatError::NotFound(id.to_string()))
    }

    pub fn delete_folder(&self, conn: &Connection, id: &str) -> Result<bool, ChatError> {
        let deleted = conn.execute("DELETE FROM chat_folders WHERE id = ?1", [id])?;
        Ok(deleted > 0)
    }

    fn load_folder(&self, conn: &Connection, id: &str) -> Result<Option<ChatFolder>, ChatError> {
        let item = conn
            .query_row(
                "SELECT id, name, color, sort_order, created_at, updated_at
                 FROM chat_folders WHERE id = ?1",
                [id],
                |row| {
                    Ok(ChatFolder {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        color: row.get(2)?,
                        sort_order: row.get(3)?,
                        created_at: row.get(4)?,
                        updated_at: row.get(5)?,
                    })
                },
            )
            .optional()?;
        Ok(item)
    }

    // -------------------------------------------------------------------------
    // Conversations CRUD & FTS5 Search
    // -------------------------------------------------------------------------

    pub fn list_conversations(
        &self,
        conn: &Connection,
        folder_id: Option<&str>,
    ) -> Result<Vec<ChatConversation>, ChatError> {
        let sql = if folder_id.is_some() {
            "SELECT c.id, c.title, c.folder_id, c.is_pinned, c.model_config_id,
                    c.secondary_model_config_id, c.split_view_enabled, c.execution_mode,
                    c.system_prompt, c.active_leaf_message_id, c.created_at, c.updated_at,
                    (SELECT COUNT(*) FROM chat_messages m WHERE m.conversation_id = c.id) AS msg_count,
                    (SELECT m.content FROM chat_messages m WHERE m.conversation_id = c.id ORDER BY m.created_at DESC, m.rowid DESC LIMIT 1) AS last_preview
             FROM chat_conversations c
             WHERE c.folder_id = ?1
             ORDER BY c.is_pinned DESC, c.updated_at DESC, c.rowid DESC"
        } else {
            "SELECT c.id, c.title, c.folder_id, c.is_pinned, c.model_config_id,
                    c.secondary_model_config_id, c.split_view_enabled, c.execution_mode,
                    c.system_prompt, c.active_leaf_message_id, c.created_at, c.updated_at,
                    (SELECT COUNT(*) FROM chat_messages m WHERE m.conversation_id = c.id) AS msg_count,
                    (SELECT m.content FROM chat_messages m WHERE m.conversation_id = c.id ORDER BY m.created_at DESC, m.rowid DESC LIMIT 1) AS last_preview
             FROM chat_conversations c
             ORDER BY c.is_pinned DESC, c.updated_at DESC, c.rowid DESC"
        };

        let mut stmt = conn.prepare(sql)?;
        let mapper = |row: &rusqlite::Row<'_>| -> rusqlite::Result<ChatConversation> {
            let preview_raw: Option<String> = row.get(13)?;
            let preview = preview_raw.map(|s| {
                let single = s.replace(['\r', '\n'], " ");
                if single.chars().count() > 110 {
                    format!("{}…", single.chars().take(110).collect::<String>())
                } else {
                    single
                }
            });
            Ok(ChatConversation {
                id: row.get(0)?,
                title: row.get(1)?,
                folder_id: row.get(2)?,
                is_pinned: row.get::<_, i64>(3)? != 0,
                model_config_id: row.get(4)?,
                secondary_model_config_id: row.get(5)?,
                split_view_enabled: row.get::<_, i64>(6)? != 0,
                execution_mode: row.get(7)?,
                system_prompt: row.get(8)?,
                active_leaf_message_id: row.get(9)?,
                created_at: row.get(10)?,
                updated_at: row.get(11)?,
                message_count: row.get::<_, i64>(12)?.max(0) as u32,
                last_message_preview: preview,
            })
        };

        let mut out = Vec::new();
        if let Some(fid) = folder_id {
            let rows = stmt.query_map([fid], mapper)?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let rows = stmt.query_map([], mapper)?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    pub fn load_conversation(
        &self,
        conn: &Connection,
        id: &str,
    ) -> Result<Option<ChatConversation>, ChatError> {
        let item = conn
            .query_row(
                "SELECT c.id, c.title, c.folder_id, c.is_pinned, c.model_config_id,
                        c.secondary_model_config_id, c.split_view_enabled, c.execution_mode,
                        c.system_prompt, c.active_leaf_message_id, c.created_at, c.updated_at,
                        (SELECT COUNT(*) FROM chat_messages m WHERE m.conversation_id = c.id) AS msg_count,
                        (SELECT m.content FROM chat_messages m WHERE m.conversation_id = c.id ORDER BY m.created_at DESC, m.rowid DESC LIMIT 1) AS last_preview
                 FROM chat_conversations c WHERE c.id = ?1",
                [id],
                |row| {
                    let preview_raw: Option<String> = row.get(13)?;
                    let preview = preview_raw.map(|s| {
                        let single = s.replace(['\r', '\n'], " ");
                        if single.chars().count() > 110 {
                            format!("{}…", single.chars().take(110).collect::<String>())
                        } else {
                            single
                        }
                    });
                    Ok(ChatConversation {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        folder_id: row.get(2)?,
                        is_pinned: row.get::<_, i64>(3)? != 0,
                        model_config_id: row.get(4)?,
                        secondary_model_config_id: row.get(5)?,
                        split_view_enabled: row.get::<_, i64>(6)? != 0,
                        execution_mode: row.get(7)?,
                        system_prompt: row.get(8)?,
                        active_leaf_message_id: row.get(9)?,
                        created_at: row.get(10)?,
                        updated_at: row.get(11)?,
                        message_count: row.get::<_, i64>(12)?.max(0) as u32,
                        last_message_preview: preview,
                    })
                },
            )
            .optional()?;
        Ok(item)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_conversation(
        &self,
        conn: &Connection,
        title: Option<&str>,
        folder_id: Option<&str>,
        model_config_id: Option<&str>,
        secondary_model_config_id: Option<&str>,
        split_view_enabled: bool,
        execution_mode: Option<&str>,
        system_prompt: Option<&str>,
    ) -> Result<ChatConversation, ChatError> {
        let id = Uuid::new_v4().to_string();
        let clean_title = title
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Nowy czat");
        let exec_mode = match execution_mode.unwrap_or("sandbox") {
            "system" => "system",
            _ => "sandbox",
        };
        conn.execute(
            "INSERT INTO chat_conversations (
                id, title, folder_id, is_pinned, model_config_id,
                secondary_model_config_id, split_view_enabled, execution_mode, system_prompt
             ) VALUES (?1, ?2, ?3, 0, ?4, ?5, ?6, ?7, ?8)",
            rusqlite::params![
                &id,
                clean_title,
                folder_id,
                model_config_id,
                secondary_model_config_id,
                i64::from(split_view_enabled),
                exec_mode,
                system_prompt,
            ],
        )?;
        self.load_conversation(conn, &id)?
            .ok_or(ChatError::NotFound(id))
    }

    pub fn update_conversation(
        &self,
        conn: &Connection,
        id: &str,
        patch: &ChatConversationPatch,
    ) -> Result<ChatConversation, ChatError> {
        let mut current = self
            .load_conversation(conn, id)?
            .ok_or_else(|| ChatError::NotFound(format!("conversation {id}")))?;

        let title_changed = patch.title.is_some();
        if let Some(ref title) = patch.title {
            let t = title.trim();
            if !t.is_empty() {
                current.title = t.chars().take(200).collect();
            }
        }
        if let Some(ref folder_opt) = patch.folder_id {
            current.folder_id = folder_opt.clone();
        }
        if let Some(pinned) = patch.is_pinned {
            current.is_pinned = pinned;
        }
        if let Some(ref model_opt) = patch.model_config_id {
            current.model_config_id = model_opt.clone();
        }
        if let Some(ref sec_opt) = patch.secondary_model_config_id {
            current.secondary_model_config_id = sec_opt.clone();
        }
        if let Some(split) = patch.split_view_enabled {
            current.split_view_enabled = split;
        }
        if let Some(ref mode) = patch.execution_mode {
            if !matches!(mode.as_str(), "sandbox" | "system") {
                return Err(ChatError::InvalidInput(format!(
                    "invalid execution_mode: {mode}"
                )));
            }
            current.execution_mode = mode.clone();
        }
        if let Some(ref sys_opt) = patch.system_prompt {
            current.system_prompt = sys_opt.clone();
        }
        if let Some(ref leaf_opt) = patch.active_leaf_message_id {
            current.active_leaf_message_id = leaf_opt.clone();
        }

        conn.execute(
            "UPDATE chat_conversations SET
                title = ?1,
                folder_id = ?2,
                is_pinned = ?3,
                model_config_id = ?4,
                secondary_model_config_id = ?5,
                split_view_enabled = ?6,
                execution_mode = ?7,
                system_prompt = ?8,
                active_leaf_message_id = ?9,
                updated_at = datetime('now')
             WHERE id = ?10",
            rusqlite::params![
                &current.title,
                &current.folder_id,
                i64::from(current.is_pinned),
                &current.model_config_id,
                &current.secondary_model_config_id,
                i64::from(current.split_view_enabled),
                &current.execution_mode,
                &current.system_prompt,
                &current.active_leaf_message_id,
                id,
            ],
        )?;

        if title_changed {
            let folded_title = fold_polish_l(&current.title);
            let _ = conn.execute(
                "UPDATE chat_messages_fts SET title = ?1 WHERE conversation_id = ?2",
                rusqlite::params![&folded_title, id],
            );
        }

        self.load_conversation(conn, id)?
            .ok_or_else(|| ChatError::NotFound(id.to_string()))
    }

    pub fn delete_conversation(&self, conn: &Connection, id: &str) -> Result<bool, ChatError> {
        let _ = conn.execute(
            "DELETE FROM chat_messages_fts WHERE conversation_id = ?1",
            [id],
        );
        let deleted = conn.execute("DELETE FROM chat_conversations WHERE id = ?1", [id])?;
        Ok(deleted > 0)
    }

    pub fn list_messages(
        &self,
        conn: &Connection,
        conversation_id: &str,
    ) -> Result<Vec<ChatMessage>, ChatError> {
        let mut stmt = conn.prepare(
            "SELECT id, conversation_id, parent_id, role, content, reasoning_content,
                    tool_calls_json, attachments_json, model_name, arena_side,
                    prompt_tokens, completion_tokens, tokens_per_sec, status, error_message, created_at
             FROM chat_messages
             WHERE conversation_id = ?1
             ORDER BY created_at ASC, rowid ASC",
        )?;
        let rows = stmt.query_map([conversation_id], row_to_chat_message)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_conversation_detail(
        &self,
        conn: &Connection,
        conversation_id: &str,
    ) -> Result<ChatConversationDetail, ChatError> {
        let conversation = self
            .load_conversation(conn, conversation_id)?
            .ok_or_else(|| ChatError::NotFound(format!("conversation {conversation_id}")))?;
        let messages = self.list_messages(conn, conversation_id)?;
        Ok(ChatConversationDetail {
            conversation,
            messages,
        })
    }

    /// Full-text search across conversation titles, messages, and reasoning blocks using SQLite FTS5.
    pub fn search_messages(
        &self,
        conn: &Connection,
        raw_query: &str,
        limit: usize,
    ) -> Result<Vec<ChatSearchHit>, ChatError> {
        let Some(fts_query) = build_safe_fts5_query(raw_query) else {
            return Ok(Vec::new());
        };
        let cap = limit.clamp(1, 100) as i64;
        let mut stmt = conn.prepare(
            "SELECT f.conversation_id, c.title, f.message_id, m.role,
                    snippet(chat_messages_fts, 3, '«', '»', '…', 18) AS snip,
                    m.created_at
             FROM chat_messages_fts f
             JOIN chat_conversations c ON c.id = f.conversation_id
             JOIN chat_messages m ON m.id = f.message_id
             WHERE chat_messages_fts MATCH ?1
             ORDER BY bm25(chat_messages_fts), m.created_at DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(rusqlite::params![fts_query, cap], |row| {
            Ok(ChatSearchHit {
                conversation_id: row.get(0)?,
                conversation_title: row.get(1)?,
                message_id: row.get(2)?,
                role: row.get(3)?,
                snippet: row.get(4)?,
                created_at: row.get(5)?,
            })
        })?;
        let mut hits = Vec::new();
        for r in rows {
            hits.push(r?);
        }
        Ok(hits)
    }

    /// Exports a conversation (following the active branch path) to Markdown or structured JSON.
    pub fn export_conversation(
        &self,
        conn: &Connection,
        conversation_id: &str,
        format: &str,
        active_leaf_id: Option<&str>,
    ) -> Result<ChatExportPayload, ChatError> {
        let detail = self.get_conversation_detail(conn, conversation_id)?;
        let leaf = active_leaf_id
            .or(detail.conversation.active_leaf_message_id.as_deref())
            .map(str::to_string);
        let branch = resolve_branch_messages(&detail.messages, leaf.as_deref());
        let slug = sanitize_filename_slug(&detail.conversation.title);

        match format {
            "json" => {
                let payload = serde_json::json!({
                    "version": 1,
                    "conversation": detail.conversation,
                    "activeBranch": branch,
                    "allMessages": detail.messages,
                });
                let content = serde_json::to_string_pretty(&payload)
                    .map_err(|e| ChatError::InvalidInput(e.to_string()))?;
                Ok(ChatExportPayload {
                    filename: format!("{slug}.json"),
                    mime_type: "application/json".to_string(),
                    content,
                })
            }
            "markdown" | "md" => {
                let mut md = String::new();
                md.push_str(&format!("# {}\n\n", detail.conversation.title));
                md.push_str(&format!(
                    "- **Conversation ID:** `{}`\n- **Created:** {}\n- **Mode:** `{}`\n\n---\n\n",
                    detail.conversation.id,
                    detail.conversation.created_at,
                    detail.conversation.execution_mode
                ));
                for msg in &branch {
                    let heading = match msg.role.as_str() {
                        "user" => "User".to_string(),
                        "assistant" => match &msg.model_name {
                            Some(m) => format!("Assistant ({m})"),
                            None => "Assistant".to_string(),
                        },
                        other => other.to_string(),
                    };
                    md.push_str(&format!("## {heading}\n\n"));
                    if !msg.attachments.is_empty() {
                        md.push_str("**Attachments:** ");
                        let names: Vec<&str> =
                            msg.attachments.iter().map(|a| a.name.as_str()).collect();
                        md.push_str(&names.join(", "));
                        md.push_str("\n\n");
                    }
                    if let Some(ref think) = msg.reasoning_content {
                        if !think.trim().is_empty() {
                            md.push_str("<details>\n<summary>Reasoning (&lt;think&gt;)</summary>\n\n");
                            md.push_str(think.trim());
                            md.push_str("\n\n</details>\n\n");
                        }
                    }
                    md.push_str(&msg.content);
                    md.push_str("\n\n");
                    if !msg.tool_calls.is_empty() {
                        for tc in &msg.tool_calls {
                            md.push_str(&format!(
                                "> **Tool:** `{}` (`{}`)\n> Args: `{}`\n\n",
                                tc.name, tc.status, tc.arguments_json
                            ));
                        }
                    }
                    md.push_str("---\n\n");
                }
                Ok(ChatExportPayload {
                    filename: format!("{slug}.md"),
                    mime_type: "text/markdown;charset=utf-8".to_string(),
                    content: md,
                })
            }
            other => Err(ChatError::InvalidInput(format!(
                "unsupported export format: {other}"
            ))),
        }
    }

    // -------------------------------------------------------------------------
    // Message Insertion, Non-Destructive Branching & SSE Streaming
    // -------------------------------------------------------------------------

    pub fn insert_message(
        &self,
        conn: &Connection,
        msg: &ChatMessage,
        conversation_title: &str,
    ) -> Result<(), ChatError> {
        let tool_calls_json =
            serde_json::to_string(&msg.tool_calls).unwrap_or_else(|_| "[]".to_string());
        let attachments_json =
            serde_json::to_string(&msg.attachments).unwrap_or_else(|_| "[]".to_string());
        conn.execute(
            "INSERT INTO chat_messages (
                id, conversation_id, parent_id, role, content, reasoning_content,
                tool_calls_json, attachments_json, model_name, arena_side,
                prompt_tokens, completion_tokens, tokens_per_sec, status, error_message
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            rusqlite::params![
                &msg.id,
                &msg.conversation_id,
                &msg.parent_id,
                &msg.role,
                &msg.content,
                &msg.reasoning_content,
                &tool_calls_json,
                &attachments_json,
                &msg.model_name,
                &msg.arena_side,
                msg.prompt_tokens.map(i64::from),
                msg.completion_tokens.map(i64::from),
                msg.tokens_per_sec,
                &msg.status,
                &msg.error_message,
            ],
        )?;
        sync_message_fts(
            conn,
            &msg.id,
            &msg.conversation_id,
            conversation_title,
            &msg.content,
            msg.reasoning_content.as_deref().unwrap_or(""),
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn finalize_message_in_db(
        conn: &Connection,
        message_id: &str,
        conversation_id: &str,
        conversation_title: &str,
        content: &str,
        reasoning_content: Option<&str>,
        tool_calls: &[ChatToolCall],
        prompt_tokens: Option<u32>,
        completion_tokens: Option<u32>,
        tokens_per_sec: Option<f64>,
        status: &str,
        error_message: Option<&str>,
    ) -> Result<(), ChatError> {
        let tool_calls_json =
            serde_json::to_string(tool_calls).unwrap_or_else(|_| "[]".to_string());
        conn.execute(
            "UPDATE chat_messages SET
                content = ?1,
                reasoning_content = ?2,
                tool_calls_json = ?3,
                prompt_tokens = ?4,
                completion_tokens = ?5,
                tokens_per_sec = ?6,
                status = ?7,
                error_message = ?8
             WHERE id = ?9",
            rusqlite::params![
                content,
                reasoning_content,
                tool_calls_json,
                prompt_tokens.map(i64::from),
                completion_tokens.map(i64::from),
                tokens_per_sec,
                status,
                error_message,
                message_id,
            ],
        )?;
        conn.execute(
            "UPDATE chat_conversations SET updated_at = datetime('now') WHERE id = ?1",
            [conversation_id],
        )?;
        sync_message_fts(
            conn,
            message_id,
            conversation_id,
            conversation_title,
            content,
            reasoning_content.unwrap_or(""),
        )?;
        Ok(())
    }

    pub fn list_active_streams(
        &self,
        conversation_id: Option<&str>,
    ) -> Vec<ChatStreamStatus> {
        self.streams
            .lock()
            .map(|map| {
                map.values()
                    .filter(|e| {
                        conversation_id
                            .is_none_or(|cid| e.status.conversation_id == cid)
                    })
                    .map(|e| e.status.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn stop_stream(&self, stream_id: &str) -> bool {
        if let Ok(map) = self.streams.lock() {
            if let Some(entry) = map.get(stream_id) {
                entry.cancel.store(true, Ordering::SeqCst);
                return true;
            }
        }
        false
    }

    pub fn stop_conversation_streams(&self, conversation_id: &str) -> usize {
        let mut count = 0usize;
        if let Ok(map) = self.streams.lock() {
            for entry in map.values() {
                if entry.status.conversation_id == conversation_id
                    && entry.status.status == "streaming"
                {
                    entry.cancel.store(true, Ordering::SeqCst);
                    count += 1;
                }
            }
        }
        count
    }

    /// Sends a new user message (or edits an earlier message by passing its `parent_id`, creating
    /// a non-destructive branch) and launches 1 stream (normal) or 2 concurrent streams (Split View Arena).
    #[allow(clippy::too_many_arguments)]
    pub fn send_message_shared(
        self: &Arc<Self>,
        app_handle: Option<AppHandle>,
        db_conn: Arc<Mutex<Connection>>,
        llama_manager: Arc<LlamaManager>,
        scrubber: Arc<SecretScrubber>,
        telemetry: HardwareTelemetry,
        request: ChatSendRequest,
    ) -> Result<ChatSendResult, ChatError> {
        let trimmed_content = request.content.trim().to_string();
        if trimmed_content.is_empty() && request.attachments.is_empty() {
            return Err(ChatError::InvalidInput(
                "message content or at least one attachment is required".to_string(),
            ));
        }

        let (conv, all_messages, user_msg, targets) = {
            let conn = db_conn
                .lock()
                .map_err(|e| ChatError::Database(e.to_string()))?;
            let mut conv = self
                .load_conversation(&conn, &request.conversation_id)?
                .ok_or_else(|| {
                    ChatError::NotFound(format!("conversation {}", request.conversation_id))
                })?;

            // Auto-title conversation on first user prompt if title is still default
            if conv.message_count == 0
                && matches!(conv.title.as_str(), "Nowy czat" | "New Chat")
                && !trimmed_content.is_empty()
            {
                let auto_title = derive_conversation_title(&trimmed_content);
                conn.execute(
                    "UPDATE chat_conversations SET title = ?1, updated_at = datetime('now') WHERE id = ?2",
                    rusqlite::params![&auto_title, &conv.id],
                )?;
                conv.title = auto_title;
            }

            let user_id = Uuid::new_v4().to_string();
            let now_str: String = conn
                .query_row("SELECT datetime('now')", [], |r| r.get(0))
                .unwrap_or_else(|_| "now".to_string());

            let user_msg = ChatMessage {
                id: user_id.clone(),
                conversation_id: conv.id.clone(),
                parent_id: request.parent_id.clone(),
                role: "user".to_string(),
                content: trimmed_content,
                reasoning_content: None,
                tool_calls: Vec::new(),
                attachments: request.attachments.clone(),
                model_name: None,
                arena_side: "primary".to_string(),
                prompt_tokens: None,
                completion_tokens: None,
                tokens_per_sec: None,
                status: "completed".to_string(),
                error_message: None,
                created_at: now_str.clone(),
            };
            self.insert_message(&conn, &user_msg, &conv.title)?;

            let primary_cfg_id = request
                .model_config_id
                .clone()
                .or_else(|| conv.model_config_id.clone());
            let secondary_cfg_id = request
                .secondary_model_config_id
                .clone()
                .or_else(|| conv.secondary_model_config_id.clone());
            let split_enabled = request.split_view_enabled;

            conn.execute(
                "UPDATE chat_conversations
                 SET model_config_id = ?1, secondary_model_config_id = ?2,
                     split_view_enabled = ?3, updated_at = datetime('now')
                 WHERE id = ?4",
                rusqlite::params![
                    &primary_cfg_id,
                    &secondary_cfg_id,
                    i64::from(split_enabled),
                    &conv.id
                ],
            )?;

            let preferred = db::get_app_settings(&conn)
                .map(|s| s.compute_backend)
                .unwrap_or_else(|_| "auto".to_string());
            let slots = llama_manager
                .list_slots(&conn, &telemetry, &preferred, false)
                .unwrap_or_default();
            let configs = llama_manager.list_model_configs(&conn).unwrap_or_default();

            let mut target_specs: Vec<(String, Option<String>, Option<String>)> = Vec::new();
            let resolve_slot = |cfg_id: Option<&str>| -> (Option<String>, Option<String>) {
                let slot = cfg_id
                    .and_then(|cid| slots.iter().find(|s| s.config_id == cid && s.state == "running"))
                    .or_else(|| slots.iter().find(|s| s.state == "running"));
                let name = cfg_id
                    .and_then(|cid| configs.iter().find(|c| c.id == cid).map(|c| c.name.clone()))
                    .or_else(|| slot.map(|s| s.name.clone()));
                (name, slot.and_then(|s| s.endpoint_url.clone()))
            };

            let (p_name, p_url) = resolve_slot(primary_cfg_id.as_deref());
            target_specs.push(("primary".to_string(), p_name, p_url));

            if split_enabled {
                let (s_name, s_url) = resolve_slot(secondary_cfg_id.as_deref());
                target_specs.push(("secondary".to_string(), s_name, s_url));
            }

            let all_msgs = self.list_messages(&conn, &conv.id)?;
            (conv, all_msgs, user_msg, target_specs)
        };

        let history_branch = resolve_branch_messages(&all_messages, Some(&user_msg.id));
        let mut assistant_messages = Vec::new();
        let mut stream_ids = Vec::new();

        for (arena_side, model_name, endpoint_url) in targets {
            let (asst_msg, stream_id) = self.spawn_assistant_stream(
                app_handle.clone(),
                Arc::clone(&db_conn),
                Arc::clone(&scrubber),
                &conv,
                &user_msg.id,
                &history_branch,
                &arena_side,
                model_name,
                endpoint_url,
            )?;
            if arena_side == "primary" {
                if let Ok(conn) = db_conn.lock() {
                    let _ = conn.execute(
                        "UPDATE chat_conversations SET active_leaf_message_id = ?1 WHERE id = ?2",
                        rusqlite::params![&asst_msg.id, &conv.id],
                    );
                }
            }
            assistant_messages.push(asst_msg);
            stream_ids.push(stream_id);
        }

        Ok(ChatSendResult {
            user_message: user_msg,
            assistant_messages,
            stream_ids,
        })
    }

    /// Regenerates an assistant response non-destructively by creating a sibling under the same user parent_id.
    #[allow(clippy::too_many_arguments)]
    pub fn regenerate_message_shared(
        self: &Arc<Self>,
        app_handle: Option<AppHandle>,
        db_conn: Arc<Mutex<Connection>>,
        llama_manager: Arc<LlamaManager>,
        scrubber: Arc<SecretScrubber>,
        telemetry: HardwareTelemetry,
        conversation_id: String,
        target_message_id: String,
        model_config_id: Option<String>,
    ) -> Result<ChatSendResult, ChatError> {
        let (conv, all_messages, user_msg, arena_side, model_name, endpoint_url) = {
            let conn = db_conn
                .lock()
                .map_err(|e| ChatError::Database(e.to_string()))?;
            let conv = self
                .load_conversation(&conn, &conversation_id)?
                .ok_or_else(|| ChatError::NotFound(format!("conversation {conversation_id}")))?;
            let all_msgs = self.list_messages(&conn, &conversation_id)?;
            let target = all_msgs
                .iter()
                .find(|m| m.id == target_message_id)
                .cloned()
                .ok_or_else(|| ChatError::NotFound(format!("message {target_message_id}")))?;

            let (user_msg, side) = if target.role == "assistant" {
                let parent_id = target.parent_id.as_deref().ok_or_else(|| {
                    ChatError::InvalidInput("assistant message has no parent user message".to_string())
                })?;
                let parent = all_msgs
                    .iter()
                    .find(|m| m.id == parent_id)
                    .cloned()
                    .ok_or_else(|| ChatError::NotFound(format!("parent {parent_id}")))?;
                (parent, target.arena_side)
            } else {
                (target, "primary".to_string())
            };

            let cfg_id = model_config_id.or_else(|| {
                if side == "secondary" {
                    conv.secondary_model_config_id.clone()
                } else {
                    conv.model_config_id.clone()
                }
            });
            let preferred = db::get_app_settings(&conn)
                .map(|s| s.compute_backend)
                .unwrap_or_else(|_| "auto".to_string());
            let slots = llama_manager
                .list_slots(&conn, &telemetry, &preferred, false)
                .unwrap_or_default();
            let configs = llama_manager.list_model_configs(&conn).unwrap_or_default();
            let slot = cfg_id
                .as_deref()
                .and_then(|cid| slots.iter().find(|s| s.config_id == cid && s.state == "running"))
                .or_else(|| slots.iter().find(|s| s.state == "running"));
            let name = cfg_id
                .as_deref()
                .and_then(|cid| configs.iter().find(|c| c.id == cid).map(|c| c.name.clone()))
                .or_else(|| slot.map(|s| s.name.clone()));
            let url = slot.and_then(|s| s.endpoint_url.clone());

            (conv, all_msgs, user_msg, side, name, url)
        };

        let history_branch = resolve_branch_messages(&all_messages, Some(&user_msg.id));
        let (asst_msg, stream_id) = self.spawn_assistant_stream(
            app_handle,
            Arc::clone(&db_conn),
            scrubber,
            &conv,
            &user_msg.id,
            &history_branch,
            &arena_side,
            model_name,
            endpoint_url,
        )?;

        if let Ok(conn) = db_conn.lock() {
            let _ = conn.execute(
                "UPDATE chat_conversations SET active_leaf_message_id = ?1 WHERE id = ?2",
                rusqlite::params![&asst_msg.id, &conv.id],
            );
        }

        Ok(ChatSendResult {
            user_message: user_msg,
            assistant_messages: vec![asst_msg],
            stream_ids: vec![stream_id],
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_assistant_stream(
        self: &Arc<Self>,
        app_handle: Option<AppHandle>,
        db_conn: Arc<Mutex<Connection>>,
        scrubber: Arc<SecretScrubber>,
        conv: &ChatConversation,
        parent_user_id: &str,
        history_branch: &[ChatMessage],
        arena_side: &str,
        model_name: Option<String>,
        endpoint_url: Option<String>,
    ) -> Result<(ChatMessage, String), ChatError> {
        let message_id = Uuid::new_v4().to_string();
        let stream_id = Uuid::new_v4().to_string();
        let now_str: String = db_conn
            .lock()
            .ok()
            .and_then(|c| c.query_row("SELECT datetime('now')", [], |r| r.get(0)).ok())
            .unwrap_or_else(|| "now".to_string());

        let initial_status = if endpoint_url.is_some() {
            "streaming"
        } else {
            "error"
        };
        let initial_error = if endpoint_url.is_some() {
            None
        } else {
            Some("No active llama-server slot is running. Start a model in the Models tab first.".to_string())
        };

        let asst_msg = ChatMessage {
            id: message_id.clone(),
            conversation_id: conv.id.clone(),
            parent_id: Some(parent_user_id.to_string()),
            role: "assistant".to_string(),
            content: String::new(),
            reasoning_content: None,
            tool_calls: Vec::new(),
            attachments: Vec::new(),
            model_name: model_name.clone(),
            arena_side: arena_side.to_string(),
            prompt_tokens: None,
            completion_tokens: None,
            tokens_per_sec: None,
            status: initial_status.to_string(),
            error_message: initial_error.clone(),
            created_at: now_str,
        };

        {
            let conn = db_conn
                .lock()
                .map_err(|e| ChatError::Database(e.to_string()))?;
            self.insert_message(&conn, &asst_msg, &conv.title)?;
        }

        let Some(base_url) = endpoint_url else {
            return Ok((asst_msg, stream_id));
        };

        let cancel = Arc::new(AtomicBool::new(false));
        let stream_status = ChatStreamStatus {
            stream_id: stream_id.clone(),
            conversation_id: conv.id.clone(),
            message_id: message_id.clone(),
            arena_side: arena_side.to_string(),
            model_name: model_name.clone(),
            status: "streaming".to_string(),
            content: String::new(),
            reasoning_content: None,
            tool_calls: Vec::new(),
            prompt_tokens: None,
            completion_tokens: None,
            tokens_per_sec: None,
            error_message: None,
        };

        if let Ok(mut map) = self.streams.lock() {
            map.insert(
                stream_id.clone(),
                ActiveStreamEntry {
                    status: stream_status,
                    cancel: Arc::clone(&cancel),
                },
            );
        }

        let openai_messages =
            build_openai_messages(conv.system_prompt.as_deref(), history_branch, &scrubber);
        let manager = Arc::clone(self);
        let conv_id = conv.id.clone();
        let conv_title = conv.title.clone();
        let stream_id_clone = stream_id.clone();
        let message_id_clone = message_id.clone();

        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            let Ok(rt) = rt else {
                return;
            };
            rt.block_on(async move {
                manager
                    .run_sse_stream_loop(
                        app_handle,
                        &db_conn,
                        &base_url,
                        &conv_id,
                        &conv_title,
                        &stream_id_clone,
                        &message_id_clone,
                        &cancel,
                        openai_messages,
                    )
                    .await;
            });
        });

        Ok((asst_msg, stream_id))
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_sse_stream_loop(
        &self,
        app_handle: Option<AppHandle>,
        db_conn: &Mutex<Connection>,
        base_url: &str,
        conversation_id: &str,
        conversation_title: &str,
        stream_id: &str,
        message_id: &str,
        cancel: &AtomicBool,
        openai_messages: Vec<serde_json::Value>,
    ) {
        let client = match reqwest::Client::builder()
            .timeout(Duration::from_secs(600))
            .build()
        {
            Ok(c) => c,
            Err(e) => {
                self.finish_stream_error(
                    app_handle.as_ref(),
                    db_conn,
                    conversation_id,
                    conversation_title,
                    stream_id,
                    message_id,
                    &format!("HTTP client error: {e}"),
                );
                return;
            }
        };

        let url = format!("{}/v1/chat/completions", base_url.trim_end_matches('/'));
        let body = serde_json::json!({
            "messages": openai_messages,
            "stream": true,
            "stream_options": { "include_usage": true }
        });

        let mut resp = match client.post(&url).json(&body).send().await {
            Ok(r) => r,
            Err(e) => {
                self.finish_stream_error(
                    app_handle.as_ref(),
                    db_conn,
                    conversation_id,
                    conversation_title,
                    stream_id,
                    message_id,
                    &format!("Failed to reach llama-server at {url}: {e}"),
                );
                return;
            }
        };

        if !resp.status().is_success() {
            let status_code = resp.status();
            let text = resp.text().await.unwrap_or_default();
            self.finish_stream_error(
                app_handle.as_ref(),
                db_conn,
                conversation_id,
                conversation_title,
                stream_id,
                message_id,
                &format!("llama-server returned HTTP {status_code}: {text}"),
            );
            return;
        }

        let started = Instant::now();
        let mut parser = ThinkStreamParser::default();
        let mut tool_calls_by_idx: HashMap<usize, ChatToolCall> = HashMap::new();
        let mut line_buf = String::new();
        let mut prompt_tokens: Option<u32> = None;
        let mut completion_tokens: Option<u32> = None;
        let mut chunk_token_est: u32 = 0;
        let mut stopped_by_user = false;

        while let Ok(Some(bytes)) = resp.chunk().await {
            if cancel.load(Ordering::SeqCst) {
                stopped_by_user = true;
                break;
            }
            let text = String::from_utf8_lossy(&bytes);
            line_buf.push_str(&text);

            while let Some(nl_idx) = line_buf.find('\n') {
                let raw_line = line_buf[..nl_idx].trim().to_string();
                line_buf.drain(..nl_idx + 1);
                if raw_line.is_empty() || raw_line.starts_with(':') {
                    continue;
                }
                let Some(data) = raw_line.strip_prefix("data:") else {
                    continue;
                };
                let payload = data.trim();
                if payload == "[DONE]" {
                    break;
                }
                let Ok(val) = serde_json::from_str::<serde_json::Value>(payload) else {
                    continue;
                };

                if let Some(usage) = val.get("usage") {
                    if let Some(pt) = usage.get("prompt_tokens").and_then(|v| v.as_u64()) {
                        prompt_tokens = Some(pt as u32);
                    }
                    if let Some(ct) = usage.get("completion_tokens").and_then(|v| v.as_u64()) {
                        completion_tokens = Some(ct as u32);
                    }
                }

                if let Some(choice) = val.get("choices").and_then(|c| c.get(0)) {
                    if let Some(delta) = choice.get("delta") {
                        if let Some(rc) = delta
                            .get("reasoning_content")
                            .and_then(|v| v.as_str())
                        {
                            parser.push_reasoning(rc);
                            chunk_token_est = chunk_token_est.saturating_add(1);
                        }
                        if let Some(c) = delta.get("content").and_then(|v| v.as_str()) {
                            parser.push_content(c);
                            chunk_token_est = chunk_token_est.saturating_add(1);
                        }
                        if let Some(tc_arr) = delta.get("tool_calls").and_then(|v| v.as_array()) {
                            for tc_val in tc_arr {
                                let idx = tc_val
                                    .get("index")
                                    .and_then(|v| v.as_u64())
                                    .unwrap_or(0) as usize;
                                let entry =
                                    tool_calls_by_idx.entry(idx).or_insert_with(|| ChatToolCall {
                                        id: tc_val
                                            .get("id")
                                            .and_then(|v| v.as_str())
                                            .map(ToString::to_string)
                                            .unwrap_or_else(|| format!("call_{idx}")),
                                        name: String::new(),
                                        arguments_json: String::new(),
                                        result: None,
                                        status: "running".to_string(),
                                        duration_ms: None,
                                    });
                                if let Some(id) = tc_val.get("id").and_then(|v| v.as_str()) {
                                    entry.id = id.to_string();
                                }
                                if let Some(func) = tc_val.get("function") {
                                    if let Some(n) = func.get("name").and_then(|v| v.as_str()) {
                                        entry.name.push_str(n);
                                    }
                                    if let Some(a) = func.get("arguments").and_then(|v| v.as_str()) {
                                        entry.arguments_json.push_str(a);
                                    }
                                }
                            }
                        }
                    }
                }

                let elapsed = started.elapsed().as_secs_f64().max(0.05);
                let eff_tokens = completion_tokens.unwrap_or(chunk_token_est);
                let tps = ((f64::from(eff_tokens) / elapsed) * 10.0).round() / 10.0;
                let mut tc_vec: Vec<(usize, ChatToolCall)> =
                    tool_calls_by_idx.iter().map(|(k, v)| (*k, v.clone())).collect();
                tc_vec.sort_by_key(|(k, _)| *k);
                let tool_calls: Vec<ChatToolCall> = tc_vec.into_iter().map(|(_, v)| v).collect();

                let reasoning_opt = if parser.reasoning.trim().is_empty() {
                    None
                } else {
                    Some(parser.reasoning.clone())
                };
                self.update_and_emit_stream(
                    app_handle.as_ref(),
                    stream_id,
                    |s| {
                        s.content = parser.content.clone();
                        s.reasoning_content = reasoning_opt.clone();
                        s.tool_calls = tool_calls.clone();
                        s.prompt_tokens = prompt_tokens;
                        s.completion_tokens = Some(eff_tokens);
                        s.tokens_per_sec = Some(tps);
                    },
                );
            }
        }

        parser.finish();
        let elapsed = started.elapsed().as_secs_f64().max(0.05);
        let final_comp_tokens = completion_tokens.or(if chunk_token_est > 0 {
            Some(chunk_token_est)
        } else {
            None
        });
        let final_tps = final_comp_tokens
            .map(|ct| ((f64::from(ct) / elapsed) * 10.0).round() / 10.0);
        let mut tc_vec: Vec<(usize, ChatToolCall)> =
            tool_calls_by_idx.into_iter().collect();
        tc_vec.sort_by_key(|(k, _)| *k);
        let final_tool_calls: Vec<ChatToolCall> = tc_vec
            .into_iter()
            .map(|(_, mut tc)| {
                if tc.status == "running" {
                    tc.status = "completed".to_string();
                }
                tc
            })
            .collect();
        let final_status = if stopped_by_user { "stopped" } else { "completed" };
        let final_reasoning = if parser.reasoning.trim().is_empty() {
            None
        } else {
            Some(parser.reasoning.trim().to_string())
        };

        if let Ok(conn) = db_conn.lock() {
            let _ = Self::finalize_message_in_db(
                &conn,
                message_id,
                conversation_id,
                conversation_title,
                &parser.content,
                final_reasoning.as_deref(),
                &final_tool_calls,
                prompt_tokens,
                final_comp_tokens,
                final_tps,
                final_status,
                None,
            );
        }

        self.update_and_emit_stream(app_handle.as_ref(), stream_id, |s| {
            s.status = final_status.to_string();
            s.content = parser.content.clone();
            s.reasoning_content = final_reasoning.clone();
            s.tool_calls = final_tool_calls.clone();
            s.prompt_tokens = prompt_tokens;
            s.completion_tokens = final_comp_tokens;
            s.tokens_per_sec = final_tps;
            s.error_message = None;
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_stream_error(
        &self,
        app_handle: Option<&AppHandle>,
        db_conn: &Mutex<Connection>,
        conversation_id: &str,
        conversation_title: &str,
        stream_id: &str,
        message_id: &str,
        err_msg: &str,
    ) {
        if let Ok(conn) = db_conn.lock() {
            let _ = Self::finalize_message_in_db(
                &conn,
                message_id,
                conversation_id,
                conversation_title,
                "",
                None,
                &[],
                None,
                None,
                None,
                "error",
                Some(err_msg),
            );
        }
        self.update_and_emit_stream(app_handle, stream_id, |s| {
            s.status = "error".to_string();
            s.error_message = Some(err_msg.to_string());
        });
    }

    fn update_and_emit_stream(
        &self,
        app_handle: Option<&AppHandle>,
        stream_id: &str,
        update: impl FnOnce(&mut ChatStreamStatus),
    ) {
        let snapshot = if let Ok(mut map) = self.streams.lock() {
            if let Some(entry) = map.get_mut(stream_id) {
                update(&mut entry.status);
                Some(entry.status.clone())
            } else {
                None
            }
        } else {
            None
        };
        if let (Some(app), Some(payload)) = (app_handle, snapshot) {
            let _ = app.emit("chat-stream-event", payload);
        }
    }
}

// -----------------------------------------------------------------------------
// Internal Helpers
// -----------------------------------------------------------------------------

fn row_to_chat_message(row: &rusqlite::Row<'_>) -> rusqlite::Result<ChatMessage> {
    let tool_calls_json: String = row.get(6)?;
    let attachments_json: String = row.get(7)?;
    let tool_calls: Vec<ChatToolCall> =
        serde_json::from_str(&tool_calls_json).unwrap_or_default();
    let attachments: Vec<ChatAttachment> =
        serde_json::from_str(&attachments_json).unwrap_or_default();
    Ok(ChatMessage {
        id: row.get(0)?,
        conversation_id: row.get(1)?,
        parent_id: row.get(2)?,
        role: row.get(3)?,
        content: row.get(4)?,
        reasoning_content: row.get(5)?,
        tool_calls,
        attachments,
        model_name: row.get(8)?,
        arena_side: row.get(9)?,
        prompt_tokens: row.get::<_, Option<i64>>(10)?.map(|v| v.max(0) as u32),
        completion_tokens: row.get::<_, Option<i64>>(11)?.map(|v| v.max(0) as u32),
        tokens_per_sec: row.get(12)?,
        status: row.get(13)?,
        error_message: row.get(14)?,
        created_at: row.get(15)?,
    })
}

fn fold_polish_l(input: &str) -> String {
    input.replace('ł', "l").replace('Ł', "L")
}

fn sync_message_fts(
    conn: &Connection,
    message_id: &str,
    conversation_id: &str,
    title: &str,
    content: &str,
    reasoning: &str,
) -> Result<(), ChatError> {
    conn.execute(
        "DELETE FROM chat_messages_fts WHERE message_id = ?1",
        [message_id],
    )?;
    let f_title = fold_polish_l(title);
    let f_content = fold_polish_l(content);
    let f_reasoning = fold_polish_l(reasoning);
    conn.execute(
        "INSERT INTO chat_messages_fts (message_id, conversation_id, title, content, reasoning_content)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![message_id, conversation_id, f_title, f_content, f_reasoning],
    )?;
    Ok(())
}

fn build_safe_fts5_query(raw: &str) -> Option<String> {
    let folded = fold_polish_l(raw);
    let tokens: Vec<String> = folded
        .split_whitespace()
        .map(|w| {
            w.chars()
                .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
                .collect::<String>()
        })
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{t}\"*"))
        .collect();
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" AND "))
    }
}

fn derive_conversation_title(prompt: &str) -> String {
    let first_line = prompt.lines().find(|l| !l.trim().is_empty()).unwrap_or(prompt).trim();
    let chars: Vec<char> = first_line.chars().collect();
    if chars.len() <= 56 {
        first_line.to_string()
    } else {
        format!("{}…", chars[..55].iter().collect::<String>().trim_end())
    }
}

fn sanitize_filename_slug(title: &str) -> String {
    let slug: String = title
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .chars()
        .take(64)
        .collect();
    if slug.is_empty() {
        "myagent-chat".to_string()
    } else {
        slug
    }
}

/// Resolves the linear ancestor path from root to `leaf_id` (falling back to latest message).
pub fn resolve_branch_messages(
    all_messages: &[ChatMessage],
    leaf_id: Option<&str>,
) -> Vec<ChatMessage> {
    if all_messages.is_empty() {
        return Vec::new();
    }
    let by_id: HashMap<&str, &ChatMessage> =
        all_messages.iter().map(|m| (m.id.as_str(), m)).collect();
    let start_id = leaf_id
        .filter(|id| by_id.contains_key(id))
        .unwrap_or_else(|| all_messages.last().map(|m| m.id.as_str()).unwrap_or(""));

    let mut path = Vec::new();
    let mut visited = HashSet::new();
    let mut cur = Some(start_id);
    while let Some(cid) = cur {
        if !visited.insert(cid) {
            break;
        }
        let Some(msg) = by_id.get(cid) else {
            break;
        };
        path.push((*msg).clone());
        cur = msg.parent_id.as_deref();
    }
    path.reverse();
    path
}

fn build_openai_messages(
    system_prompt: Option<&str>,
    branch: &[ChatMessage],
    scrubber: &SecretScrubber,
) -> Vec<serde_json::Value> {
    let mut out = Vec::new();
    if let Some(sys) = system_prompt.map(str::trim).filter(|s| !s.is_empty()) {
        let safe_sys = scrubber.scrub(sys).scrubbed_text;
        out.push(serde_json::json!({
            "role": "system",
            "content": safe_sys,
        }));
    }
    for msg in branch {
        let mut combined_text = msg.content.clone();
        let mut image_urls: Vec<String> = Vec::new();

        for att in &msg.attachments {
            if att.kind == "image" {
                if let Some(ref url) = att.data_url {
                    image_urls.push(url.clone());
                }
            } else if let Some(ref txt) = att.text_content {
                let lang = att.language.as_deref().unwrap_or("");
                combined_text.push_str(&format!(
                    "\n\n[Attached {}: {}]\n```{lang}\n{txt}\n```",
                    att.kind, att.name
                ));
            }
        }

        let safe_text = scrubber.scrub(&combined_text).scrubbed_text;

        if msg.role == "user" && !image_urls.is_empty() {
            let mut parts = vec![serde_json::json!({ "type": "text", "text": safe_text })];
            for url in image_urls {
                parts.push(serde_json::json!({
                    "type": "image_url",
                    "image_url": { "url": url }
                }));
            }
            out.push(serde_json::json!({
                "role": "user",
                "content": parts,
            }));
        } else {
            out.push(serde_json::json!({
                "role": msg.role,
                "content": safe_text,
            }));
        }
    }
    out
}

// -----------------------------------------------------------------------------
// Unit Tests
// -----------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;

    #[test]
    fn parses_split_think_tags_across_arbitrary_sse_chunks() {
        let mut p = ThinkStreamParser::default();
        p.push_content("<th");
        p.push_content("ink>Step 1: analyze ");
        p.push_content("problem.</th");
        p.push_content("ink>Final **answer**!");
        p.finish();

        assert_eq!(p.reasoning, "Step 1: analyze problem.");
        assert_eq!(p.content, "Final **answer**!");
    }

    #[test]
    fn extracts_text_from_uncompressed_and_flate_pdf_streams() {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder
            .write_all(b"BT /F1 12 Tf (Hello MyAgent PDF!) Tj ET")
            .unwrap();
        let compressed = encoder.finish().unwrap();

        let mut pdf = Vec::new();
        pdf.extend_from_slice(b"%PDF-1.4\n1 0 obj\n<< /Filter /FlateDecode >>\nstream\n");
        pdf.extend_from_slice(&compressed);
        pdf.extend_from_slice(b"\nendstream\nendobj\n%%EOF");

        let extracted = extract_pdf_text_bytes(&pdf);
        assert!(
            extracted.contains("Hello MyAgent PDF!"),
            "unexpected PDF text: {extracted}"
        );
    }

    #[test]
    fn supports_folders_pinning_fts5_polish_search_branching_and_export() {
        let temp_dir = std::env::temp_dir().join(format!("myagent_chat_test_{}", Uuid::new_v4()));
        fs::create_dir_all(&temp_dir).unwrap();
        let conn = db::init_database(&temp_dir.join("myagent.db")).unwrap();
        let mgr = ChatManager::new();

        // 1. Folders & pinned conversations
        let folder = mgr.create_folder(&conn, "Praca", Some("emerald")).unwrap();
        assert_eq!(folder.name, "Praca");
        let conv = mgr
            .create_conversation(
                &conn,
                Some("Analiza architektury"),
                Some(&folder.id),
                None,
                None,
                false,
                Some("sandbox"),
                None,
            )
            .unwrap();
        let pinned = mgr
            .update_conversation(
                &conn,
                &conv.id,
                &ChatConversationPatch {
                    is_pinned: Some(true),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(pinned.is_pinned);
        assert_eq!(mgr.list_conversations(&conn, Some(&folder.id)).unwrap().len(), 1);

        // 2. Non-destructive branching tree (u1 -> a1, plus sibling edit u2 -> a2)
        let u1 = ChatMessage {
            id: "u1".to_string(),
            conversation_id: conv.id.clone(),
            parent_id: None,
            role: "user".to_string(),
            content: "Wyjaśnij proszę zażółć gęślą jaźń w Rust".to_string(),
            reasoning_content: None,
            tool_calls: Vec::new(),
            attachments: Vec::new(),
            model_name: None,
            arena_side: "primary".to_string(),
            prompt_tokens: None,
            completion_tokens: None,
            tokens_per_sec: None,
            status: "completed".to_string(),
            error_message: None,
            created_at: "2026-12-05 01:00:00".to_string(),
        };
        let a1 = ChatMessage {
            id: "a1".to_string(),
            conversation_id: conv.id.clone(),
            parent_id: Some("u1".to_string()),
            role: "assistant".to_string(),
            content: "Pierwsza odpowiedź z gałęzi 1.".to_string(),
            reasoning_content: Some("Analizuję pierwsze zapytanie...".to_string()),
            tool_calls: vec![ChatToolCall {
                id: "call_1".to_string(),
                name: "read_file".to_string(),
                arguments_json: "{\"path\":\"Cargo.toml\"}".to_string(),
                result: Some("ok".to_string()),
                status: "completed".to_string(),
                duration_ms: Some(12),
            }],
            attachments: Vec::new(),
            model_name: Some("Qwen4-35B".to_string()),
            arena_side: "primary".to_string(),
            prompt_tokens: Some(40),
            completion_tokens: Some(25),
            tokens_per_sec: Some(54.2),
            status: "completed".to_string(),
            error_message: None,
            created_at: "2026-12-05 01:00:02".to_string(),
        };
        let u2 = ChatMessage {
            id: "u2".to_string(),
            parent_id: None, // sibling branch root!
            content: "Alternatywna gałąź pytania".to_string(),
            created_at: "2026-12-05 01:01:00".to_string(),
            ..u1.clone()
        };
        let a2 = ChatMessage {
            id: "a2".to_string(),
            parent_id: Some("u2".to_string()),
            content: "Odpowiedź na gałęzi 2.".to_string(),
            created_at: "2026-12-05 01:01:02".to_string(),
            ..a1.clone()
        };

        for msg in [&u1, &a1, &u2, &a2] {
            mgr.insert_message(&conn, msg, &conv.title).unwrap();
        }

        // 3. FTS5 search handles Polish diacritics removal (`zazolc` matches `zażółć`)
        let hits = mgr.search_messages(&conn, "zazolc", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].message_id, "u1");

        // 4. Export branch 1 to Markdown & JSON preserves branch isolation
        let md = mgr
            .export_conversation(&conn, &conv.id, "markdown", Some("a1"))
            .unwrap();
        assert!(md.content.contains("Pierwsza odpowiedź z gałęzi 1."));
        assert!(!md.content.contains("Odpowiedź na gałęzi 2."));
        assert!(md.content.contains("read_file"));

        let json_export = mgr
            .export_conversation(&conn, &conv.id, "json", Some("a2"))
            .unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json_export.content).unwrap();
        assert_eq!(parsed["activeBranch"].as_array().unwrap().len(), 2);
        assert_eq!(parsed["allMessages"].as_array().unwrap().len(), 4);

        // 5. Deleting folder moves conversation cleanly to unfiled (folder_id = None)
        mgr.delete_folder(&conn, &folder.id).unwrap();
        let after_del = mgr.load_conversation(&conn, &conv.id).unwrap().unwrap();
        assert!(after_del.folder_id.is_none());

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
