use regex::Regex;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use thiserror::Error;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::db;
use crate::llama_manager::{recommend_backend_from_telemetry, supported_backends_for_hardware};
use crate::scrubber::SecretScrubber;
use crate::telemetry::HardwareTelemetry;
use crate::vault::{CredentialVault, VaultEntryInput, VaultError};

const HF_API_BASE: &str = "https://huggingface.co";
const HF_TOKEN_META_KEY: &str = "hf_token_meta";
const HF_DOWNLOAD_SETTINGS_KEY: &str = "hf_download_settings";
const HF_VAULT_ENTRY_NAME: &str = "Hugging Face Hub Token";
const HF_VAULT_SERVICE_URL: &str = "https://huggingface.co";
const MAX_README_BYTES: usize = 64 * 1024;

const CTRL_RUNNING: u8 = 0;
const CTRL_PAUSE: u8 = 1;
const CTRL_CANCEL: u8 = 2;

const VERIFIED_AUTHORS: &[&str] = &[
    "unsloth",
    "bartowski",
    "ggml-org",
    "lmstudio-community",
    "qwen",
    "meta-llama",
    "google",
    "mistralai",
    "deepseek-ai",
    "nvidia",
    "microsoft",
    "ibm-granite",
    "allenai",
    "nomic-ai",
    "baai",
    "city96",
    "black-forest-labs",
    "stabilityai",
];

#[derive(Debug, Error)]
pub enum HfHubError {
    #[error("Invalid Hugging Face request: {0}")]
    InvalidInput(String),
    #[error("Hugging Face API or network error: {0}")]
    Network(String),
    #[error("Hugging Face authentication required or forbidden: {0}")]
    Auth(String),
    #[error("Resource not found: {0}")]
    NotFound(String),
    #[error("SHA-256 verification failed: {0}")]
    VerificationFailed(String),
    #[error("Credential Vault error: {0}")]
    Vault(String),
    #[error("Download state error: {0}")]
    Download(String),
    #[error("Database error: {0}")]
    Database(String),
    #[error("I/O error: {0}")]
    Io(String),
}

impl From<rusqlite::Error> for HfHubError {
    fn from(value: rusqlite::Error) -> Self {
        Self::Database(value.to_string())
    }
}

impl From<db::DbError> for HfHubError {
    fn from(value: db::DbError) -> Self {
        Self::Database(value.to_string())
    }
}

impl From<std::io::Error> for HfHubError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value.to_string())
    }
}

impl From<VaultError> for HfHubError {
    fn from(value: VaultError) -> Self {
        Self::Vault(value.to_string())
    }
}

// -----------------------------------------------------------------------------
// Public DTOs (camelCase matching packages/shared/src/contracts.ts)
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HfSupportedFormats {
    pub os: String,
    pub arch: String,
    pub recommended_backend: String,
    pub supported_backends: Vec<String>,
    pub formats: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct HfSearchQuery {
    #[serde(default)]
    pub search: String,
    #[serde(default)]
    pub capabilities: Vec<String>,
    pub min_params_b: Option<f64>,
    pub max_params_b: Option<f64>,
    pub min_context_k: Option<f64>,
    pub max_context_k: Option<f64>,
    #[serde(default = "default_recommended")]
    pub format: String,
    #[serde(default = "default_latest")]
    pub sort: String,
    pub limit: Option<usize>,
}

fn default_recommended() -> String {
    "recommended".to_string()
}

fn default_latest() -> String {
    "latest".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HfModelSummary {
    pub id: String,
    pub repo_name: String,
    pub author: String,
    pub verified_author: bool,
    pub pipeline_tag: Option<String>,
    pub capabilities: Vec<String>,
    pub formats: Vec<String>,
    pub base_model: Option<String>,
    pub likes: u64,
    pub downloads: u64,
    pub last_modified: Option<String>,
    pub created_at: Option<String>,
    pub params_billions: Option<f64>,
    pub context_length: Option<u32>,
    pub license: Option<String>,
    pub is_gated: bool,
    pub is_private: bool,
    pub on_device: bool,
    pub is_pinned: bool,
    pub local_size_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HfQuantizationOption {
    pub id: String,
    pub filename: String,
    pub quant_tag: String,
    pub format: String,
    pub size_bytes: u64,
    pub part_filenames: Vec<String>,
    pub part_count: u32,
    pub sha256: Option<String>,
    pub vram_estimate_gb: f64,
    pub ram_estimate_gb: f64,
    pub fit_status: String,
    pub on_device: bool,
    pub local_path: Option<String>,
    pub mmproj_filename: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HfModelDetail {
    pub summary: HfModelSummary,
    pub quantizations: Vec<HfQuantizationOption>,
    pub readme_markdown: String,
    pub default_quant_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HfDownloadProgress {
    pub download_id: Option<String>,
    pub repo_id: Option<String>,
    pub quant_id: Option<String>,
    pub filename: Option<String>,
    pub transport_used: String,
    pub status: String,
    pub current_part: u32,
    pub total_parts: u32,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub speed_bytes_per_sec: Option<f64>,
    pub percent: f64,
    pub sha256_verified: bool,
    pub local_path: Option<String>,
    pub error: Option<String>,
}

impl Default for HfDownloadProgress {
    fn default() -> Self {
        Self {
            download_id: None,
            repo_id: None,
            quant_id: None,
            filename: None,
            transport_used: "auto".to_string(),
            status: "idle".to_string(),
            current_part: 0,
            total_parts: 0,
            downloaded_bytes: 0,
            total_bytes: None,
            speed_bytes_per_sec: None,
            percent: 0.0,
            sha256_verified: false,
            local_path: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LocalModelRecord {
    pub id: String,
    pub repo_id: String,
    pub repo_name: String,
    pub author: String,
    pub verified_author: bool,
    pub quant_tag: String,
    pub format: String,
    pub pipeline_tag: Option<String>,
    pub capabilities: Vec<String>,
    pub params_billions: Option<f64>,
    pub context_length: Option<u32>,
    pub license: Option<String>,
    pub base_model: Option<String>,
    pub local_path: String,
    pub part_paths: Vec<String>,
    pub mmproj_path: Option<String>,
    pub size_bytes: u64,
    pub sha256: Option<String>,
    pub is_pinned: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VramEstimateRequest {
    pub model_size_bytes: u64,
    pub params_billions: Option<f64>,
    pub ctx_size: u32,
    pub n_gpu_layers: i32,
    pub kv_cache_type_k: String,
    pub kv_cache_type_v: String,
    pub parallel_slots: u32,
    pub vision_enabled: bool,
    pub vram_budget_pct: u32,
    pub gpu_memory_mode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VramEstimateResponse {
    pub gpu_memory_gib: f64,
    pub total_memory_gib: f64,
    pub available_vram_gib: f64,
    pub available_ram_gib: f64,
    pub weights_gib: f64,
    pub kv_cache_gib: f64,
    pub compute_overhead_gib: f64,
    pub vision_projector_gib: f64,
    pub fit_status: String,
    pub exceeds_gpu: bool,
    pub recommended_gpu_layers: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HfTokenStatus {
    pub configured: bool,
    pub vault_locked: bool,
    pub username: Option<String>,
    pub token_preview: Option<String>,
    pub verified_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HfDownloadSettings {
    pub transport: String,
    pub models_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct HfTokenMeta {
    vault_entry_id: String,
    token_preview: String,
    username: Option<String>,
    verified_at: Option<String>,
}

// -----------------------------------------------------------------------------
// Raw Hugging Face Hub API Payloads & Injectable Client Trait
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
pub struct RawHfModelCardData {
    #[serde(default)]
    pub license: Option<serde_json::Value>,
    #[serde(default)]
    pub base_model: Option<serde_json::Value>,
    #[serde(default)]
    pub pipeline_tag: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawHfGgufMeta {
    #[serde(default)]
    pub total: Option<u64>,
    #[serde(default)]
    pub context_length: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawHfSafetensorsMeta {
    #[serde(default)]
    pub total: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawHfModelItem {
    pub id: String,
    #[serde(default)]
    pub sha: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default, rename = "pipeline_tag")]
    pub pipeline_tag: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub likes: u64,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default, rename = "lastModified")]
    pub last_modified: Option<String>,
    #[serde(default, rename = "createdAt")]
    pub created_at: Option<String>,
    #[serde(default)]
    pub gated: Option<serde_json::Value>,
    #[serde(default)]
    pub private: bool,
    #[serde(default, rename = "cardData")]
    pub card_data: Option<RawHfModelCardData>,
    #[serde(default)]
    pub gguf: Option<RawHfGgufMeta>,
    #[serde(default)]
    pub safetensors: Option<RawHfSafetensorsMeta>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawHfLfsInfo {
    #[serde(default)]
    pub oid: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawHfTreeEntry {
    #[serde(rename = "type")]
    pub entry_type: String,
    pub path: String,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub lfs: Option<RawHfLfsInfo>,
}

pub enum DownloadOutcome {
    Completed { sha256: String, total_bytes: u64 },
    Paused { downloaded_bytes: u64 },
    Cancelled,
}

pub type HfChunkProgress<'a> = &'a (dyn Fn(u64, Option<u64>, Option<f64>) + Send + Sync);

pub trait HfApiClient: Send + Sync {
    #[allow(clippy::too_many_arguments)]
    fn search_models(
        &self,
        search: &str,
        filter_tag: &str,
        pipeline_tag: Option<&str>,
        extra_tag: Option<&str>,
        sort_param: &str,
        limit: usize,
        token: Option<&str>,
    ) -> Result<Vec<RawHfModelItem>, HfHubError>;

    fn get_model_info(
        &self,
        repo_id: &str,
        token: Option<&str>,
    ) -> Result<RawHfModelItem, HfHubError>;

    fn list_repo_tree(
        &self,
        repo_id: &str,
        token: Option<&str>,
    ) -> Result<Vec<RawHfTreeEntry>, HfHubError>;

    fn fetch_readme(&self, repo_id: &str, token: Option<&str>) -> Result<String, HfHubError>;

    fn whoami(&self, token: &str) -> Result<String, HfHubError>;

    #[allow(clippy::too_many_arguments)]
    fn download_file_resumable(
        &self,
        repo_id: &str,
        filename: &str,
        dest_part: &Path,
        transport: &str,
        token: Option<&str>,
        control: &AtomicU8,
        on_progress: HfChunkProgress<'_>,
    ) -> Result<DownloadOutcome, HfHubError>;
}

pub struct LiveHfApiClient;

impl LiveHfApiClient {
    fn build_client() -> Result<reqwest::Client, HfHubError> {
        reqwest::Client::builder()
            .user_agent("MyAgent/0.3.0")
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| HfHubError::Network(e.to_string()))
    }

    fn run_async<F, T>(future: F) -> Result<T, HfHubError>
    where
        F: std::future::Future<Output = Result<T, HfHubError>>,
    {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| HfHubError::Network(e.to_string()))?;
        rt.block_on(future)
    }

    fn apply_auth(req: reqwest::RequestBuilder, token: Option<&str>) -> reqwest::RequestBuilder {
        if let Some(tok) = token.map(str::trim).filter(|s| !s.is_empty()) {
            req.bearer_auth(tok)
        } else {
            req
        }
    }
}

impl HfApiClient for LiveHfApiClient {
    fn search_models(
        &self,
        search: &str,
        filter_tag: &str,
        pipeline_tag: Option<&str>,
        extra_tag: Option<&str>,
        sort_param: &str,
        limit: usize,
        token: Option<&str>,
    ) -> Result<Vec<RawHfModelItem>, HfHubError> {
        let client = Self::build_client()?;
        let clamped_limit = limit.clamp(1, 60).to_string();
        let mut params: Vec<(&str, String)> = vec![
            ("limit", clamped_limit),
            ("full", "true".to_string()),
            ("config", "true".to_string()),
            ("direction", "-1".to_string()),
        ];
        if !filter_tag.trim().is_empty() {
            params.push(("filter", filter_tag.to_string()));
        }
        if let Some(tag) = extra_tag.map(str::trim).filter(|s| !s.is_empty()) {
            params.push(("filter", tag.to_string()));
        }
        if let Some(pipe) = pipeline_tag.map(str::trim).filter(|s| !s.is_empty()) {
            params.push(("pipeline_tag", pipe.to_string()));
        }
        if !sort_param.trim().is_empty() {
            params.push(("sort", sort_param.to_string()));
        }
        if !search.trim().is_empty() {
            params.push(("search", search.trim().to_string()));
        }
        let token_owned = token.map(ToOwned::to_owned);

        Self::run_async(async move {
            let url = format!("{HF_API_BASE}/api/models");
            let req = Self::apply_auth(client.get(&url).query(&params), token_owned.as_deref());
            let resp = req
                .send()
                .await
                .map_err(|e| HfHubError::Network(format!("HF search request failed: {e}")))?;
            if resp.status().as_u16() == 401 || resp.status().as_u16() == 403 {
                return Err(HfHubError::Auth(format!(
                    "Hugging Face returned HTTP {} — verify your HF token in Settings",
                    resp.status()
                )));
            }
            if !resp.status().is_success() {
                return Err(HfHubError::Network(format!(
                    "Hugging Face search returned HTTP {}",
                    resp.status()
                )));
            }
            resp.json::<Vec<RawHfModelItem>>()
                .await
                .map_err(|e| HfHubError::Network(format!("invalid HF search JSON: {e}")))
        })
    }

    fn get_model_info(
        &self,
        repo_id: &str,
        token: Option<&str>,
    ) -> Result<RawHfModelItem, HfHubError> {
        validate_repo_id(repo_id)?;
        let client = Self::build_client()?;
        let url = format!("{HF_API_BASE}/api/models/{repo_id}");
        let token_owned = token.map(ToOwned::to_owned);

        Self::run_async(async move {
            let req = Self::apply_auth(client.get(&url), token_owned.as_deref());
            let resp = req
                .send()
                .await
                .map_err(|e| HfHubError::Network(format!("HF model info failed: {e}")))?;
            if resp.status().as_u16() == 401 || resp.status().as_u16() == 403 {
                return Err(HfHubError::Auth(format!(
                    "Access denied ({}) — add or verify your HF token in Settings for gated models",
                    resp.status()
                )));
            }
            if resp.status().as_u16() == 404 {
                return Err(HfHubError::NotFound(format!("model not found: {url}")));
            }
            if !resp.status().is_success() {
                return Err(HfHubError::Network(format!(
                    "HF model info returned HTTP {}",
                    resp.status()
                )));
            }
            resp.json::<RawHfModelItem>()
                .await
                .map_err(|e| HfHubError::Network(format!("invalid HF model info JSON: {e}")))
        })
    }

    fn list_repo_tree(
        &self,
        repo_id: &str,
        token: Option<&str>,
    ) -> Result<Vec<RawHfTreeEntry>, HfHubError> {
        validate_repo_id(repo_id)?;
        let client = Self::build_client()?;
        let url = format!("{HF_API_BASE}/api/models/{repo_id}/tree/main?recursive=true");
        let token_owned = token.map(ToOwned::to_owned);

        Self::run_async(async move {
            let req = Self::apply_auth(client.get(&url), token_owned.as_deref());
            let resp = req
                .send()
                .await
                .map_err(|e| HfHubError::Network(format!("HF tree request failed: {e}")))?;
            if resp.status().as_u16() == 401 || resp.status().as_u16() == 403 {
                return Err(HfHubError::Auth(format!(
                    "Access denied ({}) — gated repository requires an HF token in Settings",
                    resp.status()
                )));
            }
            if !resp.status().is_success() {
                return Err(HfHubError::Network(format!(
                    "HF tree returned HTTP {}",
                    resp.status()
                )));
            }
            resp.json::<Vec<RawHfTreeEntry>>()
                .await
                .map_err(|e| HfHubError::Network(format!("invalid HF tree JSON: {e}")))
        })
    }

    fn fetch_readme(&self, repo_id: &str, token: Option<&str>) -> Result<String, HfHubError> {
        validate_repo_id(repo_id)?;
        let client = Self::build_client()?;
        let url = format!("{HF_API_BASE}/{repo_id}/raw/main/README.md");
        let token_owned = token.map(ToOwned::to_owned);

        Self::run_async(async move {
            let req = Self::apply_auth(client.get(&url), token_owned.as_deref());
            let Ok(resp) = req.send().await else {
                return Ok(String::new());
            };
            if !resp.status().is_success() {
                return Ok(String::new());
            }
            let bytes = resp.bytes().await.unwrap_or_default();
            let capped = if bytes.len() > MAX_README_BYTES {
                &bytes[..MAX_README_BYTES]
            } else {
                &bytes
            };
            Ok(String::from_utf8_lossy(capped).to_string())
        })
    }

    fn whoami(&self, token: &str) -> Result<String, HfHubError> {
        let client = Self::build_client()?;
        let url = format!("{HF_API_BASE}/api/whoami-v2");
        let token_owned = token.trim().to_string();

        Self::run_async(async move {
            let resp = client
                .get(&url)
                .bearer_auth(&token_owned)
                .send()
                .await
                .map_err(|e| HfHubError::Network(format!("HF whoami failed: {e}")))?;
            if resp.status().as_u16() == 401 || resp.status().as_u16() == 403 {
                return Err(HfHubError::Auth(
                    "Invalid or expired Hugging Face token".to_string(),
                ));
            }
            if !resp.status().is_success() {
                return Err(HfHubError::Network(format!(
                    "HF whoami returned HTTP {}",
                    resp.status()
                )));
            }
            let payload: serde_json::Value = resp
                .json()
                .await
                .map_err(|e| HfHubError::Network(format!("invalid whoami JSON: {e}")))?;
            let name = payload
                .get("name")
                .and_then(|v| v.as_str())
                .or_else(|| payload.get("fullname").and_then(|v| v.as_str()))
                .unwrap_or("hf-user")
                .to_string();
            Ok(name)
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn download_file_resumable(
        &self,
        repo_id: &str,
        filename: &str,
        dest_part: &Path,
        transport: &str,
        token: Option<&str>,
        control: &AtomicU8,
        on_progress: HfChunkProgress<'_>,
    ) -> Result<DownloadOutcome, HfHubError> {
        validate_repo_id(repo_id)?;
        validate_relative_filename(filename)?;
        let client = Self::build_client()?;
        let encoded_path = filename
            .split('/')
            .map(url_encode_segment)
            .collect::<Vec<_>>()
            .join("/");
        let url = format!("{HF_API_BASE}/{repo_id}/resolve/main/{encoded_path}?download=true");
        let existing_len = fs::metadata(dest_part).map(|m| m.len()).unwrap_or(0);
        let token_owned = token.map(ToOwned::to_owned);
        let dest_owned = dest_part.to_path_buf();
        let transport_owned = transport.to_string();

        Self::run_async(async move {
            let mut req = Self::apply_auth(client.get(&url), token_owned.as_deref());
            if existing_len > 0 {
                req = req.header("Range", format!("bytes={existing_len}-"));
            }
            if transport_owned == "xet" {
                req = req.header("X-HF-Transport", "xet");
            }

            let mut resp = req
                .send()
                .await
                .map_err(|e| HfHubError::Network(format!("HF download failed: {e}")))?;

            let status = resp.status().as_u16();
            if status == 401 || status == 403 {
                return Err(HfHubError::Auth(format!(
                    "Download forbidden (HTTP {status}) — gated model requires an authorized HF token"
                )));
            }

            let (mut file, mut downloaded, total_size) = if status == 206 && existing_len > 0 {
                let mut f = OpenOptions::new().write(true).open(&dest_owned)?;
                f.seek(SeekFrom::End(0))?;
                let remaining = resp.content_length();
                let total = remaining.map(|r| r.saturating_add(existing_len));
                (f, existing_len, total)
            } else if status == 416 && existing_len > 0 {
                // Already downloaded in full
                let sha = compute_file_sha256(&dest_owned)?;
                return Ok(DownloadOutcome::Completed {
                    sha256: sha,
                    total_bytes: existing_len,
                });
            } else if resp.status().is_success() {
                let f = File::create(&dest_owned)?;
                let total = resp.content_length();
                (f, 0_u64, total)
            } else {
                return Err(HfHubError::Network(format!(
                    "HF download returned HTTP {}",
                    resp.status()
                )));
            };

            let started = Instant::now();
            let initial_offset = downloaded;
            let mut last_emit = Instant::now();
            on_progress(downloaded, total_size, None);

            while let Some(chunk) = resp
                .chunk()
                .await
                .map_err(|e| HfHubError::Network(format!("stream read error: {e}")))?
            {
                let ctrl = control.load(Ordering::SeqCst);
                if ctrl == CTRL_CANCEL {
                    drop(file);
                    let _ = fs::remove_file(&dest_owned);
                    return Ok(DownloadOutcome::Cancelled);
                }
                if ctrl == CTRL_PAUSE {
                    file.flush()?;
                    return Ok(DownloadOutcome::Paused {
                        downloaded_bytes: downloaded,
                    });
                }

                file.write_all(&chunk)?;
                downloaded = downloaded.saturating_add(chunk.len() as u64);

                if last_emit.elapsed() >= Duration::from_millis(120) {
                    let elapsed = started.elapsed().as_secs_f64();
                    let session_bytes = downloaded.saturating_sub(initial_offset);
                    let speed = if elapsed > 0.05 {
                        Some(session_bytes as f64 / elapsed)
                    } else {
                        None
                    };
                    on_progress(downloaded, total_size, speed);
                    last_emit = Instant::now();
                }
            }

            file.flush()?;
            drop(file);
            on_progress(downloaded, total_size.or(Some(downloaded)), None);

            let sha = compute_file_sha256(&dest_owned)?;
            Ok(DownloadOutcome::Completed {
                sha256: sha,
                total_bytes: downloaded,
            })
        })
    }
}

// -----------------------------------------------------------------------------
// Pure Domain Helpers: Platform Formats, Capabilities, Split GGUF, VRAM Calc
// -----------------------------------------------------------------------------

/// Dynamically computes the model formats natively runnable on the current OS/arch/backend.
/// Never exposes MLX on Windows/Linux (Apple Silicon Metal only).
pub fn supported_formats_for_platform(
    os: &str,
    arch: &str,
    recommended_backend: &str,
    supported_backends: Vec<String>,
) -> HfSupportedFormats {
    let mut formats = vec!["gguf".to_string()];
    if os == "macos" && arch == "aarch64" && recommended_backend == "metal" {
        formats.push("mlx".to_string());
    }
    HfSupportedFormats {
        os: os.to_string(),
        arch: arch.to_string(),
        recommended_backend: recommended_backend.to_string(),
        supported_backends,
        formats,
    }
}

pub fn validate_repo_id(repo_id: &str) -> Result<(), HfHubError> {
    let trimmed = repo_id.trim();
    let parts: Vec<&str> = trimmed.split('/').collect();
    if parts.len() != 2 || parts[0].is_empty() || parts[1].is_empty() {
        return Err(HfHubError::InvalidInput(format!(
            "invalid Hugging Face repo id '{repo_id}' (expected 'owner/name')"
        )));
    }
    for seg in parts {
        if seg == "." || seg == ".." || seg.contains("..") {
            return Err(HfHubError::InvalidInput(format!(
                "unsafe repo id segment: {seg}"
            )));
        }
        if !seg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            return Err(HfHubError::InvalidInput(format!(
                "disallowed characters in repo id: {repo_id}"
            )));
        }
    }
    Ok(())
}

pub fn validate_relative_filename(filename: &str) -> Result<(), HfHubError> {
    if filename.trim().is_empty()
        || filename.starts_with('/')
        || filename.starts_with('\\')
        || filename.contains("..")
        || filename.contains('\0')
        || filename.contains(':')
    {
        return Err(HfHubError::InvalidInput(format!(
            "unsafe model filename: {filename}"
        )));
    }
    Ok(())
}

fn url_encode_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub fn compute_file_sha256(path: &Path) -> Result<String, HfHubError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn infer_capabilities(
    repo_id: &str,
    pipeline_tag: Option<&str>,
    tags: &[String],
) -> Vec<String> {
    let lower_id = repo_id.to_lowercase();
    let lower_pipe = pipeline_tag.unwrap_or("").to_lowercase();
    // Skip key:value metadata tags (base_model:..., license:..., arxiv:..., dataset:...) so org/model names like
    // `base_model:thinkingmachines/...` never trigger false positives on capability tags!
    let plain_tags: Vec<String> = tags
        .iter()
        .filter(|t| !t.contains(':'))
        .map(|t| t.to_lowercase())
        .collect();
    let has_exact_tag = |needle: &str| plain_tags.iter().any(|t| t == needle);

    let mut caps: Vec<String> = Vec::new();
    let push_unique = |list: &mut Vec<String>, cap: &str| {
        if !list.iter().any(|c| c == cap) {
            list.push(cap.to_string());
        }
    };

    if matches!(lower_pipe.as_str(), "text-to-image" | "image-to-image")
        || has_exact_tag("text-to-image")
        || has_exact_tag("image-generation")
        || has_exact_tag("diffusers")
        || lower_id.contains("flux")
        || lower_id.contains("sdxl")
        || lower_id.contains("stable-diffusion")
        || lower_id.contains("-image-")
        || lower_id.ends_with("-image-gguf")
    {
        push_unique(&mut caps, "image_gen");
    }

    if matches!(lower_pipe.as_str(), "text-to-video" | "image-to-video")
        || has_exact_tag("text-to-video")
        || has_exact_tag("video-generation")
        || lower_id.contains("wan2")
        || lower_id.contains("ltx-video")
        || lower_id.contains("hunyuanvideo")
    {
        push_unique(&mut caps, "video_gen");
    }

    if matches!(
        lower_pipe.as_str(),
        "feature-extraction" | "sentence-similarity"
    ) || has_exact_tag("sentence-transformers")
        || has_exact_tag("embedding")
        || has_exact_tag("text-embeddings-inference")
        || lower_id.contains("embed")
        || lower_id.contains("bge-")
        || lower_id.contains("e5-")
        || lower_id.contains("rerank")
    {
        push_unique(&mut caps, "embeddings");
    }

    if matches!(
        lower_pipe.as_str(),
        "image-text-to-text" | "visual-question-answering" | "image-to-text" | "any-to-any"
    ) || has_exact_tag("vision")
        || has_exact_tag("multimodal")
        || has_exact_tag("image-text-to-text")
        || lower_id.contains("-vl")
        || lower_id.contains("llava")
        || lower_id.contains("pixtral")
        || lower_id.contains("-vision")
    {
        push_unique(&mut caps, "vision");
    }

    if matches!(
        lower_pipe.as_str(),
        "automatic-speech-recognition"
            | "text-to-speech"
            | "audio-to-audio"
            | "audio-classification"
            | "any-to-any"
    ) || has_exact_tag("audio")
        || has_exact_tag("tts")
        || has_exact_tag("asr")
        || has_exact_tag("speech")
        || lower_id.contains("whisper")
        || lower_id.contains("kokoro")
        || lower_id.contains("-asr")
        || lower_id.contains("-tts")
        || lower_id.contains("-audio")
    {
        push_unique(&mut caps, "audio");
    }

    if has_exact_tag("reasoning")
        || has_exact_tag("thinking")
        || lower_id.contains("-r1")
        || lower_id.contains("qwq")
        || lower_id.contains("-thinking")
        || lower_id.contains("reason")
    {
        push_unique(&mut caps, "reasoning");
    }

    // "text" represents Text-Only models: only assign when the model is NOT vision/audio/image_gen/video_gen/embeddings.
    let has_non_text_modality = caps.iter().any(|c| {
        matches!(
            c.as_str(),
            "vision" | "audio" | "image_gen" | "video_gen" | "embeddings"
        )
    });
    if !has_non_text_modality {
        push_unique(&mut caps, "text");
    }

    caps
}

pub fn matches_capability_filter(model_caps: &[String], selected_caps: &HashSet<String>) -> bool {
    if selected_caps.is_empty() {
        return true;
    }
    let wants_reasoning = selected_caps.contains("reasoning");
    let modalities: Vec<&String> = selected_caps
        .iter()
        .filter(|c| c.as_str() != "reasoning")
        .collect();

    if wants_reasoning && !model_caps.iter().any(|c| c == "reasoning") {
        return false;
    }
    if !modalities.is_empty()
        && !modalities
            .iter()
            .any(|m| model_caps.iter().any(|c| c == m.as_str()))
    {
        return false;
    }
    true
}

fn build_hf_search_plans(selected_caps: &HashSet<String>) -> Vec<(Option<&'static str>, Option<&'static str>)> {
    if selected_caps.is_empty() {
        return vec![(None, None)];
    }
    let wants_reasoning = selected_caps.contains("reasoning");
    let reasoning_tag = if wants_reasoning {
        Some("reasoning")
    } else {
        None
    };

    let mut plans: Vec<(Option<&'static str>, Option<&'static str>)> = Vec::new();
    for cap in selected_caps {
        match cap.as_str() {
            "vision" => plans.push((Some("image-text-to-text"), reasoning_tag)),
            "image_gen" => plans.push((Some("text-to-image"), None)),
            "video_gen" => plans.push((Some("text-to-video"), None)),
            "embeddings" => plans.push((Some("feature-extraction"), None)),
            "text" => plans.push((Some("text-generation"), reasoning_tag)),
            "audio" => {
                plans.push((Some("automatic-speech-recognition"), None));
                plans.push((Some("text-to-speech"), None));
                plans.push((None, Some("audio")));
            }
            "reasoning" => {}
            _ => {}
        }
    }
    if plans.is_empty() && wants_reasoning {
        plans.push((None, Some("reasoning")));
    }
    plans
}

pub fn infer_params_billions(item: &RawHfModelItem) -> Option<f64> {
    if let Some(total) = item
        .gguf
        .as_ref()
        .and_then(|g| g.total)
        .or_else(|| item.safetensors.as_ref().and_then(|s| s.total))
    {
        if total > 10_000_000 {
            let b = total as f64 / 1_000_000_000.0;
            return Some((b * 10.0).round() / 10.0);
        }
    }

    static MOE_RE: OnceLock<Regex> = OnceLock::new();
    static PARAMS_RE: OnceLock<Regex> = OnceLock::new();
    let moe_re = MOE_RE.get_or_init(|| Regex::new(r"(?i)(\d+)x(\d+(?:\.\d+)?)b\b").unwrap());
    let params_re =
        PARAMS_RE.get_or_init(|| Regex::new(r"(?i)(?:^|[-_/])(\d+(?:\.\d+)?)b(?:$|[-_/])").unwrap());

    if let Some(caps) = moe_re.captures(&item.id) {
        if let (Ok(experts), Ok(each)) = (caps[1].parse::<f64>(), caps[2].parse::<f64>()) {
            return Some(((experts * each) * 10.0).round() / 10.0);
        }
    }
    if let Some(caps) = params_re.captures(&item.id) {
        if let Ok(val) = caps[1].parse::<f64>() {
            return Some((val * 10.0).round() / 10.0);
        }
    }
    None
}

pub fn infer_context_length(item: &RawHfModelItem) -> Option<u32> {
    if let Some(ctx) = item.gguf.as_ref().and_then(|g| g.context_length) {
        if ctx >= 512 {
            return Some(ctx);
        }
    }
    let lower = item.id.to_lowercase();
    if lower.contains("1m") {
        return Some(1_048_576);
    }
    if lower.contains("256k") || lower.contains("qwen4") {
        return Some(262_144);
    }
    if lower.contains("128k") || lower.contains("llama-3") || lower.contains("qwen3") {
        return Some(131_072);
    }
    if lower.contains("32k") || lower.contains("qwen2.5") || lower.contains("mistral") {
        return Some(32_768);
    }
    Some(32_768)
}

fn extract_license(item: &RawHfModelItem) -> Option<String> {
    if let Some(val) = item.card_data.as_ref().and_then(|c| c.license.as_ref()) {
        if let Some(s) = val.as_str() {
            return Some(s.to_string());
        }
    }
    item.tags
        .iter()
        .find_map(|t| t.strip_prefix("license:").map(ToOwned::to_owned))
}

fn extract_base_model(item: &RawHfModelItem) -> Option<String> {
    if let Some(val) = item.card_data.as_ref().and_then(|c| c.base_model.as_ref()) {
        if let Some(s) = val.as_str() {
            return Some(s.to_string());
        }
        if let Some(arr) = val.as_array() {
            if let Some(first) = arr.first().and_then(|v| v.as_str()) {
                return Some(first.to_string());
            }
        }
    }
    item.tags
        .iter()
        .find_map(|t| t.strip_prefix("base_model:").map(ToOwned::to_owned))
}

fn is_gated_value(val: Option<&serde_json::Value>) -> bool {
    match val {
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::String(s)) => !s.is_empty() && s != "false",
        _ => false,
    }
}

pub fn extract_quant_tag(filename: &str) -> String {
    let base = Path::new(filename)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(filename);
    let stem = base
        .strip_suffix(".gguf")
        .or_else(|| base.strip_suffix(".GGUF"))
        .unwrap_or(base);

    // Strip split-GGUF suffix like -00001-of-00003
    static SPLIT_RE: OnceLock<Regex> = OnceLock::new();
    let split_re = SPLIT_RE.get_or_init(|| Regex::new(r"(?i)-\d{5}-of-\d{5}$").unwrap());
    let clean = split_re.replace(stem, "").to_string();

    static QUANT_RE: OnceLock<Regex> = OnceLock::new();
    let quant_re = QUANT_RE.get_or_init(|| {
        Regex::new(r"(?i)(?:UD-)?(?:IQ[1-4]_(?:XXS|XS|S|M|NL)|Q[2-8]_[01K](?:_(?:XXS|XS|S|M|L|XL))?|BF16|F16|F32|MXFP4_MOE|TQ[12]_0)").unwrap()
    });
    if let Some(m) = quant_re.find(&clean) {
        return m.as_str().to_uppercase();
    }

    clean
        .rsplit(['-', '.'])
        .next()
        .unwrap_or("GGUF")
        .to_uppercase()
}

fn split_group_key(path: &str) -> String {
    static SPLIT_RE: OnceLock<Regex> = OnceLock::new();
    let split_re = SPLIT_RE.get_or_init(|| Regex::new(r"(?i)-\d{5}-of-\d{5}(\.gguf)$").unwrap());
    split_re.replace(path, "$1").to_string()
}

/// Deterministic VRAM & RAM compatibility calculator used both for HF quant badges
/// and real-time Run Settings memory previews.
pub fn calculate_vram_estimate(
    req: &VramEstimateRequest,
    telemetry: &HardwareTelemetry,
    vram_limit_gb: Option<f64>,
) -> VramEstimateResponse {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let weights_gib = (req.model_size_bytes as f64 / GIB).max(0.1);

    let params_b = req
        .params_billions
        .filter(|p| *p > 0.0)
        .unwrap_or_else(|| (weights_gib * 1.45).max(1.0));

    // Estimate KV-cache bytes per token based on model scale (GQA heuristic) & KV dtype
    let bytes_per_elem = |dtype: &str| match dtype {
        "f16" => 2.0,
        "q8_0" => 1.06,
        "q4_0" => 0.56,
        _ => 1.06,
    };
    let approx_layers: f64 = if params_b <= 3.0 {
        26.0
    } else if params_b <= 9.0 {
        32.0
    } else if params_b <= 16.0 {
        40.0
    } else if params_b <= 36.0 {
        64.0
    } else {
        80.0
    };
    let kv_dim: f64 = if params_b <= 3.0 { 512.0 } else { 1024.0 };
    let bytes_per_token =
        approx_layers * kv_dim * (bytes_per_elem(&req.kv_cache_type_k) + bytes_per_elem(&req.kv_cache_type_v));
    let kv_cache_gib = (f64::from(req.ctx_size)
        * bytes_per_token
        * f64::from(req.parallel_slots.max(1)))
        / GIB;

    let compute_overhead_gib = (0.35 + (f64::from(req.ctx_size) / 131_072.0) * 0.45).clamp(0.35, 1.5);
    let vision_projector_gib = if req.vision_enabled { 0.65 } else { 0.0 };

    let total_memory_gib = weights_gib + kv_cache_gib + compute_overhead_gib + vision_projector_gib;

    let detected_vram_gib = telemetry
        .gpus
        .first()
        .and_then(|g| g.vram_total_mb)
        .map(|mb| mb / 1024.0)
        .unwrap_or(0.0);
    let available_vram_gib = match vram_limit_gb {
        Some(limit) if limit > 0.0 && detected_vram_gib > 0.0 => detected_vram_gib.min(limit),
        Some(limit) if limit > 0.0 => limit,
        _ => detected_vram_gib,
    };
    let available_ram_gib = telemetry.ram_total_mb / 1024.0;

    let effective_layer_fraction = if available_vram_gib <= 0.1
        || req.gpu_memory_mode == "cpu_offload"
        || req.n_gpu_layers == 0
    {
        0.0
    } else if req.n_gpu_layers < 0 || req.n_gpu_layers as f64 >= approx_layers {
        1.0
    } else {
        (req.n_gpu_layers as f64 / approx_layers).clamp(0.0, 1.0)
    };

    let gpu_memory_gib = if effective_layer_fraction <= 0.0 {
        0.0
    } else {
        weights_gib * effective_layer_fraction
            + kv_cache_gib * effective_layer_fraction
            + compute_overhead_gib
            + vision_projector_gib
    };

    let budget_ratio = (f64::from(req.vram_budget_pct.clamp(10, 100)) / 100.0).min(0.98);
    let usable_vram_gib = available_vram_gib * budget_ratio;
    let usable_total_gib = usable_vram_gib + available_ram_gib * 0.85;

    let exceeds_gpu = available_vram_gib > 0.1 && gpu_memory_gib > usable_vram_gib;

    let fit_status = if total_memory_gib > usable_total_gib {
        "too_large"
    } else if available_vram_gib <= 0.1 || req.gpu_memory_mode == "cpu_offload" {
        "cpu_only"
    } else if total_memory_gib <= usable_vram_gib {
        "fits_vram"
    } else if usable_vram_gib >= compute_overhead_gib + weights_gib * 0.2 {
        "partial_offload"
    } else {
        "cpu_only"
    };

    let recommended_gpu_layers = if available_vram_gib <= 0.1 {
        0
    } else if total_memory_gib <= usable_vram_gib {
        999
    } else {
        let room_for_weights = (usable_vram_gib - compute_overhead_gib - vision_projector_gib).max(0.0);
        let ratio = (room_for_weights / (weights_gib + kv_cache_gib).max(0.1)).clamp(0.0, 1.0);
        (approx_layers * ratio).floor() as i32
    };

    let round2 = |v: f64| (v * 100.0).round() / 100.0;

    VramEstimateResponse {
        gpu_memory_gib: round2(gpu_memory_gib),
        total_memory_gib: round2(total_memory_gib),
        available_vram_gib: round2(available_vram_gib),
        available_ram_gib: round2(available_ram_gib),
        weights_gib: round2(weights_gib),
        kv_cache_gib: round2(kv_cache_gib),
        compute_overhead_gib: round2(compute_overhead_gib),
        vision_projector_gib: round2(vision_projector_gib),
        fit_status: fit_status.to_string(),
        exceeds_gpu,
        recommended_gpu_layers,
    }
}

/// Groups raw HF tree entries into selectable quantizations (merging split GGUF parts & mmproj).
pub fn parse_quantizations_from_tree(
    entries: &[RawHfTreeEntry],
    params_billions: Option<f64>,
    default_ctx: u32,
    telemetry: &HardwareTelemetry,
    vram_limit_gb: Option<f64>,
    local_paths_by_quant: &HashMap<String, String>,
) -> Vec<HfQuantizationOption> {
    let mut mmproj_candidates: Vec<String> = Vec::new();
    let mut groups: BTreeMap<String, Vec<&RawHfTreeEntry>> = BTreeMap::new();

    for entry in entries {
        if entry.entry_type != "file" {
            continue;
        }
        let lower = entry.path.to_lowercase();
        if !lower.ends_with(".gguf") {
            continue;
        }
        if lower.contains("mmproj") {
            mmproj_candidates.push(entry.path.clone());
            continue;
        }
        let key = split_group_key(&entry.path);
        groups.entry(key).or_default().push(entry);
    }

    mmproj_candidates.sort();
    let preferred_mmproj = mmproj_candidates
        .iter()
        .find(|p| p.to_lowercase().contains("f16") || p.to_lowercase().contains("bf16"))
        .or_else(|| mmproj_candidates.first())
        .cloned();

    let mut options: Vec<HfQuantizationOption> = Vec::new();
    for (_group_key, mut parts) in groups {
        parts.sort_by(|a, b| a.path.cmp(&b.path));
        let Some(first) = parts.first() else {
            continue;
        };
        let quant_tag = extract_quant_tag(&first.path);
        let size_bytes: u64 = parts
            .iter()
            .map(|p| {
                p.lfs
                    .as_ref()
                    .and_then(|l| l.size)
                    .or(p.size)
                    .unwrap_or(0)
            })
            .sum();
        let part_filenames: Vec<String> = parts.iter().map(|p| p.path.clone()).collect();
        let sha256 = first.lfs.as_ref().and_then(|l| l.oid.clone());

        let est = calculate_vram_estimate(
            &VramEstimateRequest {
                model_size_bytes: size_bytes,
                params_billions,
                ctx_size: default_ctx.clamp(4096, 32768),
                n_gpu_layers: 999,
                kv_cache_type_k: "q8_0".to_string(),
                kv_cache_type_v: "q8_0".to_string(),
                parallel_slots: 1,
                vision_enabled: preferred_mmproj.is_some(),
                vram_budget_pct: 95,
                gpu_memory_mode: "default".to_string(),
            },
            telemetry,
            vram_limit_gb,
        );

        let local_path = local_paths_by_quant.get(&quant_tag).cloned();
        let on_device = local_path.is_some();

        options.push(HfQuantizationOption {
            id: quant_tag.clone(),
            filename: first.path.clone(),
            quant_tag,
            format: "gguf".to_string(),
            size_bytes,
            part_count: part_filenames.len() as u32,
            part_filenames,
            sha256,
            vram_estimate_gb: est.gpu_memory_gib,
            ram_estimate_gb: est.total_memory_gib,
            fit_status: est.fit_status,
            on_device,
            local_path,
            mmproj_filename: preferred_mmproj.clone(),
        });
    }

    // Sort: fits_vram first, then Q4_K_M / UD-Q4_K_M preferred, then size ascending
    options.sort_by(|a, b| {
        let rank = |s: &str| match s {
            "fits_vram" => 0,
            "partial_offload" => 1,
            "cpu_only" => 2,
            _ => 3,
        };
        let a_q4 = a.quant_tag.contains("Q4_K_M");
        let b_q4 = b.quant_tag.contains("Q4_K_M");
        rank(&a.fit_status)
            .cmp(&rank(&b.fit_status))
            .then(b_q4.cmp(&a_q4))
            .then(a.size_bytes.cmp(&b.size_bytes))
    });

    options
}

// -----------------------------------------------------------------------------
// HfHubManager — Stateful Service for Search, Downloads, Vault Token & Local DB
// -----------------------------------------------------------------------------

struct DownloadJobEntry {
    progress: HfDownloadProgress,
    control: Arc<AtomicU8>,
}

pub struct HfHubManager {
    default_models_dir: PathBuf,
    client: Arc<dyn HfApiClient>,
    downloads: Arc<Mutex<Vec<DownloadJobEntry>>>,
}

impl HfHubManager {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            default_models_dir: data_dir.join("models"),
            client: Arc::new(LiveHfApiClient),
            downloads: Arc::new(Mutex::new(Vec::new())),
        }
    }

    #[cfg(test)]
    pub fn with_client(data_dir: &Path, client: Arc<dyn HfApiClient>) -> Self {
        Self {
            default_models_dir: data_dir.join("models"),
            client,
            downloads: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn get_supported_formats(
        &self,
        telemetry: &HardwareTelemetry,
        preferred_setting: &str,
    ) -> HfSupportedFormats {
        let (recommended_backend, _) =
            recommend_backend_from_telemetry(telemetry, std::env::consts::OS, preferred_setting);
        let supported_backends = supported_backends_for_hardware(telemetry, std::env::consts::OS);
        supported_formats_for_platform(
            std::env::consts::OS,
            std::env::consts::ARCH,
            &recommended_backend,
            supported_backends,
        )
    }

    pub fn get_download_settings(&self, conn: &Connection) -> Result<HfDownloadSettings, HfHubError> {
        let raw: Option<String> = conn
            .query_row(
                "SELECT value FROM app_preferences WHERE key = ?1",
                [HF_DOWNLOAD_SETTINGS_KEY],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(json) = raw {
            if let Ok(mut parsed) = serde_json::from_str::<HfDownloadSettings>(&json) {
                if !matches!(parsed.transport.as_str(), "auto" | "http" | "xet") {
                    parsed.transport = "auto".to_string();
                }
                if parsed.models_dir.trim().is_empty() {
                    parsed.models_dir = self.default_models_dir.display().to_string();
                }
                return Ok(parsed);
            }
        }
        Ok(HfDownloadSettings {
            transport: "auto".to_string(),
            models_dir: self.default_models_dir.display().to_string(),
        })
    }

    pub fn set_download_settings(
        &self,
        conn: &Connection,
        settings: &HfDownloadSettings,
    ) -> Result<HfDownloadSettings, HfHubError> {
        if !matches!(settings.transport.as_str(), "auto" | "http" | "xet") {
            return Err(HfHubError::InvalidInput(format!(
                "unsupported download transport: {}",
                settings.transport
            )));
        }
        let dir = if settings.models_dir.trim().is_empty() {
            self.default_models_dir.display().to_string()
        } else {
            settings.models_dir.trim().to_string()
        };
        let normalized = HfDownloadSettings {
            transport: settings.transport.clone(),
            models_dir: dir,
        };
        let json = serde_json::to_string(&normalized)
            .map_err(|e| HfHubError::InvalidInput(e.to_string()))?;
        conn.execute(
            "INSERT INTO app_preferences (key, value, updated_at) VALUES (?1, ?2, datetime('now'))
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = datetime('now')",
            rusqlite::params![HF_DOWNLOAD_SETTINGS_KEY, json],
        )?;
        let _ = self.sync_local_models_from_disk(conn);
        Ok(normalized)
    }

    // -------------------------------------------------------------------------
    // HF Token Management (Encrypted in Credential Vault)
    // -------------------------------------------------------------------------

    fn load_token_meta(conn: &Connection) -> Result<Option<HfTokenMeta>, HfHubError> {
        let raw: Option<String> = conn
            .query_row(
                "SELECT value FROM app_preferences WHERE key = ?1",
                [HF_TOKEN_META_KEY],
                |row| row.get(0),
            )
            .optional()?;
        Ok(raw.and_then(|j| serde_json::from_str::<HfTokenMeta>(&j).ok()))
    }

    fn save_token_meta(conn: &Connection, meta: &HfTokenMeta) -> Result<(), HfHubError> {
        let json =
            serde_json::to_string(meta).map_err(|e| HfHubError::Database(e.to_string()))?;
        conn.execute(
            "INSERT INTO app_preferences (key, value, updated_at) VALUES (?1, ?2, datetime('now'))
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = datetime('now')",
            rusqlite::params![HF_TOKEN_META_KEY, json],
        )?;
        Ok(())
    }

    fn resolve_hf_token(
        conn: &Connection,
        vault: &CredentialVault,
    ) -> Result<Option<Zeroizing<String>>, HfHubError> {
        let status = vault.status(conn)?;
        if status.locked {
            return Ok(None);
        }
        if let Some(meta) = Self::load_token_meta(conn)? {
            match vault.resolve_secret_field(conn, &meta.vault_entry_id, Some("apiKey"), "hf_hub") {
                Ok(tok) => return Ok(Some(tok)),
                Err(VaultError::NotFound(_)) => {}
                Err(err) => return Err(HfHubError::Vault(err.to_string())),
            }
        }
        // Fallback: auto-discover any Hugging Face entry added directly in Credential Vault
        let entries = vault.list_entries(conn)?;
        if let Some(entry) = entries.into_iter().find(|e| {
            let name = e.name.to_lowercase();
            let url = e.service_url.as_deref().unwrap_or("").to_lowercase();
            url.contains("huggingface.co") || name.contains("hf_token") || name.contains("hugging face")
        }) {
            if let Ok(tok) = vault.resolve_secret_field(conn, &entry.id, None, "hf_hub") {
                return Ok(Some(tok));
            }
        }
        Ok(None)
    }

    pub fn get_hf_token_status(
        &self,
        conn: &Connection,
        vault: &CredentialVault,
    ) -> Result<HfTokenStatus, HfHubError> {
        let v_status = vault.status(conn)?;
        if let Some(meta) = Self::load_token_meta(conn)? {
            let exists = vault
                .list_entries(conn)?
                .iter()
                .any(|e| e.id == meta.vault_entry_id);
            if exists {
                return Ok(HfTokenStatus {
                    configured: true,
                    vault_locked: v_status.locked,
                    username: meta.username,
                    token_preview: Some(meta.token_preview),
                    verified_at: meta.verified_at,
                });
            }
        }
        let discovered = vault.list_entries(conn)?.into_iter().find(|e| {
            let name = e.name.to_lowercase();
            let url = e.service_url.as_deref().unwrap_or("").to_lowercase();
            url.contains("huggingface.co") || name.contains("hf_token") || name.contains("hugging face")
        });
        Ok(HfTokenStatus {
            configured: discovered.is_some(),
            vault_locked: v_status.locked,
            username: None,
            token_preview: discovered.map(|_| "hf_••••••••".to_string()),
            verified_at: None,
        })
    }

    pub fn save_hf_token(
        &self,
        conn: &mut Connection,
        vault: &CredentialVault,
        scrubber: &SecretScrubber,
        raw_token: &str,
    ) -> Result<HfTokenStatus, HfHubError> {
        let token = Zeroizing::new(raw_token.trim().to_string());
        if token.len() < 8 {
            return Err(HfHubError::InvalidInput(
                "Hugging Face token must be at least 8 characters long".to_string(),
            ));
        }

        let mut secrets = BTreeMap::new();
        secrets.insert("apiKey".to_string(), token.as_str().to_string());
        let input = VaultEntryInput {
            entry_type: "api_key".to_string(),
            name: HF_VAULT_ENTRY_NAME.to_string(),
            service_url: Some(HF_VAULT_SERVICE_URL.to_string()),
            secrets,
        };

        let existing_meta = Self::load_token_meta(conn)?;
        let summary = if let Some(ref meta) = existing_meta {
            match vault.update_entry(conn, &meta.vault_entry_id, &input) {
                Ok(s) => s,
                Err(VaultError::NotFound(_)) => vault.create_entry(conn, &input)?,
                Err(err) => return Err(err.into()),
            }
        } else {
            vault.create_entry(conn, &input)?
        };

        let prefix: String = token.chars().take(5).collect();
        let preview = format!("{prefix}••••••••");
        let meta = HfTokenMeta {
            vault_entry_id: summary.id,
            token_preview: preview,
            username: None,
            verified_at: None,
        };
        Self::save_token_meta(conn, &meta)?;
        let _ = scrubber.refresh_from_vault(vault, conn);
        db::record_audit_log(conn, "user", "hf.token.save", Some("huggingface.co"), "ok", None)?;

        self.get_hf_token_status(conn, vault)
    }

    pub fn delete_hf_token(
        &self,
        conn: &mut Connection,
        vault: &CredentialVault,
        scrubber: &SecretScrubber,
    ) -> Result<HfTokenStatus, HfHubError> {
        if let Some(meta) = Self::load_token_meta(conn)? {
            let _ = vault.delete_entry(conn, &meta.vault_entry_id);
        }
        conn.execute(
            "DELETE FROM app_preferences WHERE key = ?1",
            [HF_TOKEN_META_KEY],
        )?;
        let _ = scrubber.refresh_from_vault(vault, conn);
        db::record_audit_log(
            conn,
            "user",
            "hf.token.delete",
            Some("huggingface.co"),
            "ok",
            None,
        )?;
        self.get_hf_token_status(conn, vault)
    }

    pub fn verify_hf_token_shared(
        &self,
        db_conn: &Mutex<Connection>,
        vault: &CredentialVault,
    ) -> Result<HfTokenStatus, HfHubError> {
        let token = {
            let conn = db_conn
                .lock()
                .map_err(|e| HfHubError::Database(e.to_string()))?;
            Self::resolve_hf_token(&conn, vault)?
                .ok_or_else(|| HfHubError::Auth("No unlocked Hugging Face token configured".to_string()))?
        };

        let username = self.client.whoami(token.as_str())?;

        let conn = db_conn
            .lock()
            .map_err(|e| HfHubError::Database(e.to_string()))?;
        let now_str: String = conn
            .query_row("SELECT datetime('now')", [], |row| row.get(0))
            .unwrap_or_else(|_| "just now".to_string());
        if let Some(mut meta) = Self::load_token_meta(&conn)? {
            meta.username = Some(username.clone());
            meta.verified_at = Some(now_str);
            Self::save_token_meta(&conn, &meta)?;
        }
        db::record_audit_log(
            &conn,
            "user",
            "hf.token.verify",
            Some("huggingface.co"),
            "ok",
            Some(&format!("user={username}")),
        )?;
        self.get_hf_token_status(&conn, vault)
    }

    // -------------------------------------------------------------------------
    // Search & Detail
    // -------------------------------------------------------------------------

    pub fn search_models_shared(
        &self,
        db_conn: &Mutex<Connection>,
        vault: &CredentialVault,
        telemetry: &HardwareTelemetry,
        preferred_backend: &str,
        query: &HfSearchQuery,
    ) -> Result<Vec<HfModelSummary>, HfHubError> {
        let supported = self.get_supported_formats(telemetry, preferred_backend);
        let (token, local_models) = {
            let conn = db_conn
                .lock()
                .map_err(|e| HfHubError::Database(e.to_string()))?;
            let _ = self.sync_local_models_from_disk(&conn);
            let tok = Self::resolve_hf_token(&conn, vault)?;
            let locals = self.list_local_models_raw(&conn)?;
            (tok, locals)
        };

        let filter_tag = match query.format.as_str() {
            "mlx" if supported.formats.iter().any(|f| f == "mlx") => "mlx",
            _ => "gguf",
        };
        let sort_param = match query.sort.as_str() {
            "newest" => "createdAt",
            "trending" => "trendingScore",
            "downloads" => "downloads",
            "likes" => "likes",
            "updated" | "latest" => "lastModified",
            _ => "lastModified",
        };
        let fetch_limit = query.limit.unwrap_or(36).clamp(10, 60);
        let selected_caps: HashSet<String> = query.capabilities.iter().cloned().collect();
        let plans = build_hf_search_plans(&selected_caps);
        let per_plan_limit = if plans.len() > 1 {
            (fetch_limit / plans.len()).clamp(12, 30)
        } else {
            fetch_limit
        };

        let mut seen_ids: HashSet<String> = HashSet::new();
        let mut raw_items: Vec<RawHfModelItem> = Vec::new();
        for (pipeline_tag, extra_tag) in plans {
            let batch = self.client.search_models(
                &query.search,
                filter_tag,
                pipeline_tag,
                extra_tag,
                sort_param,
                per_plan_limit,
                token.as_deref().map(String::as_str),
            )?;
            for item in batch {
                if seen_ids.insert(item.id.clone()) {
                    raw_items.push(item);
                }
            }
        }

        let mut local_by_repo: HashMap<String, (bool, u64)> = HashMap::new();
        for lm in &local_models {
            let entry = local_by_repo.entry(lm.repo_id.clone()).or_insert((false, 0));
            entry.0 |= lm.is_pinned;
            entry.1 = entry.1.saturating_add(lm.size_bytes);
        }

        let mut results: Vec<HfModelSummary> = raw_items
            .into_iter()
            .filter_map(|item| {
                let (author, repo_name) = match item.id.split_once('/') {
                    Some((a, n)) => (a.to_string(), n.to_string()),
                    None => (
                        item.author.clone().unwrap_or_else(|| "community".to_string()),
                        item.id.clone(),
                    ),
                };
                let capabilities =
                    infer_capabilities(&item.id, item.pipeline_tag.as_deref(), &item.tags);
                let params_billions = infer_params_billions(&item);
                let context_length = infer_context_length(&item);

                if !matches_capability_filter(&capabilities, &selected_caps) {
                    return None;
                }
                if query.min_params_b.is_some() || query.max_params_b.is_some() {
                    let p = params_billions?;
                    if let Some(min_p) = query.min_params_b {
                        if p < min_p {
                            return None;
                        }
                    }
                    if let Some(max_p) = query.max_params_b {
                        if p > max_p {
                            return None;
                        }
                    }
                }
                if query.min_context_k.is_some() || query.max_context_k.is_some() {
                    let ctx = context_length?;
                    let ctx_k = f64::from(ctx) / 1024.0;
                    if let Some(min_c) = query.min_context_k {
                        if ctx_k < min_c {
                            return None;
                        }
                    }
                    if let Some(max_c) = query.max_context_k {
                        if ctx_k > max_c {
                            return None;
                        }
                    }
                }

                let mut formats = vec![filter_tag.to_string()];
                if supported.formats.iter().any(|f| f == "mlx")
                    && item.tags.iter().any(|t| t.eq_ignore_ascii_case("mlx"))
                    && !formats.iter().any(|f| f == "mlx")
                {
                    formats.push("mlx".to_string());
                }

                let local_info = local_by_repo.get(&item.id);
                let verified_author = VERIFIED_AUTHORS
                    .iter()
                    .any(|v| v.eq_ignore_ascii_case(&author));

                Some(HfModelSummary {
                    id: item.id.clone(),
                    repo_name,
                    author,
                    verified_author,
                    pipeline_tag: item.pipeline_tag.clone().or_else(|| {
                        item.card_data
                            .as_ref()
                            .and_then(|c| c.pipeline_tag.clone())
                    }),
                    capabilities,
                    formats,
                    base_model: extract_base_model(&item),
                    likes: item.likes,
                    downloads: item.downloads,
                    last_modified: item.last_modified.clone(),
                    created_at: item.created_at.clone(),
                    params_billions,
                    context_length,
                    license: extract_license(&item),
                    is_gated: is_gated_value(item.gated.as_ref()),
                    is_private: item.private,
                    on_device: local_info.is_some(),
                    is_pinned: local_info.is_some_and(|(pinned, _)| *pinned),
                    local_size_bytes: local_info.map(|(_, size)| *size),
                })
            })
            .collect();

        match query.sort.as_str() {
            "downloads" => results.sort_by_key(|b| std::cmp::Reverse(b.downloads)),
            "likes" => results.sort_by_key(|b| std::cmp::Reverse(b.likes)),
            "newest" => results.sort_by(|a, b| b.created_at.cmp(&a.created_at)),
            "updated" => results.sort_by(|a, b| b.last_modified.cmp(&a.last_modified)),
            _ if query.format == "recommended" => {
                results.sort_by(|a, b| {
                    b.verified_author
                        .cmp(&a.verified_author)
                        .then(b.likes.cmp(&a.likes))
                });
            }
            _ => {}
        }

        Ok(results)
    }

    pub fn get_model_detail_shared(
        &self,
        db_conn: &Mutex<Connection>,
        vault: &CredentialVault,
        telemetry: &HardwareTelemetry,
        vram_limit_gb: Option<f64>,
        repo_id: &str,
    ) -> Result<HfModelDetail, HfHubError> {
        validate_repo_id(repo_id)?;
        let (token, local_for_repo) = {
            let conn = db_conn
                .lock()
                .map_err(|e| HfHubError::Database(e.to_string()))?;
            let _ = self.sync_local_models_from_disk(&conn);
            let tok = Self::resolve_hf_token(&conn, vault)?;
            let locals = self.list_local_models_raw(&conn)?;
            let matching: Vec<LocalModelRecord> = locals
                .into_iter()
                .filter(|m| m.repo_id.eq_ignore_ascii_case(repo_id))
                .collect();
            (tok, matching)
        };

        let token_str = token.as_deref().map(String::as_str);
        let item = self.client.get_model_info(repo_id, token_str)?;
        let tree = self.client.list_repo_tree(repo_id, token_str)?;
        let readme_markdown = self.client.fetch_readme(repo_id, token_str).unwrap_or_default();

        let (author, repo_name) = match item.id.split_once('/') {
            Some((a, n)) => (a.to_string(), n.to_string()),
            None => (
                item.author.clone().unwrap_or_else(|| "community".to_string()),
                item.id.clone(),
            ),
        };
        let params_billions = infer_params_billions(&item);
        let context_length = infer_context_length(&item);
        let capabilities = infer_capabilities(&item.id, item.pipeline_tag.as_deref(), &item.tags);

        let mut local_by_quant: HashMap<String, String> = HashMap::new();
        let mut total_local_size: u64 = 0;
        let mut is_pinned = false;
        for lm in &local_for_repo {
            local_by_quant.insert(lm.quant_tag.clone(), lm.local_path.clone());
            total_local_size = total_local_size.saturating_add(lm.size_bytes);
            is_pinned |= lm.is_pinned;
        }

        let quantizations = parse_quantizations_from_tree(
            &tree,
            params_billions,
            context_length.unwrap_or(8192),
            telemetry,
            vram_limit_gb,
            &local_by_quant,
        );

        let default_quant_id = quantizations
            .iter()
            .find(|q| q.on_device)
            .or_else(|| quantizations.iter().find(|q| q.fit_status == "fits_vram"))
            .or_else(|| quantizations.first())
            .map(|q| q.id.clone());

        let verified_author = VERIFIED_AUTHORS
            .iter()
            .any(|v| v.eq_ignore_ascii_case(&author));

        let summary = HfModelSummary {
            id: item.id.clone(),
            repo_name,
            author,
            verified_author,
            pipeline_tag: item.pipeline_tag.clone().or_else(|| {
                item.card_data
                    .as_ref()
                    .and_then(|c| c.pipeline_tag.clone())
            }),
            capabilities,
            formats: vec!["gguf".to_string()],
            base_model: extract_base_model(&item),
            likes: item.likes,
            downloads: item.downloads,
            last_modified: item.last_modified.clone(),
            created_at: item.created_at.clone(),
            params_billions,
            context_length,
            license: extract_license(&item),
            is_gated: is_gated_value(item.gated.as_ref()),
            is_private: item.private,
            on_device: !local_for_repo.is_empty(),
            is_pinned,
            local_size_bytes: if local_for_repo.is_empty() {
                None
            } else {
                Some(total_local_size)
            },
        };

        Ok(HfModelDetail {
            summary,
            quantizations,
            readme_markdown,
            default_quant_id,
        })
    }

    // -------------------------------------------------------------------------
    // Resumable Multi-Part Concurrent Downloader with SHA-256 Verification
    // -------------------------------------------------------------------------

    fn update_job_progress(&self, download_id: &str, update: impl FnOnce(&mut HfDownloadProgress)) {
        if let Ok(mut list) = self.downloads.lock() {
            if let Some(entry) = list
                .iter_mut()
                .find(|e| e.progress.download_id.as_deref() == Some(download_id))
            {
                update(&mut entry.progress);
            }
        }
    }

    pub fn list_downloads(&self) -> Vec<HfDownloadProgress> {
        self.downloads
            .lock()
            .map(|list| list.iter().map(|e| e.progress.clone()).collect())
            .unwrap_or_default()
    }

    pub fn get_download_progress(&self) -> HfDownloadProgress {
        self.downloads
            .lock()
            .ok()
            .and_then(|list| {
                list.iter()
                    .rev()
                    .find(|e| {
                        matches!(
                            e.progress.status.as_str(),
                            "downloading" | "verifying" | "paused"
                        )
                    })
                    .or_else(|| list.last())
                    .map(|e| e.progress.clone())
            })
            .unwrap_or_default()
    }

    pub fn pause_download(&self, download_id: Option<&str>) -> HfDownloadProgress {
        if let Ok(list) = self.downloads.lock() {
            let target = match download_id {
                Some(id) => list
                    .iter()
                    .find(|e| e.progress.download_id.as_deref() == Some(id)),
                None => list.iter().rev().find(|e| {
                    matches!(e.progress.status.as_str(), "downloading" | "verifying")
                }),
            };
            if let Some(entry) = target {
                entry.control.store(CTRL_PAUSE, Ordering::SeqCst);
                return entry.progress.clone();
            }
        }
        self.get_download_progress()
    }

    pub fn cancel_download(&self, download_id: Option<&str>) -> HfDownloadProgress {
        if let Ok(mut list) = self.downloads.lock() {
            let target = match download_id {
                Some(id) => list
                    .iter_mut()
                    .find(|e| e.progress.download_id.as_deref() == Some(id)),
                None => list.iter_mut().rev().find(|e| {
                    matches!(
                        e.progress.status.as_str(),
                        "downloading" | "verifying" | "paused"
                    )
                }),
            };
            if let Some(entry) = target {
                entry.control.store(CTRL_CANCEL, Ordering::SeqCst);
                if entry.progress.status == "paused" {
                    entry.progress.status = "cancelled".to_string();
                    entry.progress.speed_bytes_per_sec = None;
                }
                return entry.progress.clone();
            }
        }
        self.get_download_progress()
    }

    pub fn start_download_shared(
        self: &Arc<Self>,
        db_conn: Arc<Mutex<Connection>>,
        vault: Arc<CredentialVault>,
        telemetry: HardwareTelemetry,
        vram_limit_gb: Option<f64>,
        repo_id: String,
        quant_id: String,
    ) -> Result<HfDownloadProgress, HfHubError> {
        validate_repo_id(&repo_id)?;
        let settings = {
            let conn = db_conn
                .lock()
                .map_err(|e| HfHubError::Database(e.to_string()))?;
            self.get_download_settings(&conn)?
        };

        let download_id = Uuid::new_v4().to_string();
        let control = Arc::new(AtomicU8::new(CTRL_RUNNING));

        let initial = HfDownloadProgress {
            download_id: Some(download_id.clone()),
            repo_id: Some(repo_id.clone()),
            quant_id: Some(quant_id.clone()),
            filename: None,
            transport_used: settings.transport.clone(),
            status: "downloading".to_string(),
            current_part: 1,
            total_parts: 1,
            downloaded_bytes: 0,
            total_bytes: None,
            speed_bytes_per_sec: None,
            percent: 0.0,
            sha256_verified: false,
            local_path: None,
            error: None,
        };

        {
            let mut list = self
                .downloads
                .lock()
                .map_err(|e| HfHubError::Download(e.to_string()))?;
            if let Some(existing) = list.iter().find(|e| {
                e.progress
                    .repo_id
                    .as_deref()
                    .is_some_and(|r| r.eq_ignore_ascii_case(&repo_id))
                    && e.progress
                        .quant_id
                        .as_deref()
                        .is_some_and(|q| q.eq_ignore_ascii_case(&quant_id))
                    && matches!(e.progress.status.as_str(), "downloading" | "verifying")
            }) {
                return Ok(existing.progress.clone());
            }
            // Replace any previous finished/paused/cancelled/errored entry for the same model+quant
            list.retain(|e| {
                !(e.progress
                    .repo_id
                    .as_deref()
                    .is_some_and(|r| r.eq_ignore_ascii_case(&repo_id))
                    && e.progress
                        .quant_id
                        .as_deref()
                        .is_some_and(|q| q.eq_ignore_ascii_case(&quant_id)))
            });
            list.push(DownloadJobEntry {
                progress: initial.clone(),
                control: Arc::clone(&control),
            });
        }

        let manager = Arc::clone(self);
        let thread_download_id = download_id.clone();
        std::thread::spawn(move || {
            let res = manager.run_download_job(
                &db_conn,
                &vault,
                &telemetry,
                vram_limit_gb,
                &thread_download_id,
                &control,
                &repo_id,
                &quant_id,
                &settings,
            );
            if let Err(err) = res {
                let is_user_stop = matches!(
                    &err,
                    HfHubError::Download(msg) if msg == "paused" || msg == "cancelled"
                );
                if !is_user_stop {
                    manager.update_job_progress(&thread_download_id, |p| {
                        p.status = "error".to_string();
                        p.speed_bytes_per_sec = None;
                        p.error = Some(err.to_string());
                    });
                }
            }
        });

        Ok(initial)
    }

    #[allow(clippy::too_many_arguments)]
    fn run_download_job(
        &self,
        db_conn: &Mutex<Connection>,
        vault: &CredentialVault,
        telemetry: &HardwareTelemetry,
        vram_limit_gb: Option<f64>,
        download_id: &str,
        control: &Arc<AtomicU8>,
        repo_id: &str,
        quant_id: &str,
        settings: &HfDownloadSettings,
    ) -> Result<LocalModelRecord, HfHubError> {
        // Ensure a tracking entry exists (supports direct invocation in unit tests)
        if let Ok(mut list) = self.downloads.lock() {
            if !list
                .iter()
                .any(|e| e.progress.download_id.as_deref() == Some(download_id))
            {
                list.push(DownloadJobEntry {
                    progress: HfDownloadProgress {
                        download_id: Some(download_id.to_string()),
                        repo_id: Some(repo_id.to_string()),
                        quant_id: Some(quant_id.to_string()),
                        filename: None,
                        transport_used: settings.transport.clone(),
                        status: "downloading".to_string(),
                        current_part: 1,
                        total_parts: 1,
                        downloaded_bytes: 0,
                        total_bytes: None,
                        speed_bytes_per_sec: None,
                        percent: 0.0,
                        sha256_verified: false,
                        local_path: None,
                        error: None,
                    },
                    control: Arc::clone(control),
                });
            }
        }
        let detail = self.get_model_detail_shared(
            db_conn,
            vault,
            telemetry,
            vram_limit_gb,
            repo_id,
        )?;
        let quant = detail
            .quantizations
            .iter()
            .find(|q| q.id.eq_ignore_ascii_case(quant_id))
            .cloned()
            .ok_or_else(|| {
                HfHubError::NotFound(format!("quantization '{quant_id}' not found in {repo_id}"))
            })?;

        let token = {
            let conn = db_conn
                .lock()
                .map_err(|e| HfHubError::Database(e.to_string()))?;
            Self::resolve_hf_token(&conn, vault)?
        };
        let token_str = token.as_deref().map(String::as_str);

        let tree = self.client.list_repo_tree(repo_id, token_str)?;
        let mut lfs_sha_by_file: HashMap<String, String> = HashMap::new();
        let mut size_by_file: HashMap<String, u64> = HashMap::new();
        for entry in &tree {
            if let Some(sha) = entry.lfs.as_ref().and_then(|l| l.oid.clone()) {
                lfs_sha_by_file.insert(entry.path.clone(), sha);
            }
            if let Some(sz) = entry.lfs.as_ref().and_then(|l| l.size).or(entry.size) {
                size_by_file.insert(entry.path.clone(), sz);
            }
        }

        let raw_info = self.client.get_model_info(repo_id, token_str).ok();
        let commit_sha = raw_info
            .as_ref()
            .and_then(|i| i.sha.as_deref())
            .map(str::trim)
            .filter(|s| {
                !s.is_empty()
                    && s.len() <= 64
                    && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            })
            .unwrap_or("main")
            .to_string();

        // Save in official Hugging Face Hub cache layout:
        // <models_dir>/models--<author>--<repoName>/refs/main
        // <models_dir>/models--<author>--<repoName>/snapshots/<commit_sha>/<rel_filename>
        let safe_repo_folder = format!("models--{}", repo_id.replace('/', "--"));
        let models_root = PathBuf::from(&settings.models_dir);
        let repo_cache_dir = models_root.join(&safe_repo_folder);
        let refs_dir = repo_cache_dir.join("refs");
        let dest_dir = repo_cache_dir.join("snapshots").join(&commit_sha);
        fs::create_dir_all(&refs_dir)?;
        fs::create_dir_all(&dest_dir)?;
        let _ = fs::write(refs_dir.join("main"), format!("{commit_sha}\n"));
        let cache_tag = models_root.join("CACHEDIR.TAG");
        if !cache_tag.exists() {
            let _ = fs::write(
                &cache_tag,
                "Signature: 8a477f597d28d172789f06886806bc55\n# Created by MyAgent Hugging Face cache manager.\n",
            );
        }

        let mut all_files = quant.part_filenames.clone();
        let has_mmproj = quant.mmproj_filename.is_some();
        if let Some(ref mm) = quant.mmproj_filename {
            all_files.push(mm.clone());
        }

        let total_parts = all_files.len() as u32;
        let combined_total_bytes: u64 = all_files
            .iter()
            .map(|f| size_by_file.get(f).copied().unwrap_or(0))
            .sum();

        self.update_job_progress(download_id, |p| {
            p.total_parts = total_parts;
            if combined_total_bytes > 0 {
                p.total_bytes = Some(combined_total_bytes);
            }
            p.filename = all_files.first().and_then(|f| {
                Path::new(f)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(ToString::to_string)
            });
        });

        {
            let conn = db_conn
                .lock()
                .map_err(|e| HfHubError::Database(e.to_string()))?;
            let parts_json = serde_json::to_string(&all_files).unwrap_or_else(|_| "[]".to_string());
            let _ = conn.execute(
                "INSERT INTO hf_download_tasks (
                    id, repo_id, quant_id, filename, part_filenames_json, current_part,
                    downloaded_bytes, total_bytes, transport, status
                 ) VALUES (?1, ?2, ?3, ?4, ?5, 1, 0, ?6, ?7, 'downloading')
                 ON CONFLICT(id) DO UPDATE SET status = 'downloading', updated_at = datetime('now')",
                rusqlite::params![
                    download_id,
                    repo_id,
                    &quant.quant_tag,
                    &quant.filename,
                    parts_json,
                    combined_total_bytes as i64,
                    &settings.transport
                ],
            );
        }

        let mut completed_before_bytes: u64 = 0;
        let mut final_part_paths: Vec<String> = Vec::new();
        let mut final_mmproj_path: Option<String> = None;
        let mut primary_sha256: Option<String> = None;
        let mut verified_all = true;

        for (idx, rel_filename) in all_files.iter().enumerate() {
            validate_relative_filename(rel_filename)?;
            let leaf_name = Path::new(rel_filename)
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| HfHubError::InvalidInput(rel_filename.clone()))?;
            // Preserve exact HF repository relative path inside snapshots/<sha>/ (e.g. UD-Q4_K_M/model-00001-of-00002.gguf)
            let mut final_path = dest_dir.clone();
            for comp in rel_filename.split('/') {
                if !comp.is_empty() {
                    final_path.push(comp);
                }
            }
            if let Some(parent) = final_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let part_path = PathBuf::from(format!("{}.part", final_path.display()));
            let expected_sha = lfs_sha_by_file.get(rel_filename).cloned();

            let is_mmproj_file = has_mmproj && idx == all_files.len() - 1;

            // Already finalized on disk? Verify and skip re-downloading!
            if final_path.exists() {
                let actual_sha = compute_file_sha256(&final_path)?;
                if expected_sha
                    .as_deref()
                    .is_none_or(|exp| exp.eq_ignore_ascii_case(&actual_sha))
                {
                    let file_len = fs::metadata(&final_path).map(|m| m.len()).unwrap_or(0);
                    completed_before_bytes = completed_before_bytes.saturating_add(file_len);
                    if is_mmproj_file {
                        final_mmproj_path = Some(final_path.display().to_string());
                    } else {
                        if primary_sha256.is_none() {
                            primary_sha256 = Some(actual_sha);
                        }
                        final_part_paths.push(final_path.display().to_string());
                    }
                    continue;
                }
                let _ = fs::remove_file(&final_path);
            }

            let part_num = (idx + 1) as u32;
            let downloads_arc = Arc::clone(&self.downloads);
            let download_id_owned = download_id.to_string();
            let filename_owned = leaf_name.to_string();
            let base_done = completed_before_bytes;
            let total_opt = if combined_total_bytes > 0 {
                Some(combined_total_bytes)
            } else {
                None
            };

            self.update_job_progress(download_id, |p| {
                p.status = "downloading".to_string();
                p.filename = Some(filename_owned.clone());
                p.current_part = part_num;
                p.total_parts = total_parts;
            });

            let outcome = self.client.download_file_resumable(
                repo_id,
                rel_filename,
                &part_path,
                &settings.transport,
                token_str,
                control,
                &|part_done, part_total, speed| {
                    let agg_done = base_done.saturating_add(part_done);
                    let agg_total = total_opt.or_else(|| part_total.map(|t| base_done + t));
                    let pct = agg_total
                        .filter(|t| *t > 0)
                        .map(|t| ((agg_done as f64 / t as f64) * 100.0).clamp(0.0, 99.5))
                        .unwrap_or(0.0);
                    if let Ok(mut list) = downloads_arc.lock() {
                        if let Some(entry) = list
                            .iter_mut()
                            .find(|e| e.progress.download_id.as_deref() == Some(&download_id_owned))
                        {
                            entry.progress.status = "downloading".to_string();
                            entry.progress.filename = Some(filename_owned.clone());
                            entry.progress.current_part = part_num;
                            entry.progress.total_parts = total_parts;
                            entry.progress.downloaded_bytes = agg_done;
                            entry.progress.total_bytes = agg_total;
                            entry.progress.speed_bytes_per_sec = speed;
                            entry.progress.percent = (pct * 10.0).round() / 10.0;
                        }
                    }
                },
            )?;

            match outcome {
                DownloadOutcome::Paused { downloaded_bytes } => {
                    let agg_done = completed_before_bytes.saturating_add(downloaded_bytes);
                    self.update_job_progress(download_id, |p| {
                        p.status = "paused".to_string();
                        p.downloaded_bytes = agg_done;
                        p.speed_bytes_per_sec = None;
                    });
                    if let Ok(conn) = db_conn.lock() {
                        let _ = conn.execute(
                            "UPDATE hf_download_tasks SET status = 'paused', current_part = ?1, downloaded_bytes = ?2, updated_at = datetime('now') WHERE id = ?3",
                            rusqlite::params![part_num as i64, agg_done as i64, download_id],
                        );
                    }
                    return Err(HfHubError::Download("paused".to_string()));
                }
                DownloadOutcome::Cancelled => {
                    self.update_job_progress(download_id, |p| {
                        p.status = "cancelled".to_string();
                        p.speed_bytes_per_sec = None;
                    });
                    if let Ok(conn) = db_conn.lock() {
                        let _ = conn.execute(
                            "UPDATE hf_download_tasks SET status = 'cancelled', updated_at = datetime('now') WHERE id = ?1",
                            [download_id],
                        );
                    }
                    return Err(HfHubError::Download("cancelled".to_string()));
                }
                DownloadOutcome::Completed {
                    sha256,
                    total_bytes,
                } => {
                    self.update_job_progress(download_id, |p| {
                        p.status = "verifying".to_string();
                        p.speed_bytes_per_sec = None;
                    });
                    if let Some(ref exp) = expected_sha {
                        if !exp.eq_ignore_ascii_case(&sha256) {
                            let _ = fs::remove_file(&part_path);
                            return Err(HfHubError::VerificationFailed(format!(
                                "SHA-256 mismatch for {leaf_name}: expected {exp}, got {sha256}"
                            )));
                        }
                    } else {
                        verified_all = false;
                    }

                    if final_path.exists() {
                        let _ = fs::remove_file(&final_path);
                    }
                    fs::rename(&part_path, &final_path)?;
                    completed_before_bytes = completed_before_bytes.saturating_add(total_bytes);

                    if is_mmproj_file {
                        final_mmproj_path = Some(final_path.display().to_string());
                    } else {
                        if primary_sha256.is_none() {
                            primary_sha256 = Some(sha256);
                        }
                        final_part_paths.push(final_path.display().to_string());
                    }
                }
            }
        }

        let primary_path = final_part_paths.first().cloned().ok_or_else(|| {
            HfHubError::Download("no GGUF files were downloaded".to_string())
        })?;

        let record = {
            let mut conn = db_conn
                .lock()
                .map_err(|e| HfHubError::Database(e.to_string()))?;
            let rec = self.register_local_model_record(
                &mut conn,
                &detail.summary,
                &quant.quant_tag,
                &quant.format,
                &primary_path,
                &final_part_paths,
                final_mmproj_path.as_deref(),
                completed_before_bytes,
                primary_sha256.as_deref(),
            )?;
            let _ = conn.execute(
                "UPDATE hf_download_tasks SET status = 'completed', downloaded_bytes = ?1, local_path = ?2, sha256 = ?3, updated_at = datetime('now') WHERE id = ?4",
                rusqlite::params![
                    completed_before_bytes as i64,
                    &primary_path,
                    &primary_sha256,
                    download_id
                ],
            );
            rec
        };

        self.update_job_progress(download_id, |p| {
            p.status = "completed".to_string();
            p.percent = 100.0;
            p.downloaded_bytes = completed_before_bytes;
            p.total_bytes = Some(completed_before_bytes);
            p.speed_bytes_per_sec = None;
            p.sha256_verified = verified_all;
            p.local_path = Some(primary_path);
            p.error = None;
        });

        Ok(record)
    }

    // -------------------------------------------------------------------------
    // Local On-Device Model Registry (Pin, Import, Reveal in Explorer, Delete)
    // -------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn register_local_model_record(
        &self,
        conn: &mut Connection,
        summary: &HfModelSummary,
        quant_tag: &str,
        format: &str,
        local_path: &str,
        part_paths: &[String],
        mmproj_path: Option<&str>,
        size_bytes: u64,
        sha256: Option<&str>,
    ) -> Result<LocalModelRecord, HfHubError> {
        let id = Uuid::new_v4().to_string();
        let caps_json =
            serde_json::to_string(&summary.capabilities).unwrap_or_else(|_| "[\"text\"]".to_string());
        let parts_json = serde_json::to_string(part_paths).unwrap_or_else(|_| "[]".to_string());

        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO local_models (
                id, repo_id, repo_name, author, verified_author, quant_tag, format,
                pipeline_tag, capabilities_json, params_billions, context_length, license,
                base_model, local_path, part_paths_json, mmproj_path, size_bytes, sha256, is_pinned
             ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7,
                ?8, ?9, ?10, ?11, ?12,
                ?13, ?14, ?15, ?16, ?17, ?18, 0
             )
             ON CONFLICT(local_path) DO UPDATE SET
                repo_id = excluded.repo_id,
                repo_name = excluded.repo_name,
                author = excluded.author,
                verified_author = excluded.verified_author,
                quant_tag = excluded.quant_tag,
                pipeline_tag = excluded.pipeline_tag,
                capabilities_json = excluded.capabilities_json,
                params_billions = excluded.params_billions,
                context_length = excluded.context_length,
                license = excluded.license,
                base_model = excluded.base_model,
                part_paths_json = excluded.part_paths_json,
                mmproj_path = excluded.mmproj_path,
                size_bytes = excluded.size_bytes,
                sha256 = excluded.sha256,
                updated_at = datetime('now')",
            rusqlite::params![
                &id,
                &summary.id,
                &summary.repo_name,
                &summary.author,
                i64::from(summary.verified_author),
                quant_tag,
                format,
                &summary.pipeline_tag,
                caps_json,
                summary.params_billions,
                summary.context_length.map(i64::from),
                &summary.license,
                &summary.base_model,
                local_path,
                parts_json,
                mmproj_path,
                size_bytes as i64,
                sha256
            ],
        )?;
        db::record_audit_log(
            &tx,
            "user",
            "hf.model.register",
            Some(&summary.id),
            "ok",
            Some(&format!("quant={quant_tag};bytes={size_bytes}")),
        )?;
        tx.commit()?;

        load_local_model_by_path(conn, local_path)?
            .ok_or_else(|| HfHubError::NotFound(local_path.to_string()))
    }

    pub fn import_local_gguf(
        &self,
        conn: &mut Connection,
        file_path: &str,
    ) -> Result<LocalModelRecord, HfHubError> {
        let trimmed = file_path.trim();
        let path = PathBuf::from(trimmed);
        if !path.exists() || !path.is_file() {
            return Err(HfHubError::NotFound(format!(
                "GGUF file does not exist: {trimmed}"
            )));
        }
        let lower = trimmed.to_lowercase();
        if !lower.ends_with(".gguf") {
            return Err(HfHubError::InvalidInput(
                "Only .gguf model files can be imported".to_string(),
            ));
        }

        let canonical = fs::canonicalize(&path).unwrap_or(path);
        let size_bytes = fs::metadata(&canonical)?.len();
        let file_name = canonical
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("local-model.gguf")
            .to_string();
        let quant_tag = extract_quant_tag(&file_name);
        let stem = file_name
            .strip_suffix(".gguf")
            .or_else(|| file_name.strip_suffix(".GGUF"))
            .unwrap_or(&file_name)
            .to_string();

        let pseudo_item = RawHfModelItem {
            id: format!("local/{stem}"),
            sha: None,
            author: Some("local".to_string()),
            pipeline_tag: Some("text-generation".to_string()),
            tags: vec!["gguf".to_string()],
            likes: 0,
            downloads: 0,
            last_modified: None,
            created_at: None,
            gated: None,
            private: false,
            card_data: None,
            gguf: None,
            safetensors: None,
        };
        let summary = HfModelSummary {
            id: format!("local/{stem}"),
            repo_name: stem.clone(),
            author: "local".to_string(),
            verified_author: false,
            pipeline_tag: Some("text-generation".to_string()),
            capabilities: infer_capabilities(&stem, Some("text-generation"), &[]),
            formats: vec!["gguf".to_string()],
            base_model: None,
            likes: 0,
            downloads: 0,
            last_modified: None,
            created_at: None,
            params_billions: infer_params_billions(&pseudo_item),
            context_length: infer_context_length(&pseudo_item),
            license: None,
            is_gated: false,
            is_private: false,
            on_device: true,
            is_pinned: false,
            local_size_bytes: Some(size_bytes),
        };
        let local_path_str = canonical.display().to_string();

        self.register_local_model_record(
            conn,
            &summary,
            &quant_tag,
            "gguf",
            &local_path_str,
            std::slice::from_ref(&local_path_str),
            None,
            size_bytes,
            None,
        )
    }

    pub fn list_local_models(&self, conn: &Connection) -> Result<Vec<LocalModelRecord>, HfHubError> {
        let _ = self.sync_local_models_from_disk(conn);
        self.list_local_models_raw(conn)
    }

    fn list_local_models_raw(&self, conn: &Connection) -> Result<Vec<LocalModelRecord>, HfHubError> {
        let mut stmt = conn.prepare(
            "SELECT id, repo_id, repo_name, author, verified_author, quant_tag, format,
                    pipeline_tag, capabilities_json, params_billions, context_length, license,
                    base_model, local_path, part_paths_json, mmproj_path, size_bytes, sha256,
                    is_pinned, created_at, updated_at
             FROM local_models
             ORDER BY is_pinned DESC, updated_at DESC, repo_name ASC",
        )?;
        let rows = stmt.query_map([], map_local_model_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Scans `settings.models_dir` for official Hugging Face Hub cache repositories
    /// (`models--<author>--<repo>/refs/main` + `snapshots/<sha>/**/*.gguf`), legacy
    /// `<author>--<repo>/*.gguf` folders, and loose `.gguf` files, upserting them into
    /// `local_models` (preserving `is_pinned`) and pruning entries whose files no longer exist.
    pub fn sync_local_models_from_disk(&self, conn: &Connection) -> Result<usize, HfHubError> {
        let settings = self.get_download_settings(conn)?;
        let root = PathBuf::from(&settings.models_dir);
        let mut discovered_paths: HashSet<String> = HashSet::new();
        let mut upserted_count = 0_usize;

        if root.is_dir() {
            let entries = fs::read_dir(&root)?;
            for entry in entries.flatten() {
                let entry_path = entry.path();
                let Ok(file_name_os) = entry.file_name().into_string() else {
                    continue;
                };

                if entry_path.is_dir() {
                    if let Some((author, repo_name, scan_root)) =
                        resolve_repo_scan_root(&entry_path, &file_name_os)
                    {
                        let count = self.register_scanned_repo_dir(
                            conn,
                            &author,
                            &repo_name,
                            &scan_root,
                            &mut discovered_paths,
                        )?;
                        upserted_count += count;
                    }
                } else if entry_path.is_file()
                    && file_name_os.to_lowercase().ends_with(".gguf")
                    && !file_name_os.to_lowercase().contains("mmproj")
                {
                    let size_bytes = fs::metadata(&entry_path).map(|m| m.len()).unwrap_or(0);
                    if size_bytes == 0 {
                        continue;
                    }
                    let path_str = normalize_display_path(&entry_path);
                    let stem = file_name_os
                        .strip_suffix(".gguf")
                        .or_else(|| file_name_os.strip_suffix(".GGUF"))
                        .unwrap_or(&file_name_os)
                        .to_string();
                    let quant_tag = extract_quant_tag(&file_name_os);
                    let pseudo = RawHfModelItem {
                        id: format!("local/{stem}"),
                        sha: None,
                        author: Some("local".to_string()),
                        pipeline_tag: Some("text-generation".to_string()),
                        tags: vec!["gguf".to_string()],
                        likes: 0,
                        downloads: 0,
                        last_modified: None,
                        created_at: None,
                        gated: None,
                        private: false,
                        card_data: None,
                        gguf: None,
                        safetensors: None,
                    };
                    let caps = infer_capabilities(&stem, Some("text-generation"), &[]);
                    let params = infer_params_billions(&pseudo);
                    let ctx = infer_context_length(&pseudo);
                    upsert_scanned_local_model(
                        conn,
                        &format!("local/{stem}"),
                        &stem,
                        "local",
                        false,
                        &quant_tag,
                        "gguf",
                        Some("text-generation"),
                        &caps,
                        params,
                        ctx,
                        &path_str,
                        std::slice::from_ref(&path_str),
                        None,
                        size_bytes,
                    )?;
                    discovered_paths.insert(path_str);
                    upserted_count += 1;
                }
            }
        }

        // Remove stale entries whose physical files no longer exist on disk
        let existing = self.list_local_models_raw(conn)?;
        for rec in existing {
            if !discovered_paths.contains(&rec.local_path) && !Path::new(&rec.local_path).exists() {
                let _ = conn.execute("DELETE FROM local_models WHERE id = ?1", [&rec.id]);
            }
        }

        Ok(upserted_count)
    }

    fn register_scanned_repo_dir(
        &self,
        conn: &Connection,
        author: &str,
        repo_name: &str,
        scan_root: &Path,
        discovered_paths: &mut HashSet<String>,
    ) -> Result<usize, HfHubError> {
        let mut gguf_files: Vec<(String, PathBuf, u64)> = Vec::new();
        collect_gguf_files_recursive(scan_root, scan_root, 0, &mut gguf_files);
        if gguf_files.is_empty() {
            return Ok(0);
        }

        let mut mmproj_candidates: Vec<(String, PathBuf)> = Vec::new();
        let mut groups: BTreeMap<String, Vec<(String, PathBuf, u64)>> = BTreeMap::new();

        for (rel, full_path, size) in gguf_files {
            if size == 0 {
                continue;
            }
            let lower = rel.to_lowercase();
            if lower.contains("mmproj") {
                mmproj_candidates.push((rel, full_path));
                continue;
            }
            let key = split_group_key(&rel);
            groups.entry(key).or_default().push((rel, full_path, size));
        }

        if groups.is_empty() {
            return Ok(0);
        }

        mmproj_candidates.sort_by(|a, b| a.0.cmp(&b.0));
        let preferred_mmproj = mmproj_candidates
            .iter()
            .find(|(r, _)| r.to_lowercase().contains("f16") || r.to_lowercase().contains("bf16"))
            .or_else(|| mmproj_candidates.first())
            .map(|(_, p)| normalize_display_path(p));

        let repo_id = format!("{author}/{repo_name}");
        let verified_author = VERIFIED_AUTHORS
            .iter()
            .any(|v| v.eq_ignore_ascii_case(author));
        let pseudo = RawHfModelItem {
            id: repo_id.clone(),
            sha: None,
            author: Some(author.to_string()),
            pipeline_tag: None,
            tags: vec!["gguf".to_string()],
            likes: 0,
            downloads: 0,
            last_modified: None,
            created_at: None,
            gated: None,
            private: false,
            card_data: None,
            gguf: None,
            safetensors: None,
        };
        let mut caps = infer_capabilities(&repo_id, None, &[]);
        if preferred_mmproj.is_some() {
            if !caps.iter().any(|c| c == "vision") {
                caps.push("vision".to_string());
            }
            caps.retain(|c| c != "text");
        }
        let pipeline_tag = if caps.iter().any(|c| c == "image_gen") {
            Some("text-to-image")
        } else if caps.iter().any(|c| c == "video_gen") {
            Some("text-to-video")
        } else if caps.iter().any(|c| c == "embeddings") {
            Some("feature-extraction")
        } else if caps.iter().any(|c| c == "vision") {
            Some("image-text-to-text")
        } else {
            Some("text-generation")
        };
        let params = infer_params_billions(&pseudo);
        let ctx = infer_context_length(&pseudo);

        let mut registered = 0_usize;
        for (_group_key, mut parts) in groups {
            parts.sort_by(|a, b| a.0.cmp(&b.0));
            let Some((first_rel, first_path, _)) = parts.first() else {
                continue;
            };
            let quant_tag = extract_quant_tag(first_rel);
            let total_size: u64 = parts.iter().map(|(_, _, s)| *s).sum();
            let part_paths: Vec<String> = parts
                .iter()
                .map(|(_, p, _)| normalize_display_path(p))
                .collect();
            let primary_path = normalize_display_path(first_path);

            upsert_scanned_local_model(
                conn,
                &repo_id,
                repo_name,
                author,
                verified_author,
                &quant_tag,
                "gguf",
                pipeline_tag,
                &caps,
                params,
                ctx,
                &primary_path,
                &part_paths,
                preferred_mmproj.as_deref(),
                total_size,
            )?;
            discovered_paths.insert(primary_path);
            registered += 1;
        }

        Ok(registered)
    }

    pub fn toggle_pin_local_model(
        &self,
        conn: &Connection,
        id: &str,
        pinned: bool,
    ) -> Result<LocalModelRecord, HfHubError> {
        let existing =
            load_local_model_by_id(conn, id)?.ok_or_else(|| HfHubError::NotFound(id.to_string()))?;
        conn.execute(
            "UPDATE local_models SET is_pinned = ?1, updated_at = datetime('now') WHERE LOWER(repo_id) = LOWER(?2) OR id = ?3",
            rusqlite::params![i64::from(pinned), &existing.repo_id, id],
        )?;
        load_local_model_by_id(conn, id)?.ok_or_else(|| HfHubError::NotFound(id.to_string()))
    }

    pub fn delete_local_model(
        &self,
        conn: &mut Connection,
        id: &str,
        delete_files: bool,
    ) -> Result<(), HfHubError> {
        let record = load_local_model_by_id(conn, id)?
            .ok_or_else(|| HfHubError::NotFound(id.to_string()))?;

        if delete_files {
            let settings = self.get_download_settings(conn)?;
            let managed_root = fs::canonicalize(&settings.models_dir)
                .unwrap_or_else(|_| PathBuf::from(&settings.models_dir));

            let mut files_to_remove = record.part_paths.clone();
            if !files_to_remove.contains(&record.local_path) {
                files_to_remove.push(record.local_path.clone());
            }
            if let Some(ref mm) = record.mmproj_path {
                files_to_remove.push(mm.clone());
            }

            for raw_path in files_to_remove {
                let path = PathBuf::from(&raw_path);
                if !path.exists() && path.symlink_metadata().is_err() {
                    continue;
                }
                // Only delete physical files inside the managed models directory to avoid ever deleting arbitrary user files outside it
                let parent_canon = path
                    .parent()
                    .and_then(|p| fs::canonicalize(p).ok());
                let inside_managed = parent_canon
                    .as_ref()
                    .is_some_and(|p| p.starts_with(&managed_root))
                    || fs::canonicalize(&path)
                        .is_ok_and(|c| c.starts_with(&managed_root));
                if inside_managed {
                    let _ = fs::remove_file(&path);
                    let part = PathBuf::from(format!("{}.part", path.display()));
                    let _ = fs::remove_file(part);
                    // Clean up empty parent quant directory if inside managed_root
                    if let Some(parent) = path.parent() {
                        if let Ok(pc) = fs::canonicalize(parent) {
                            if pc.starts_with(&managed_root) && pc != managed_root {
                                let _ = fs::remove_dir(&pc);
                            }
                        }
                    }
                }
            }
        }

        let tx = conn.transaction()?;
        tx.execute("DELETE FROM local_models WHERE id = ?1", [id])?;
        db::record_audit_log(
            &tx,
            "user",
            "hf.model.delete",
            Some(&record.repo_id),
            "ok",
            Some(&format!("quant={};delete_files={delete_files}", record.quant_tag)),
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn reveal_in_explorer(&self, path: &str) -> Result<(), HfHubError> {
        let target = PathBuf::from(path.trim());
        if !target.exists() {
            return Err(HfHubError::NotFound(format!("path not found: {path}")));
        }

        #[cfg(target_os = "windows")]
        {
            let mut cmd = Command::new("explorer");
            if target.is_file() {
                cmd.arg(format!("/select,{}", target.display()));
            } else {
                cmd.arg(&target);
            }
            cmd.spawn()
                .map_err(|e| HfHubError::Io(format!("failed to open Explorer: {e}")))?;
        }
        #[cfg(target_os = "macos")]
        {
            let mut cmd = Command::new("open");
            if target.is_file() {
                cmd.arg("-R").arg(&target);
            } else {
                cmd.arg(&target);
            }
            cmd.spawn()
                .map_err(|e| HfHubError::Io(format!("failed to open Finder: {e}")))?;
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let open_dir = if target.is_file() {
                target.parent().unwrap_or(&target)
            } else {
                &target
            };
            Command::new("xdg-open")
                .arg(open_dir)
                .spawn()
                .map_err(|e| HfHubError::Io(format!("failed to open file manager: {e}")))?;
        }
        Ok(())
    }

    pub fn open_models_directory(&self, conn: &Connection) -> Result<String, HfHubError> {
        let settings = self.get_download_settings(conn)?;
        let dir = PathBuf::from(&settings.models_dir);
        fs::create_dir_all(&dir)?;
        let dir_str = dir.display().to_string();
        self.reveal_in_explorer(&dir_str)?;
        Ok(dir_str)
    }

    /// Opens the native OS folder-picker dialog (without holding `db_conn`), and if the user
    /// selects a directory, persists it as the active local models directory in SQLite.
    pub fn pick_models_directory_shared(
        &self,
        db_conn: &Mutex<Connection>,
    ) -> Result<Option<HfDownloadSettings>, HfHubError> {
        let current = {
            let conn = db_conn
                .lock()
                .map_err(|e| HfHubError::Database(e.to_string()))?;
            self.get_download_settings(&conn)?
        };

        let mut dialog = rfd::FileDialog::new();
        let start_dir = PathBuf::from(&current.models_dir);
        if start_dir.is_dir() {
            dialog = dialog.set_directory(&start_dir);
        }

        let Some(picked) = dialog.pick_folder() else {
            return Ok(None);
        };

        fs::create_dir_all(&picked)?;
        let canonical = fs::canonicalize(&picked).unwrap_or(picked);
        let new_dir_str = normalize_display_path(&canonical);

        let updated = HfDownloadSettings {
            transport: current.transport,
            models_dir: new_dir_str,
        };

        let conn = db_conn
            .lock()
            .map_err(|e| HfHubError::Database(e.to_string()))?;
        let saved = self.set_download_settings(&conn, &updated)?;
        db::record_audit_log(
            &conn,
            "user",
            "hf.models_dir.update",
            Some(&saved.models_dir),
            "ok",
            None,
        )?;
        Ok(Some(saved))
    }
}

fn normalize_display_path(path: &Path) -> String {
    let raw = path.display().to_string();
    #[cfg(target_os = "windows")]
    {
        if let Some(stripped) = raw.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{stripped}");
        }
        if let Some(stripped) = raw.strip_prefix(r"\\?\") {
            return stripped.to_string();
        }
    }
    raw
}

/// Resolves `(author, repo_name, snapshot_or_repo_dir)` for either:
/// 1) Official HF Hub cache layout: `models--<author>--<repo>/refs/main` -> `snapshots/<sha>`
/// 2) Legacy flat layout: `<author>--<repo>`
fn resolve_repo_scan_root(entry_path: &Path, dir_name: &str) -> Option<(String, String, PathBuf)> {
    if let Some(rest) = dir_name.strip_prefix("models--") {
        let mut parts = rest.splitn(2, "--");
        let author = parts.next()?.trim();
        let repo_name = parts.next()?.trim();
        if author.is_empty() || repo_name.is_empty() {
            return None;
        }
        let snapshots_dir = entry_path.join("snapshots");
        if snapshots_dir.is_dir() {
            // Prefer refs/main commit hash if present
            let ref_main = entry_path.join("refs").join("main");
            if let Ok(hash) = fs::read_to_string(&ref_main) {
                let trimmed = hash.trim();
                if !trimmed.is_empty() && !trimmed.contains("..") {
                    let candidate = snapshots_dir.join(trimmed);
                    if candidate.is_dir() {
                        return Some((author.to_string(), repo_name.to_string(), candidate));
                    }
                }
            }
            // Fallback: pick most recently modified snapshot folder
            let mut snapshot_dirs: Vec<(std::time::SystemTime, PathBuf)> = fs::read_dir(&snapshots_dir)
                .ok()?
                .flatten()
                .filter_map(|e| {
                    let p = e.path();
                    if p.is_dir() {
                        let mtime = fs::metadata(&p)
                            .and_then(|m| m.modified())
                            .unwrap_or(std::time::UNIX_EPOCH);
                        Some((mtime, p))
                    } else {
                        None
                    }
                })
                .collect();
            snapshot_dirs.sort_by_key(|b| std::cmp::Reverse(b.0));
            if let Some((_, latest)) = snapshot_dirs.into_iter().next() {
                return Some((author.to_string(), repo_name.to_string(), latest));
            }
        }
        return Some((author.to_string(), repo_name.to_string(), entry_path.to_path_buf()));
    }

    if let Some((author, repo_name)) = dir_name.split_once("--") {
        let a = author.trim();
        let r = repo_name.trim();
        if !a.is_empty() && !r.is_empty() && !a.starts_with('.') {
            return Some((a.to_string(), r.to_string(), entry_path.to_path_buf()));
        }
    }
    None
}

fn collect_gguf_files_recursive(
    base: &Path,
    current: &Path,
    depth: usize,
    out: &mut Vec<(String, PathBuf, u64)>,
) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = fs::read_dir(current) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        // Follow symlinks via fs::metadata (HF cache snapshots may symlink into blobs/)
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            collect_gguf_files_recursive(base, &path, depth + 1, out);
        } else if meta.is_file() {
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else {
                continue;
            };
            if name_str.to_lowercase().ends_with(".gguf") {
                let rel = path
                    .strip_prefix(base)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((rel, path, meta.len()));
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn upsert_scanned_local_model(
    conn: &Connection,
    repo_id: &str,
    repo_name: &str,
    author: &str,
    verified_author: bool,
    quant_tag: &str,
    format: &str,
    pipeline_tag: Option<&str>,
    capabilities: &[String],
    params_billions: Option<f64>,
    context_length: Option<u32>,
    local_path: &str,
    part_paths: &[String],
    mmproj_path: Option<&str>,
    size_bytes: u64,
) -> Result<(), HfHubError> {
    let id = Uuid::new_v4().to_string();
    let caps_json =
        serde_json::to_string(capabilities).unwrap_or_else(|_| "[\"text\"]".to_string());
    let parts_json = serde_json::to_string(part_paths).unwrap_or_else(|_| "[]".to_string());

    conn.execute(
        "INSERT INTO local_models (
            id, repo_id, repo_name, author, verified_author, quant_tag, format,
            pipeline_tag, capabilities_json, params_billions, context_length, license,
            base_model, local_path, part_paths_json, mmproj_path, size_bytes, sha256, is_pinned
         ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, ?7,
            ?8, ?9, ?10, ?11, NULL,
            NULL, ?12, ?13, ?14, ?15, NULL, 0
         )
         ON CONFLICT(local_path) DO UPDATE SET
            repo_id = excluded.repo_id,
            repo_name = excluded.repo_name,
            author = excluded.author,
            verified_author = excluded.verified_author,
            quant_tag = excluded.quant_tag,
            pipeline_tag = COALESCE(local_models.pipeline_tag, excluded.pipeline_tag),
            capabilities_json = excluded.capabilities_json,
            params_billions = COALESCE(local_models.params_billions, excluded.params_billions),
            context_length = COALESCE(local_models.context_length, excluded.context_length),
            part_paths_json = excluded.part_paths_json,
            mmproj_path = COALESCE(excluded.mmproj_path, local_models.mmproj_path),
            size_bytes = excluded.size_bytes,
            updated_at = datetime('now')",
        rusqlite::params![
            &id,
            repo_id,
            repo_name,
            author,
            i64::from(verified_author),
            quant_tag,
            format,
            pipeline_tag,
            caps_json,
            params_billions,
            context_length.map(i64::from),
            local_path,
            parts_json,
            mmproj_path,
            size_bytes as i64,
        ],
    )?;
    Ok(())
}

fn map_local_model_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<LocalModelRecord> {
    let caps_json: String = row.get(8)?;
    let parts_json: String = row.get(14)?;
    let capabilities: Vec<String> =
        serde_json::from_str(&caps_json).unwrap_or_else(|_| vec!["text".to_string()]);
    let part_paths: Vec<String> = serde_json::from_str(&parts_json).unwrap_or_default();
    Ok(LocalModelRecord {
        id: row.get(0)?,
        repo_id: row.get(1)?,
        repo_name: row.get(2)?,
        author: row.get(3)?,
        verified_author: row.get::<_, i64>(4)? != 0,
        quant_tag: row.get(5)?,
        format: row.get(6)?,
        pipeline_tag: row.get(7)?,
        capabilities,
        params_billions: row.get(9)?,
        context_length: row.get::<_, Option<i64>>(10)?.map(|v| v as u32),
        license: row.get(11)?,
        base_model: row.get(12)?,
        local_path: row.get(13)?,
        part_paths,
        mmproj_path: row.get(15)?,
        size_bytes: row.get::<_, i64>(16)?.max(0) as u64,
        sha256: row.get(17)?,
        is_pinned: row.get::<_, i64>(18)? != 0,
        created_at: row.get(19)?,
        updated_at: row.get(20)?,
    })
}

fn load_local_model_by_id(
    conn: &Connection,
    id: &str,
) -> Result<Option<LocalModelRecord>, HfHubError> {
    conn.query_row(
        "SELECT id, repo_id, repo_name, author, verified_author, quant_tag, format,
                pipeline_tag, capabilities_json, params_billions, context_length, license,
                base_model, local_path, part_paths_json, mmproj_path, size_bytes, sha256,
                is_pinned, created_at, updated_at
         FROM local_models WHERE id = ?1",
        [id],
        map_local_model_row,
    )
    .optional()
    .map_err(Into::into)
}

fn load_local_model_by_path(
    conn: &Connection,
    local_path: &str,
) -> Result<Option<LocalModelRecord>, HfHubError> {
    conn.query_row(
        "SELECT id, repo_id, repo_name, author, verified_author, quant_tag, format,
                pipeline_tag, capabilities_json, params_billions, context_length, license,
                base_model, local_path, part_paths_json, mmproj_path, size_bytes, sha256,
                is_pinned, created_at, updated_at
         FROM local_models WHERE local_path = ?1",
        [local_path],
        map_local_model_row,
    )
    .optional()
    .map_err(Into::into)
}

// -----------------------------------------------------------------------------
// Unit Tests
// -----------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::{GpuTelemetry, HardwareTelemetry};
    use crate::vault::{ConsentVerifier, KeyStore};

    #[derive(Default)]
    struct TestKeyStore {
        keys: Mutex<HashMap<String, [u8; 32]>>,
    }

    impl KeyStore for TestKeyStore {
        fn load_mek(&self, vault_id: &str) -> Result<Option<Zeroizing<[u8; 32]>>, VaultError> {
            Ok(self
                .keys
                .lock()
                .unwrap()
                .get(vault_id)
                .copied()
                .map(Zeroizing::new))
        }
        fn save_mek(&self, vault_id: &str, mek: &[u8; 32]) -> Result<(), VaultError> {
            self.keys.lock().unwrap().insert(vault_id.to_string(), *mek);
            Ok(())
        }
        fn delete_mek(&self, vault_id: &str) -> Result<(), VaultError> {
            self.keys.lock().unwrap().remove(vault_id);
            Ok(())
        }
    }

    struct DummyConsentVerifier;
    impl ConsentVerifier for DummyConsentVerifier {
        fn is_available(&self) -> bool {
            false
        }
        fn verify(&self, _message: &str) -> Result<bool, VaultError> {
            Ok(false)
        }
    }

    struct MockHfClient {
        items: Vec<RawHfModelItem>,
        tree: Vec<RawHfTreeEntry>,
        part_bytes: HashMap<String, Vec<u8>>,
        fail_after_bytes: Mutex<Option<usize>>,
        last_token_seen: Mutex<Option<String>>,
    }

    impl HfApiClient for MockHfClient {
        fn search_models(
            &self,
            _search: &str,
            _filter_tag: &str,
            _pipeline_tag: Option<&str>,
            _extra_tag: Option<&str>,
            _sort_param: &str,
            _limit: usize,
            token: Option<&str>,
        ) -> Result<Vec<RawHfModelItem>, HfHubError> {
            *self.last_token_seen.lock().unwrap() = token.map(ToOwned::to_owned);
            Ok(self.items.clone())
        }

        fn get_model_info(
            &self,
            repo_id: &str,
            token: Option<&str>,
        ) -> Result<RawHfModelItem, HfHubError> {
            *self.last_token_seen.lock().unwrap() = token.map(ToOwned::to_owned);
            self.items
                .iter()
                .find(|i| i.id == repo_id)
                .cloned()
                .ok_or_else(|| HfHubError::NotFound(repo_id.to_string()))
        }

        fn list_repo_tree(
            &self,
            _repo_id: &str,
            _token: Option<&str>,
        ) -> Result<Vec<RawHfTreeEntry>, HfHubError> {
            Ok(self.tree.clone())
        }

        fn fetch_readme(&self, _repo_id: &str, _token: Option<&str>) -> Result<String, HfHubError> {
            Ok("# Test Model\nGreat GGUF model.".to_string())
        }

        fn whoami(&self, token: &str) -> Result<String, HfHubError> {
            if token == "hf_valid_test_token_12345" {
                Ok("rafal_dev".to_string())
            } else {
                Err(HfHubError::Auth("invalid token".to_string()))
            }
        }

        #[allow(clippy::too_many_arguments)]
    fn download_file_resumable(
            &self,
            _repo_id: &str,
            filename: &str,
            dest_part: &Path,
            _transport: &str,
            token: Option<&str>,
            control: &AtomicU8,
            on_progress: HfChunkProgress<'_>,
        ) -> Result<DownloadOutcome, HfHubError> {
            *self.last_token_seen.lock().unwrap() = token.map(ToOwned::to_owned);
            let data = self
                .part_bytes
                .get(filename)
                .ok_or_else(|| HfHubError::NotFound(filename.to_string()))?;

            let existing = fs::metadata(dest_part).map(|m| m.len() as usize).unwrap_or(0);
            let mut file = if existing > 0 {
                let mut f = OpenOptions::new().write(true).open(dest_part)?;
                f.seek(SeekFrom::End(0))?;
                f
            } else {
                File::create(dest_part)?
            };

            let mut fail_once = self.fail_after_bytes.lock().unwrap().take();
            let remaining = &data[existing.min(data.len())..];

            if let Some(limit) = fail_once.take() {
                let chunk = &remaining[..limit.min(remaining.len())];
                file.write_all(chunk)?;
                file.flush()?;
                let done = (existing + chunk.len()) as u64;
                on_progress(done, Some(data.len() as u64), Some(1_000_000.0));
                return Ok(DownloadOutcome::Paused {
                    downloaded_bytes: done,
                });
            }

            if control.load(Ordering::SeqCst) == CTRL_CANCEL {
                drop(file);
                let _ = fs::remove_file(dest_part);
                return Ok(DownloadOutcome::Cancelled);
            }

            file.write_all(remaining)?;
            file.flush()?;
            drop(file);
            on_progress(data.len() as u64, Some(data.len() as u64), Some(2_000_000.0));

            let sha = compute_file_sha256(dest_part)?;
            Ok(DownloadOutcome::Completed {
                sha256: sha,
                total_bytes: data.len() as u64,
            })
        }
    }

    fn mock_telemetry(vram_mb: Option<u64>, ram_mb: u64) -> HardwareTelemetry {
        HardwareTelemetry {
            cpu_usage_percent: 12.0,
            cpu_temperature_celsius: Some(46.0),
            cpu_temperature_source: Some("test".to_string()),
            ram_used_mb: 8192.0,
            ram_total_mb: ram_mb as f64,
            gpus: vram_mb
                .map(|mb| {
                    vec![GpuTelemetry {
                        name: "NVIDIA GeForce RTX 4060".to_string(),
                        utilization_percent: Some(5.0),
                        vram_used_mb: Some(512.0),
                        vram_total_mb: Some(mb as f64),
                        temperature_celsius: Some(48.0),
                        source: "nvidia-smi".to_string(),
                    }]
                })
                .unwrap_or_default(),
            sampled_at_epoch_ms: 0,
        }
    }

    #[test]
    fn platform_formats_exclude_mlx_on_windows_and_linux_and_include_on_apple_silicon() {
        let win = supported_formats_for_platform(
            "windows",
            "x86_64",
            "cuda",
            vec!["cuda".to_string(), "vulkan".to_string(), "cpu".to_string()],
        );
        assert_eq!(win.formats, vec!["gguf"]);
        assert_eq!(win.supported_backends, vec!["cuda", "vulkan", "cpu"]);

        let linux = supported_formats_for_platform(
            "linux",
            "x86_64",
            "vulkan",
            vec!["vulkan".to_string(), "cpu".to_string()],
        );
        assert_eq!(linux.formats, vec!["gguf"]);

        let mac_arm = supported_formats_for_platform(
            "macos",
            "aarch64",
            "metal",
            vec!["metal".to_string(), "cpu".to_string()],
        );
        assert_eq!(mac_arm.formats, vec!["gguf", "mlx"]);

        let mac_intel = supported_formats_for_platform(
            "macos",
            "x86_64",
            "cpu",
            vec!["metal".to_string(), "cpu".to_string()],
        );
        assert_eq!(mac_intel.formats, vec!["gguf"]);
    }

    #[test]
    fn capability_inference_and_filtering_separate_vision_text_only_and_ignore_base_model_tags() {
        // Multimodal vision model with conversational + base_model:thinkingmachines must be vision (NOT text-only, NOT reasoning)
        let vision_caps = infer_capabilities(
            "unsloth/Inkling-2-Mini-GGUF",
            Some("image-text-to-text"),
            &[
                "conversational".to_string(),
                "image-text-to-text".to_string(),
                "base_model:thinkingmachines/Inkling-2-Mini".to_string(),
            ],
        );
        assert!(vision_caps.contains(&"vision".to_string()));
        assert!(!vision_caps.contains(&"text".to_string()));
        assert!(!vision_caps.contains(&"reasoning".to_string()));

        // Plain text-generation model must be text-only (NOT vision)
        let text_caps = infer_capabilities(
            "orcarouter/Qwen4-35B-A3B-abliterated-GGUF",
            Some("text-generation"),
            &["text-generation".to_string(), "conversational".to_string(), "reasoning".to_string()],
        );
        assert!(text_caps.contains(&"text".to_string()));
        assert!(text_caps.contains(&"reasoning".to_string()));
        assert!(!text_caps.contains(&"vision".to_string()));

        let vision_only: HashSet<String> = ["vision".to_string()].into_iter().collect();
        assert!(matches_capability_filter(&vision_caps, &vision_only));
        assert!(!matches_capability_filter(&text_caps, &vision_only));

        let text_only: HashSet<String> = ["text".to_string()].into_iter().collect();
        assert!(matches_capability_filter(&text_caps, &text_only));
        assert!(!matches_capability_filter(&vision_caps, &text_only));

        // Verify server-side HF query plans include pipeline_tag for each modality
        assert_eq!(
            build_hf_search_plans(&vision_only),
            vec![(Some("image-text-to-text"), None)]
        );
        let image_gen_only: HashSet<String> = ["image_gen".to_string()].into_iter().collect();
        assert_eq!(
            build_hf_search_plans(&image_gen_only),
            vec![(Some("text-to-image"), None)]
        );
        let embed_only: HashSet<String> = ["embeddings".to_string()].into_iter().collect();
        assert_eq!(
            build_hf_search_plans(&embed_only),
            vec![(Some("feature-extraction"), None)]
        );
    }

    #[test]
    fn vram_calculator_classifies_fits_partial_cpu_and_too_large() {
        let rtx_8gb = mock_telemetry(Some(8192), 32768);
        let cpu_only_host = mock_telemetry(None, 32768);
        let tiny_host = mock_telemetry(Some(4096), 8192);

        // 4 GiB model fits cleanly in 8 GiB VRAM
        let fits = calculate_vram_estimate(
            &VramEstimateRequest {
                model_size_bytes: 4 * 1024 * 1024 * 1024,
                params_billions: Some(7.0),
                ctx_size: 8192,
                n_gpu_layers: 999,
                kv_cache_type_k: "q8_0".to_string(),
                kv_cache_type_v: "q8_0".to_string(),
                parallel_slots: 1,
                vision_enabled: false,
                vram_budget_pct: 95,
                gpu_memory_mode: "default".to_string(),
            },
            &rtx_8gb,
            None,
        );
        assert_eq!(fits.fit_status, "fits_vram");
        assert!(!fits.exceeds_gpu);

        // 16 GiB model on 8 GiB VRAM + 32 GiB RAM => partial_offload
        let partial = calculate_vram_estimate(
            &VramEstimateRequest {
                model_size_bytes: 16 * 1024 * 1024 * 1024,
                params_billions: Some(27.0),
                ctx_size: 8192,
                n_gpu_layers: 999,
                kv_cache_type_k: "q8_0".to_string(),
                kv_cache_type_v: "q8_0".to_string(),
                parallel_slots: 1,
                vision_enabled: false,
                vram_budget_pct: 95,
                gpu_memory_mode: "default".to_string(),
            },
            &rtx_8gb,
            None,
        );
        assert_eq!(partial.fit_status, "partial_offload");
        assert!(partial.exceeds_gpu);
        assert!(partial.recommended_gpu_layers > 0 && partial.recommended_gpu_layers < 999);

        // CPU-only host => cpu_only
        let cpu = calculate_vram_estimate(
            &VramEstimateRequest {
                model_size_bytes: 5 * 1024 * 1024 * 1024,
                params_billions: Some(8.0),
                ctx_size: 4096,
                n_gpu_layers: 0,
                kv_cache_type_k: "q8_0".to_string(),
                kv_cache_type_v: "q8_0".to_string(),
                parallel_slots: 1,
                vision_enabled: false,
                vram_budget_pct: 95,
                gpu_memory_mode: "cpu_offload".to_string(),
            },
            &cpu_only_host,
            None,
        );
        assert_eq!(cpu.fit_status, "cpu_only");

        // 40 GiB model on 4 GiB VRAM + 8 GiB RAM => too_large
        let too_large = calculate_vram_estimate(
            &VramEstimateRequest {
                model_size_bytes: 40 * 1024 * 1024 * 1024,
                params_billions: Some(70.0),
                ctx_size: 16384,
                n_gpu_layers: 999,
                kv_cache_type_k: "f16".to_string(),
                kv_cache_type_v: "f16".to_string(),
                parallel_slots: 1,
                vision_enabled: true,
                vram_budget_pct: 95,
                gpu_memory_mode: "default".to_string(),
            },
            &tiny_host,
            None,
        );
        assert_eq!(too_large.fit_status, "too_large");
    }

    #[test]
    fn groups_split_gguf_parts_verifies_sha256_supports_range_resume_and_vault_token() {
        let temp_dir = std::env::temp_dir().join(format!("myagent_hf_test_{}", Uuid::new_v4()));
        fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("myagent.db");
        let conn = db::init_database(&db_path).unwrap();
        let vault = Arc::new(
            CredentialVault::initialize_with(
                &conn,
                Box::new(TestKeyStore::default()),
                Box::new(DummyConsentVerifier),
            )
            .unwrap(),
        );
        let scrubber = SecretScrubber::new();

        let part1 = b"GGUF_PART_1_DATA_PAYLOAD_1234567890".to_vec();
        let part2 = b"GGUF_PART_2_DATA_PAYLOAD_ABCDEFGHIJ".to_vec();
        let sha1 = hex::encode(Sha256::digest(&part1));
        let sha2 = hex::encode(Sha256::digest(&part2));

        let mut part_bytes = HashMap::new();
        part_bytes.insert("Qwen3-30B-UD-Q4_K_M-00001-of-00002.gguf".to_string(), part1.clone());
        part_bytes.insert("Qwen3-30B-UD-Q4_K_M-00002-of-00002.gguf".to_string(), part2.clone());

        let mock_client = Arc::new(MockHfClient {
            items: vec![RawHfModelItem {
                id: "unsloth/Qwen3-30B-A3B-GGUF".to_string(),
                sha: Some("85a51187d937d87d799be9a10fa30732ee31432c".to_string()),
                author: Some("unsloth".to_string()),
                pipeline_tag: Some("text-generation".to_string()),
                tags: vec!["gguf".to_string(), "reasoning".to_string(), "license:apache-2.0".to_string()],
                likes: 420,
                downloads: 9001,
                last_modified: Some("2026-12-01T12:00:00Z".to_string()),
                created_at: Some("2026-11-20T12:00:00Z".to_string()),
                gated: Some(serde_json::Value::Bool(true)),
                private: false,
                card_data: None,
                gguf: Some(RawHfGgufMeta {
                    total: Some(30_000_000_000),
                    context_length: Some(131_072),
                }),
                safetensors: None,
            }],
            tree: vec![
                RawHfTreeEntry {
                    entry_type: "file".to_string(),
                    path: "Qwen3-30B-UD-Q4_K_M-00001-of-00002.gguf".to_string(),
                    size: Some(part1.len() as u64),
                    lfs: Some(RawHfLfsInfo {
                        oid: Some(sha1.clone()),
                        size: Some(part1.len() as u64),
                    }),
                },
                RawHfTreeEntry {
                    entry_type: "file".to_string(),
                    path: "Qwen3-30B-UD-Q4_K_M-00002-of-00002.gguf".to_string(),
                    size: Some(part2.len() as u64),
                    lfs: Some(RawHfLfsInfo {
                        oid: Some(sha2.clone()),
                        size: Some(part2.len() as u64),
                    }),
                },
            ],
            part_bytes,
            fail_after_bytes: Mutex::new(Some(10)), // Pause after 10 bytes on first run to test HTTP Range resume!
            last_token_seen: Mutex::new(None),
        });

        let manager = Arc::new(HfHubManager::with_client(&temp_dir, mock_client.clone()));
        let db_conn = Arc::new(Mutex::new(conn));

        // 1. Save & verify HF token in Credential Vault
        {
            let mut guard = db_conn.lock().unwrap();
            let status = manager
                .save_hf_token(&mut guard, &vault, &scrubber, "hf_valid_test_token_12345")
                .unwrap();
            assert!(status.configured);
            assert!(!status.vault_locked);
        }
        let verified = manager.verify_hf_token_shared(&db_conn, &vault).unwrap();
        assert_eq!(verified.username.as_deref(), Some("rafal_dev"));

        // 2. Search uses the decrypted token & detects split GGUF as a single quant with 2 parts
        let telemetry = mock_telemetry(Some(16384), 65536);
        let detail = manager
            .get_model_detail_shared(&db_conn, &vault, &telemetry, None, "unsloth/Qwen3-30B-A3B-GGUF")
            .unwrap();
        assert_eq!(
            mock_client.last_token_seen.lock().unwrap().as_deref(),
            Some("hf_valid_test_token_12345")
        );
        assert_eq!(detail.quantizations.len(), 1);
        assert_eq!(detail.quantizations[0].quant_tag, "UD-Q4_K_M");
        assert_eq!(detail.quantizations[0].part_count, 2);

        // 3. First download pauses after 10 bytes (leaving .part on disk)
        let settings = {
            let guard = db_conn.lock().unwrap();
            manager.get_download_settings(&guard).unwrap()
        };
        let control = Arc::new(AtomicU8::new(CTRL_RUNNING));
        let paused_err = manager.run_download_job(
            &db_conn,
            &vault,
            &telemetry,
            None,
            "dl-1",
            &control,
            "unsloth/Qwen3-30B-A3B-GGUF",
            "UD-Q4_K_M",
            &settings,
        );
        assert!(paused_err.is_err());
        assert_eq!(manager.get_download_progress().status, "paused");
        assert_eq!(manager.list_downloads().len(), 1);

        // 4. Resume completes both split parts, verifies SHA-256, and registers in local_models
        let local = manager
            .run_download_job(
                &db_conn,
                &vault,
                &telemetry,
                None,
                "dl-1",
                &control,
                "unsloth/Qwen3-30B-A3B-GGUF",
                "UD-Q4_K_M",
                &settings,
            )
            .unwrap();
        assert_eq!(local.part_paths.len(), 2);
        assert_eq!(local.size_bytes, (part1.len() + part2.len()) as u64);
        assert!(
            local
                .local_path
                .contains("models--unsloth--Qwen3-30B-A3B-GGUF")
                && local
                    .local_path
                    .contains("85a51187d937d87d799be9a10fa30732ee31432c"),
            "downloaded files must follow standard HF Hub cache layout: {}",
            local.local_path
        );
        assert!(manager.get_download_progress().sha256_verified);

        // 5. Pin & Delete cleans up both split files
        {
            let mut guard = db_conn.lock().unwrap();
            let pinned = manager.toggle_pin_local_model(&guard, &local.id, true).unwrap();
            assert!(pinned.is_pinned);
            manager.delete_local_model(&mut guard, &local.id, true).unwrap();
            assert!(manager.list_local_models(&guard).unwrap().is_empty());
            for p in &local.part_paths {
                assert!(!Path::new(p).exists(), "split file should be removed: {p}");
            }
        }

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn scans_official_huggingface_hub_cache_layout_with_snapshots_split_gguf_and_mmproj() {
        let temp_dir = std::env::temp_dir().join(format!("myagent_hf_cache_scan_{}", Uuid::new_v4()));
        let hub_dir = temp_dir.join("hub");
        let sha = "85a51187d937d87d799be9a10fa30732ee31432c";
        let repo_dir = hub_dir.join("models--unsloth--Qwen4-35B-A3B-GGUF");
        let snap_dir = repo_dir.join("snapshots").join(sha);
        fs::create_dir_all(repo_dir.join("refs")).unwrap();
        fs::create_dir_all(snap_dir.join("UD-Q4_K_M")).unwrap();
        fs::create_dir_all(snap_dir.join("UD-IQ1_M")).unwrap();
        fs::write(repo_dir.join("refs").join("main"), format!("{sha}\n")).unwrap();
        fs::write(
            snap_dir
                .join("UD-Q4_K_M")
                .join("Qwen4-35B-A3B-UD-Q4_K_M-00001-of-00002.gguf"),
            b"PART_ONE_BYTES_1234",
        )
        .unwrap();
        fs::write(
            snap_dir
                .join("UD-Q4_K_M")
                .join("Qwen4-35B-A3B-UD-Q4_K_M-00002-of-00002.gguf"),
            b"PART_TWO_BYTES_567890",
        )
        .unwrap();
        fs::write(
            snap_dir
                .join("UD-IQ1_M")
                .join("Qwen4-35B-A3B-UD-IQ1_M.gguf"),
            b"IQ1_MODEL_BYTES",
        )
        .unwrap();
        fs::write(snap_dir.join("mmproj-F16.gguf"), b"MMPROJ_VISION_WEIGHTS").unwrap();

        // Also create a non-GGUF safetensors repo that must be ignored by GGUF scanner
        let safetensors_dir = hub_dir
            .join("models--unsloth--bge-small-en-v1.5")
            .join("snapshots")
            .join("abc123");
        fs::create_dir_all(&safetensors_dir).unwrap();
        fs::write(safetensors_dir.join("model.safetensors"), b"SAFETENSORS").unwrap();

        let conn = db::init_database(&temp_dir.join("myagent.db")).unwrap();
        let manager = HfHubManager::new(&temp_dir);
        manager
            .set_download_settings(
                &conn,
                &HfDownloadSettings {
                    transport: "auto".to_string(),
                    models_dir: hub_dir.display().to_string(),
                },
            )
            .unwrap();

        let locals = manager.list_local_models(&conn).unwrap();
        assert_eq!(locals.len(), 2, "expected 2 quantizations for Qwen4");

        let q4 = locals.iter().find(|m| m.quant_tag == "UD-Q4_K_M").unwrap();
        assert_eq!(q4.repo_id, "unsloth/Qwen4-35B-A3B-GGUF");
        assert_eq!(q4.author, "unsloth");
        assert!(q4.verified_author);
        assert_eq!(q4.part_paths.len(), 2);
        assert_eq!(q4.size_bytes, 19 + 21);
        assert!(q4.mmproj_path.as_deref().unwrap_or("").ends_with("mmproj-F16.gguf"));
        assert!(q4.capabilities.contains(&"vision".to_string()));

        let iq1 = locals.iter().find(|m| m.quant_tag == "UD-IQ1_M").unwrap();
        assert_eq!(iq1.part_paths.len(), 1);
        assert_eq!(iq1.size_bytes, 15);

        // Pinning must survive subsequent re-scans
        manager.toggle_pin_local_model(&conn, &q4.id, true).unwrap();
        let rescanned = manager.list_local_models(&conn).unwrap();
        assert!(rescanned.iter().find(|m| m.quant_tag == "UD-Q4_K_M").unwrap().is_pinned);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn tracks_multiple_downloads_and_cancels_paused_entry_by_id() {
        let temp_dir = std::env::temp_dir().join(format!("myagent_hf_multi_dl_{}", Uuid::new_v4()));
        let manager = HfHubManager::new(&temp_dir);
        {
            let mut list = manager.downloads.lock().unwrap();
            list.push(DownloadJobEntry {
                progress: HfDownloadProgress {
                    download_id: Some("dl-a".to_string()),
                    repo_id: Some("unsloth/ModelA-GGUF".to_string()),
                    quant_id: Some("Q4_K_M".to_string()),
                    status: "downloading".to_string(),
                    percent: 25.0,
                    ..HfDownloadProgress::default()
                },
                control: Arc::new(AtomicU8::new(CTRL_RUNNING)),
            });
            list.push(DownloadJobEntry {
                progress: HfDownloadProgress {
                    download_id: Some("dl-b".to_string()),
                    repo_id: Some("unsloth/ModelB-GGUF".to_string()),
                    quant_id: Some("Q8_0".to_string()),
                    status: "paused".to_string(),
                    percent: 60.0,
                    ..HfDownloadProgress::default()
                },
                control: Arc::new(AtomicU8::new(CTRL_PAUSE)),
            });
        }

        assert_eq!(manager.list_downloads().len(), 2);

        // Pausing dl-a only signals dl-a's control atomic
        let _ = manager.pause_download(Some("dl-a"));
        {
            let list = manager.downloads.lock().unwrap();
            assert_eq!(list[0].control.load(Ordering::SeqCst), CTRL_PAUSE);
        }

        // Cancelling already-paused dl-b immediately marks it cancelled
        let cancelled = manager.cancel_download(Some("dl-b"));
        assert_eq!(cancelled.status, "cancelled");
        let after = manager.list_downloads();
        assert_eq!(after[0].status, "downloading");
        assert_eq!(after[1].status, "cancelled");
    }
}
