use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use thiserror::Error;
use uuid::Uuid;

use crate::db;
use crate::scrubber::SecretScrubber;
use crate::telemetry::HardwareTelemetry;

const LLAMA_CPP_RELEASES_API: &str =
    "https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=10";
const MAX_DOWNLOAD_BYTES: u64 = 1024 * 1024 * 1024; // 1 GiB safety cap
const MAX_EXTRACTED_FILES: usize = 512;
const MAX_EXTRACTED_BYTES: u64 = 2 * 1024 * 1024 * 1024; // 2 GiB safety cap
const MAX_SLOT_LOG_LINES: usize = 250;

#[derive(Debug, Error)]
pub enum LlamaError {
    #[error("Invalid llama-server input: {0}")]
    InvalidInput(String),
    #[error("llama-server resource not found: {0}")]
    NotFound(String),
    #[error("Release lookup or download failed: {0}")]
    Network(String),
    #[error("Binary SHA-256 verification failed: {0}")]
    VerificationFailed(String),
    #[error("Unsafe or corrupt archive: {0}")]
    Archive(String),
    #[error("Slot supervision error: {0}")]
    Process(String),
    #[error("Database error: {0}")]
    Database(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

impl From<rusqlite::Error> for LlamaError {
    fn from(value: rusqlite::Error) -> Self {
        Self::Database(value.to_string())
    }
}

impl From<db::DbError> for LlamaError {
    fn from(value: db::DbError) -> Self {
        Self::Database(value.to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LlamaBinaryRecord {
    pub backend: String,
    pub version_tag: String,
    pub asset_name: String,
    pub binary_path: String,
    pub sha256: String,
    pub installed_at: String,
    pub updated_at: String,
    pub exists_on_disk: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LlamaReleaseInfo {
    pub backend: String,
    pub version_tag: String,
    pub asset_name: String,
    pub download_url: String,
    pub expected_sha256: Option<String>,
    pub size_bytes: u64,
    pub update_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LlamaBinaryStatus {
    pub recommended_backend: String,
    pub supported_backends: Vec<String>,
    pub detected_gpu_summary: String,
    pub installed_binaries: Vec<LlamaBinaryRecord>,
    pub latest_release: Option<LlamaReleaseInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LlamaInstallProgress {
    pub active: bool,
    pub backend: Option<String>,
    pub version_tag: Option<String>,
    pub stage: String,
    pub asset_name: Option<String>,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: f64,
    pub speed_bytes_per_sec: Option<f64>,
    pub step_index: u32,
    pub step_count: u32,
    pub message: Option<String>,
}

impl Default for LlamaInstallProgress {
    fn default() -> Self {
        Self {
            active: false,
            backend: None,
            version_tag: None,
            stage: "idle".to_string(),
            asset_name: None,
            downloaded_bytes: 0,
            total_bytes: None,
            percent: 0.0,
            speed_bytes_per_sec: None,
            step_index: 0,
            step_count: 0,
            message: None,
        }
    }
}

fn default_vram_budget_pct() -> u32 {
    95
}
fn default_gpu_memory_mode() -> String {
    "default".to_string()
}
fn default_speculative_decoding() -> String {
    "off".to_string()
}
fn default_mmap_mode() -> String {
    "auto".to_string()
}
fn default_true() -> bool {
    true
}
fn default_target_tab() -> String {
    "chats".to_string()
}
fn default_assigned_modules() -> Vec<String> {
    vec!["chats".to_string()]
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LlamaModelConfigInput {
    pub id: Option<String>,
    pub name: String,
    pub role: String,
    pub model_path: String,
    pub backend: String,
    pub ctx_size: u32,
    pub n_gpu_layers: i32,
    pub flash_attn: String,
    pub kv_cache_type_k: String,
    pub kv_cache_type_v: String,
    pub prompt_caching: bool,
    pub chat_template: Option<String>,
    pub sampling_preset: String,
    pub temperature: f64,
    pub top_p: f64,
    pub top_k: u32,
    pub repeat_penalty: f64,
    pub parallel_slots: u32,
    pub port: Option<u16>,
    #[serde(default)]
    pub repo_id: Option<String>,
    #[serde(default)]
    pub quant_tag: Option<String>,
    #[serde(default = "default_vram_budget_pct")]
    pub vram_budget_pct: u32,
    #[serde(default = "default_gpu_memory_mode")]
    pub gpu_memory_mode: String,
    #[serde(default)]
    pub vision_enabled: bool,
    #[serde(default)]
    pub mmproj_path: Option<String>,
    #[serde(default = "default_speculative_decoding")]
    pub speculative_decoding: String,
    #[serde(default)]
    pub batch_size: Option<u32>,
    #[serde(default)]
    pub ubatch_size: Option<u32>,
    #[serde(default)]
    pub tensor_parallelism: bool,
    #[serde(default)]
    pub reasoning_budget: Option<i32>,
    #[serde(default)]
    pub reasoning_budget_message: Option<String>,
    #[serde(default = "default_mmap_mode")]
    pub mmap_mode: String,
    #[serde(default)]
    pub checkpoints: Option<u32>,
    #[serde(default)]
    pub cache_ram_mb: Option<u32>,
    #[serde(default)]
    pub extra_args: Option<String>,
    #[serde(default = "default_true")]
    pub always_load_with_settings: bool,
    #[serde(default = "default_target_tab")]
    pub target_tab: String,
    #[serde(default = "default_assigned_modules")]
    pub assigned_modules: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LlamaModelConfig {
    pub id: String,
    pub name: String,
    pub role: String,
    pub model_path: String,
    pub backend: String,
    pub ctx_size: u32,
    pub n_gpu_layers: i32,
    pub flash_attn: String,
    pub kv_cache_type_k: String,
    pub kv_cache_type_v: String,
    pub prompt_caching: bool,
    pub chat_template: Option<String>,
    pub sampling_preset: String,
    pub temperature: f64,
    pub top_p: f64,
    pub top_k: u32,
    pub repeat_penalty: f64,
    pub parallel_slots: u32,
    pub port: Option<u16>,
    pub repo_id: Option<String>,
    pub quant_tag: Option<String>,
    pub vram_budget_pct: u32,
    pub gpu_memory_mode: String,
    pub vision_enabled: bool,
    pub mmproj_path: Option<String>,
    pub speculative_decoding: String,
    pub batch_size: Option<u32>,
    pub ubatch_size: Option<u32>,
    pub tensor_parallelism: bool,
    pub reasoning_budget: Option<i32>,
    pub reasoning_budget_message: Option<String>,
    pub mmap_mode: String,
    pub checkpoints: Option<u32>,
    pub cache_ram_mb: Option<u32>,
    pub extra_args: Option<String>,
    pub always_load_with_settings: bool,
    pub target_tab: String,
    pub assigned_modules: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LlamaSlotMetrics {
    pub prompt_tokens_per_sec: Option<f64>,
    pub predicted_tokens_per_sec: Option<f64>,
    pub kv_cache_used_tokens: u64,
    pub kv_cache_total_tokens: u64,
    pub kv_cache_usage_percent: f64,
    pub vram_used_mb: Option<u64>,
    pub vram_total_mb: Option<u64>,
    pub active_requests: u32,
    pub health_ok: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LlamaSlotStatus {
    pub config_id: String,
    pub name: String,
    pub role: String,
    pub backend: String,
    pub state: String,
    pub port: Option<u16>,
    pub pid: Option<u32>,
    pub endpoint_url: Option<String>,
    pub started_at_epoch_ms: Option<u64>,
    pub last_error: Option<String>,
    pub metrics: LlamaSlotMetrics,
    pub recent_logs: Vec<String>,
}

// -----------------------------------------------------------------------------
// GitHub Release Metadata & Injectable Fetcher Trait
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
pub struct ReleaseAssetMeta {
    pub name: String,
    pub browser_download_url: String,
    pub size: u64,
    #[serde(default)]
    pub digest: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReleaseCatalogMeta {
    pub tag_name: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub assets: Vec<ReleaseAssetMeta>,
}

pub type DownloadProgressCallback<'a> = &'a (dyn Fn(u64, Option<u64>, Option<f64>) + Send + Sync);

pub trait ReleaseFetcher: Send + Sync {
    fn fetch_recent_releases(&self) -> Result<Vec<ReleaseCatalogMeta>, LlamaError>;
    fn fetch_text(&self, url: &str) -> Result<String, LlamaError>;
    fn download_to_file(
        &self,
        url: &str,
        dest: &Path,
        expected_total: Option<u64>,
        on_progress: DownloadProgressCallback<'_>,
    ) -> Result<String, LlamaError>;
}

pub struct GithubReleaseFetcher;

impl GithubReleaseFetcher {
    fn build_client() -> Result<reqwest::Client, LlamaError> {
        reqwest::Client::builder()
            .user_agent("MyAgent/0.3.0")
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| LlamaError::Network(e.to_string()))
    }

    fn validate_download_url(url: &str) -> Result<(), LlamaError> {
        let allowed = url.starts_with("https://api.github.com/repos/ggml-org/llama.cpp/")
            || url.starts_with("https://github.com/ggml-org/llama.cpp/releases/")
            || url.starts_with("https://objects.githubusercontent.com/")
            || url.starts_with("https://release-assets.githubusercontent.com/");
        if !allowed {
            return Err(LlamaError::Network(format!(
                "refusing untrusted release URL outside ggml-org/llama.cpp: {url}"
            )));
        }
        Ok(())
    }
}

impl ReleaseFetcher for GithubReleaseFetcher {
    fn fetch_recent_releases(&self) -> Result<Vec<ReleaseCatalogMeta>, LlamaError> {
        Self::validate_download_url(LLAMA_CPP_RELEASES_API)?;
        let client = Self::build_client()?;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| LlamaError::Network(e.to_string()))?;
        rt.block_on(async move {
            let resp = client
                .get(LLAMA_CPP_RELEASES_API)
                .header("Accept", "application/vnd.github+json")
                .send()
                .await
                .map_err(|e| LlamaError::Network(format!("release API request failed: {e}")))?;
            if !resp.status().is_success() {
                return Err(LlamaError::Network(format!(
                    "GitHub Releases API returned HTTP {}",
                    resp.status()
                )));
            }
            let releases = resp
                .json::<Vec<ReleaseCatalogMeta>>()
                .await
                .map_err(|e| LlamaError::Network(format!("invalid release JSON: {e}")))?;
            Ok(releases.into_iter().filter(|r| !r.draft).collect())
        })
    }

    fn fetch_text(&self, url: &str) -> Result<String, LlamaError> {
        Self::validate_download_url(url)?;
        let client = Self::build_client()?;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| LlamaError::Network(e.to_string()))?;
        rt.block_on(async move {
            let resp = client
                .get(url)
                .send()
                .await
                .map_err(|e| LlamaError::Network(format!("fetch failed: {e}")))?;
            if !resp.status().is_success() {
                return Err(LlamaError::Network(format!(
                    "fetch returned HTTP {}",
                    resp.status()
                )));
            }
            resp.text()
                .await
                .map_err(|e| LlamaError::Network(format!("read text failed: {e}")))
        })
    }

    fn download_to_file(
        &self,
        url: &str,
        dest: &Path,
        expected_total: Option<u64>,
        on_progress: DownloadProgressCallback<'_>,
    ) -> Result<String, LlamaError> {
        Self::validate_download_url(url)?;
        let client = Self::build_client()?;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| LlamaError::Network(e.to_string()))?;
        rt.block_on(async move {
            let mut resp = client
                .get(url)
                .send()
                .await
                .map_err(|e| LlamaError::Network(format!("download request failed: {e}")))?;
            if !resp.status().is_success() {
                return Err(LlamaError::Network(format!(
                    "download returned HTTP {}",
                    resp.status()
                )));
            }
            let total_size = resp.content_length().or(expected_total);
            let mut file = File::create(dest)?;
            let mut hasher = Sha256::new();
            let mut downloaded: u64 = 0;
            let started = Instant::now();
            let mut last_emit = Instant::now();
            on_progress(0, total_size, None);

            while let Some(chunk) = resp
                .chunk()
                .await
                .map_err(|e| LlamaError::Network(format!("download stream error: {e}")))?
            {
                downloaded = downloaded.saturating_add(chunk.len() as u64);
                if downloaded > MAX_DOWNLOAD_BYTES {
                    return Err(LlamaError::Network(
                        "download exceeded maximum allowed archive size (1 GiB)".to_string(),
                    ));
                }
                hasher.update(&chunk);
                file.write_all(&chunk)?;

                if last_emit.elapsed() >= Duration::from_millis(120) {
                    let elapsed = started.elapsed().as_secs_f64();
                    let speed = if elapsed > 0.05 {
                        Some(downloaded as f64 / elapsed)
                    } else {
                        None
                    };
                    on_progress(downloaded, total_size, speed);
                    last_emit = Instant::now();
                }
            }
            file.flush()?;
            let elapsed = started.elapsed().as_secs_f64();
            let final_speed = if elapsed > 0.01 {
                Some(downloaded as f64 / elapsed)
            } else {
                None
            };
            on_progress(downloaded, total_size.or(Some(downloaded)), final_speed);
            Ok(hex::encode(hasher.finalize()))
        })
    }
}

// -----------------------------------------------------------------------------
// Hardware Backend Recommendation & Release Asset Selection
// -----------------------------------------------------------------------------

/// Computes the exact list of compute backends natively supported on the host OS & detected GPU(s).
/// Prevents showing e.g. Apple Metal or AMD ROCm on a Windows + NVIDIA machine.
pub fn supported_backends_for_hardware(telemetry: &HardwareTelemetry, os: &str) -> Vec<String> {
    if os == "macos" {
        return vec!["metal".to_string(), "cpu".to_string()];
    }

    let mut backends: Vec<String> = Vec::new();
    let mut has_nvidia = false;
    let mut has_amd = false;
    let mut has_any_gpu = false;

    for gpu in &telemetry.gpus {
        let lower = gpu.name.to_ascii_lowercase();
        if lower.trim().is_empty() {
            continue;
        }
        has_any_gpu = true;
        if lower.contains("nvidia")
            || lower.contains("geforce")
            || lower.contains("rtx")
            || lower.contains("gtx")
            || lower.contains("quadro")
            || lower.contains("tesla")
        {
            has_nvidia = true;
        }
        if lower.contains("amd")
            || lower.contains("radeon")
            || lower.contains("rx ")
            || lower.contains("instinct")
        {
            has_amd = true;
        }
    }

    if has_nvidia {
        backends.push("cuda".to_string());
    }
    if has_amd {
        backends.push("rocm".to_string());
    }
    if has_any_gpu {
        backends.push("vulkan".to_string());
    }
    backends.push("cpu".to_string());
    backends
}

pub fn recommend_backend_from_telemetry(
    telemetry: &HardwareTelemetry,
    os: &str,
    preferred_setting: &str,
) -> (String, String) {
    let gpu_names: Vec<String> = telemetry.gpus.iter().map(|g| g.name.clone()).collect();
    let gpu_summary = if gpu_names.is_empty() {
        "CPU only (no discrete GPU detected)".to_string()
    } else {
        gpu_names.join(", ")
    };

    if matches!(
        preferred_setting,
        "cuda" | "vulkan" | "rocm" | "metal" | "cpu"
    ) {
        return (preferred_setting.to_string(), gpu_summary);
    }

    if os == "macos" {
        return ("metal".to_string(), gpu_summary);
    }

    let joined_lower = gpu_names.join(" ").to_ascii_lowercase();
    if joined_lower.contains("nvidia")
        || joined_lower.contains("geforce")
        || joined_lower.contains("rtx")
        || joined_lower.contains("quadro")
        || joined_lower.contains("tesla")
    {
        return ("cuda".to_string(), gpu_summary);
    }
    if joined_lower.contains("radeon") || joined_lower.contains("amd") {
        return ("rocm".to_string(), gpu_summary);
    }
    if joined_lower.contains("intel") && !joined_lower.is_empty() {
        return ("vulkan".to_string(), gpu_summary);
    }
    ("cpu".to_string(), gpu_summary)
}

/// Selects the best matching precompiled `ggml-org/llama.cpp` release asset for `(os, arch, backend)`.
pub fn select_release_asset(
    release: &ReleaseCatalogMeta,
    os: &str,
    arch: &str,
    backend: &str,
) -> Option<ReleaseAssetMeta> {
    let is_archive = |name: &str| {
        let l = name.to_ascii_lowercase();
        (l.ends_with(".zip") || l.ends_with(".tar.gz") || l.ends_with(".tgz"))
            && l.starts_with("llama-")
            && !l.contains("cudart-")
            && !l.contains("xcframework")
    };

    let candidates: Vec<&ReleaseAssetMeta> = release
        .assets
        .iter()
        .filter(|a| is_archive(&a.name))
        .collect();

    let match_arch = |l: &str| match arch {
        "x86_64" => l.contains("x64") || l.contains("x86_64"),
        "aarch64" => l.contains("arm64") || l.contains("aarch64"),
        _ => true,
    };

    let os_token = match os {
        "windows" => "win",
        "macos" => "macos",
        _ => "ubuntu",
    };

    let matching_os: Vec<&ReleaseAssetMeta> = candidates
        .into_iter()
        .filter(|a| {
            let l = a.name.to_ascii_lowercase();
            l.contains(os_token) && match_arch(&l)
        })
        .collect();

    let find_by_keywords = |keywords: &[&str]| -> Option<ReleaseAssetMeta> {
        for kw in keywords {
            if let Some(found) = matching_os
                .iter()
                .find(|a| a.name.to_ascii_lowercase().contains(kw))
            {
                return Some((*found).clone());
            }
        }
        None
    };

    match (os, backend) {
        ("windows", "cuda") => find_by_keywords(&["cuda-12.4", "cuda-12.", "cuda-cu12", "cuda"]),
        ("windows", "vulkan") => find_by_keywords(&["vulkan"]),
        ("windows", "rocm") => find_by_keywords(&["hip-radeon", "rocm", "hip"]),
        ("windows", "cpu") => find_by_keywords(&["win-cpu", "avx2", "noavx", "openblas"]),
        ("macos", "metal") => matching_os.first().map(|a| (*a).clone()),
        ("macos", "cpu") => matching_os.first().map(|a| (*a).clone()),
        (_, "cuda") => find_by_keywords(&["cuda"]),
        (_, "vulkan") => find_by_keywords(&["vulkan"]),
        (_, "rocm") => find_by_keywords(&["rocm", "hip"]),
        (_, "cpu") => matching_os
            .iter()
            .find(|a| {
                let l = a.name.to_ascii_lowercase();
                !l.contains("cuda") && !l.contains("vulkan") && !l.contains("rocm")
            })
            .or_else(|| matching_os.first())
            .map(|a| (*a).clone()),
        _ => None,
    }
}

/// Selects the companion `cudart-llama-*` runtime archive matching a primary CUDA binary archive
/// (e.g. `llama-b12973-bin-win-cuda-12.4-x64.zip` -> `cudart-llama-bin-win-cuda-12.4-x64.zip`).
pub fn select_companion_cudart_asset(
    release: &ReleaseCatalogMeta,
    primary_asset: &ReleaseAssetMeta,
) -> Option<ReleaseAssetMeta> {
    let lower_primary = primary_asset.name.to_ascii_lowercase();
    let (_, bin_suffix) = lower_primary.split_once("-bin-")?;
    if !bin_suffix.contains("cuda") {
        return None;
    }
    let expected_tail = format!("-bin-{bin_suffix}");
    release
        .assets
        .iter()
        .find(|a| {
            let l = a.name.to_ascii_lowercase();
            l.starts_with("cudart-") && l.ends_with(&expected_tail)
        })
        .cloned()
}

/// Finds the newest non-draft release containing a matching precompiled asset for `(os, arch, backend)`.
/// Skips source-only releases (e.g. `v1.1.0`) and incomplete builds still uploading assets.
pub fn select_release_with_asset(
    releases: &[ReleaseCatalogMeta],
    os: &str,
    arch: &str,
    backend: &str,
) -> Option<(ReleaseCatalogMeta, ReleaseAssetMeta)> {
    for rel in releases {
        if rel.draft || rel.assets.is_empty() {
            continue;
        }
        if let Some(asset) = select_release_asset(rel, os, arch, backend) {
            return Some((rel.clone(), asset));
        }
    }
    None
}

fn normalize_sha256_digest(raw: &str) -> Option<String> {
    let hex_part = raw.trim().strip_prefix("sha256:").unwrap_or(raw.trim());
    if hex_part.len() == 64 && hex_part.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(hex_part.to_ascii_lowercase())
    } else {
        None
    }
}

fn resolve_expected_sha256(
    fetcher: &dyn ReleaseFetcher,
    release: &ReleaseCatalogMeta,
    asset: &ReleaseAssetMeta,
) -> Option<String> {
    if let Some(ref digest) = asset.digest {
        if let Some(norm) = normalize_sha256_digest(digest) {
            return Some(norm);
        }
    }

    // Fallback: look for a SHA256SUMS or `<asset>.sha256` manifest in the same release
    let checksum_asset = release.assets.iter().find(|a| {
        let l = a.name.to_ascii_lowercase();
        l == format!("{}.sha256", asset.name.to_ascii_lowercase())
            || l == "sha256sums"
            || l == "sha256sums.txt"
            || l.contains("sha256")
    })?;

    let text = fetcher
        .fetch_text(&checksum_asset.browser_download_url)
        .ok()?;
    for line in text.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 2 {
            let file_col = parts[1].trim_start_matches('*');
            if file_col == asset.name || file_col.ends_with(&format!("/{}", asset.name)) {
                if let Some(norm) = normalize_sha256_digest(parts[0]) {
                    return Some(norm);
                }
            }
        } else if parts.len() == 1
            && checksum_asset
                .name
                .to_ascii_lowercase()
                .starts_with(&asset.name.to_ascii_lowercase())
        {
            if let Some(norm) = normalize_sha256_digest(parts[0]) {
                return Some(norm);
            }
        }
    }
    None
}

// -----------------------------------------------------------------------------
// Safe Archive Extraction (Blocks Zip-Slip, Absolute Paths, Symlinks, Zip Bombs)
// -----------------------------------------------------------------------------

fn validate_safe_relative_path(rel: &Path) -> Result<PathBuf, LlamaError> {
    if rel.is_absolute() {
        return Err(LlamaError::Archive(format!(
            "archive entry has absolute path: {}",
            rel.display()
        )));
    }
    let mut clean = PathBuf::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(LlamaError::Archive(format!(
                    "archive entry attempts path traversal: {}",
                    rel.display()
                )));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(LlamaError::Archive("empty archive path".to_string()));
    }
    Ok(clean)
}

fn extract_zip_safely(archive_path: &Path, dest_dir: &Path) -> Result<(), LlamaError> {
    let file = File::open(archive_path)?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| LlamaError::Archive(format!("invalid zip: {e}")))?;
    if archive.len() > MAX_EXTRACTED_FILES {
        return Err(LlamaError::Archive(
            "zip archive exceeds maximum allowed file count".to_string(),
        ));
    }

    let mut total_bytes: u64 = 0;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| LlamaError::Archive(format!("zip entry error: {e}")))?;
        let raw_name = entry.name().to_string();
        if raw_name.contains('\0') {
            return Err(LlamaError::Archive(
                "zip entry contains NUL byte".to_string(),
            ));
        }
        // Reject symlinks stored in zip archives
        if entry.is_symlink() {
            return Err(LlamaError::Archive(format!(
                "refusing symlink in zip archive: {raw_name}"
            )));
        }
        let enclosed = entry.enclosed_name().ok_or_else(|| {
            LlamaError::Archive(format!(
                "unsafe zip entry path (Zip-Slip blocked): {raw_name}"
            ))
        })?;
        let safe_rel = validate_safe_relative_path(&enclosed)?;
        let out_path = dest_dir.join(&safe_rel);

        if entry.is_dir() {
            fs::create_dir_all(&out_path)?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out_file = File::create(&out_path)?;
        let mut buf = [0u8; 8192];
        loop {
            let n = entry.read(&mut buf)?;
            if n == 0 {
                break;
            }
            total_bytes = total_bytes.saturating_add(n as u64);
            if total_bytes > MAX_EXTRACTED_BYTES {
                return Err(LlamaError::Archive(
                    "zip archive exceeds maximum extracted size limit".to_string(),
                ));
            }
            out_file.write_all(&buf[..n])?;
        }
        out_file.flush()?;
    }
    Ok(())
}

fn extract_tar_gz_safely(archive_path: &Path, dest_dir: &Path) -> Result<(), LlamaError> {
    let file = File::open(archive_path)?;
    let decoder = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);
    let mut file_count = 0usize;
    let mut total_bytes = 0u64;

    for entry_res in archive
        .entries()
        .map_err(|e| LlamaError::Archive(format!("invalid tar.gz: {e}")))?
    {
        file_count += 1;
        if file_count > MAX_EXTRACTED_FILES {
            return Err(LlamaError::Archive(
                "tar.gz archive exceeds maximum allowed file count".to_string(),
            ));
        }
        let mut entry =
            entry_res.map_err(|e| LlamaError::Archive(format!("tar entry error: {e}")))?;
        let entry_type = entry.header().entry_type();
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            return Err(LlamaError::Archive(
                "refusing symlink/hardlink in tar.gz archive".to_string(),
            ));
        }
        let path = entry
            .path()
            .map_err(|e| LlamaError::Archive(format!("invalid tar path: {e}")))?;
        let safe_rel = validate_safe_relative_path(&path)?;
        let out_path = dest_dir.join(&safe_rel);

        if entry_type.is_dir() {
            fs::create_dir_all(&out_path)?;
            continue;
        }
        if !entry_type.is_file() {
            continue;
        }
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out_file = File::create(&out_path)?;
        let mut buf = [0u8; 8192];
        loop {
            let n = entry.read(&mut buf)?;
            if n == 0 {
                break;
            }
            total_bytes = total_bytes.saturating_add(n as u64);
            if total_bytes > MAX_EXTRACTED_BYTES {
                return Err(LlamaError::Archive(
                    "tar.gz archive exceeds maximum extracted size limit".to_string(),
                ));
            }
            out_file.write_all(&buf[..n])?;
        }
        out_file.flush()?;
    }
    Ok(())
}

fn extract_archive_by_name(
    asset_name: &str,
    archive_path: &Path,
    dest_dir: &Path,
) -> Result<(), LlamaError> {
    let lower_asset = asset_name.to_ascii_lowercase();
    if lower_asset.ends_with(".zip") {
        extract_zip_safely(archive_path, dest_dir)
    } else if lower_asset.ends_with(".tar.gz") || lower_asset.ends_with(".tgz") {
        extract_tar_gz_safely(archive_path, dest_dir)
    } else {
        Err(LlamaError::Archive(format!(
            "unsupported archive format: {asset_name}"
        )))
    }
}

fn find_llama_server_binary(root: &Path) -> Option<PathBuf> {
    let target_name = if cfg!(target_os = "windows") {
        "llama-server.exe"
    } else {
        "llama-server"
    };
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if p
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(target_name))
            {
                return Some(p);
            }
        }
    }
    None
}

// -----------------------------------------------------------------------------
// Model Config Validation, CLI Argument Builder & Telemetry Parsers
// -----------------------------------------------------------------------------

impl LlamaModelConfigInput {
    pub fn validate(&self) -> Result<(), LlamaError> {
        let name = self.name.trim();
        if name.is_empty() || name.len() > 128 {
            return Err(LlamaError::InvalidInput(
                "model config name must be 1..=128 characters".to_string(),
            ));
        }
        if !matches!(
            self.role.as_str(),
            "chat" | "embedding" | "vision" | "image_gen" | "video_gen" | "custom"
        ) {
            return Err(LlamaError::InvalidInput(format!(
                "unsupported model role: {}",
                self.role
            )));
        }
        if self.model_path.trim().is_empty() {
            return Err(LlamaError::InvalidInput(
                "model_path cannot be empty".to_string(),
            ));
        }
        if !matches!(
            self.backend.as_str(),
            "auto" | "cuda" | "vulkan" | "rocm" | "metal" | "cpu"
        ) {
            return Err(LlamaError::InvalidInput(format!(
                "unsupported backend: {}",
                self.backend
            )));
        }
        if !(256..=1_048_576).contains(&self.ctx_size) {
            return Err(LlamaError::InvalidInput(
                "ctx_size must be between 256 and 1048576".to_string(),
            ));
        }
        if !(-1..=999).contains(&self.n_gpu_layers) {
            return Err(LlamaError::InvalidInput(
                "n_gpu_layers must be between -1 and 999".to_string(),
            ));
        }
        if !matches!(self.flash_attn.as_str(), "auto" | "on" | "off") {
            return Err(LlamaError::InvalidInput(format!(
                "unsupported flash_attn mode: {}",
                self.flash_attn
            )));
        }
        if !matches!(self.kv_cache_type_k.as_str(), "f16" | "q8_0" | "q4_0")
            || !matches!(self.kv_cache_type_v.as_str(), "f16" | "q8_0" | "q4_0")
        {
            return Err(LlamaError::InvalidInput(
                "kv_cache_type_k and kv_cache_type_v must be f16, q8_0, or q4_0".to_string(),
            ));
        }
        if !matches!(
            self.sampling_preset.as_str(),
            "balanced" | "precise" | "creative" | "coding" | "custom"
        ) {
            return Err(LlamaError::InvalidInput(format!(
                "unsupported sampling_preset: {}",
                self.sampling_preset
            )));
        }
        if !(0.0..=2.0).contains(&self.temperature) || !self.temperature.is_finite() {
            return Err(LlamaError::InvalidInput(
                "temperature must be between 0.0 and 2.0".to_string(),
            ));
        }
        if !(0.0..=1.0).contains(&self.top_p) || !self.top_p.is_finite() {
            return Err(LlamaError::InvalidInput(
                "top_p must be between 0.0 and 1.0".to_string(),
            ));
        }
        if self.top_k > 500 {
            return Err(LlamaError::InvalidInput(
                "top_k must be between 0 and 500".to_string(),
            ));
        }
        if !(0.5..=2.5).contains(&self.repeat_penalty) || !self.repeat_penalty.is_finite() {
            return Err(LlamaError::InvalidInput(
                "repeat_penalty must be between 0.5 and 2.5".to_string(),
            ));
        }
        if !(1..=32).contains(&self.parallel_slots) {
            return Err(LlamaError::InvalidInput(
                "parallel_slots must be between 1 and 32".to_string(),
            ));
        }
        if let Some(p) = self.port {
            if p < 1024 {
                return Err(LlamaError::InvalidInput("port must be >= 1024".to_string()));
            }
        }
        if !(10..=100).contains(&self.vram_budget_pct) {
            return Err(LlamaError::InvalidInput(
                "vram_budget_pct must be between 10 and 100".to_string(),
            ));
        }
        if !matches!(
            self.gpu_memory_mode.as_str(),
            "default" | "balanced" | "max_vram" | "cpu_offload"
        ) {
            return Err(LlamaError::InvalidInput(format!(
                "unsupported gpu_memory_mode: {}",
                self.gpu_memory_mode
            )));
        }
        if !matches!(self.speculative_decoding.as_str(), "off" | "auto") {
            return Err(LlamaError::InvalidInput(format!(
                "unsupported speculative_decoding: {}",
                self.speculative_decoding
            )));
        }
        if !matches!(self.mmap_mode.as_str(), "auto" | "mmap" | "mlock" | "none") {
            return Err(LlamaError::InvalidInput(format!(
                "unsupported mmap_mode: {}",
                self.mmap_mode
            )));
        }
        if !matches!(
            self.target_tab.as_str(),
            "chats" | "agents" | "images" | "video" | "rag" | "models"
        ) {
            return Err(LlamaError::InvalidInput(format!(
                "unsupported target_tab: {}",
                self.target_tab
            )));
        }
        for module in &self.assigned_modules {
            if !matches!(
                module.as_str(),
                "chats" | "agents" | "images" | "video" | "rag"
            ) {
                return Err(LlamaError::InvalidInput(format!(
                    "unsupported assigned_module: {module}"
                )));
            }
        }
        Ok(())
    }
}

/// Builds the hardened loopback-only `llama-server` CLI argument list for a model slot.
pub fn build_llama_server_args(
    config: &LlamaModelConfig,
    port: u16,
    template_file: Option<&Path>,
) -> Vec<String> {
    let mut args = vec![
        "--host".to_string(),
        "127.0.0.1".to_string(),
        "--port".to_string(),
        port.to_string(),
        "--model".to_string(),
        config.model_path.clone(),
        "--ctx-size".to_string(),
        config.ctx_size.to_string(),
        "--n-gpu-layers".to_string(),
        config.n_gpu_layers.to_string(),
        "--flash-attn".to_string(),
        config.flash_attn.clone(),
        "--cache-type-k".to_string(),
        config.kv_cache_type_k.clone(),
        "--cache-type-v".to_string(),
        config.kv_cache_type_v.clone(),
        "--parallel".to_string(),
        config.parallel_slots.to_string(),
        "--metrics".to_string(),
    ];

    if config.prompt_caching {
        args.push("--cache-reuse".to_string());
        args.push("256".to_string());
    } else {
        args.push("--cache-reuse".to_string());
        args.push("0".to_string());
    }

    if config.role == "embedding" {
        args.push("--embeddings".to_string());
        args.push("--pooling".to_string());
        args.push("mean".to_string());
    }

    if config.vision_enabled {
        if let Some(ref mmproj) = config.mmproj_path {
            if !mmproj.trim().is_empty() {
                args.push("--mmproj".to_string());
                args.push(mmproj.clone());
            }
        }
    }

    if let Some(batch) = config.batch_size {
        args.push("--batch-size".to_string());
        args.push(batch.to_string());
    }

    if let Some(ubatch) = config.ubatch_size {
        args.push("--ubatch-size".to_string());
        args.push(ubatch.to_string());
    }

    if config.tensor_parallelism {
        args.push("--split-mode".to_string());
        args.push("row".to_string());
    }

    if let Some(budget) = config.reasoning_budget {
        args.push("--reasoning-budget".to_string());
        args.push(budget.to_string());
    }

    if let Some(ref msg) = config.reasoning_budget_message {
        if !msg.trim().is_empty() {
            args.push("--reasoning-budget-message".to_string());
            args.push(msg.trim().to_string());
        }
    }

    match config.mmap_mode.as_str() {
        "mlock" => args.push("--mlock".to_string()),
        "none" => args.push("--no-mmap".to_string()),
        _ => {}
    }

    if let Some(cache_ram) = config.cache_ram_mb {
        args.push("--cache-ram".to_string());
        args.push(cache_ram.to_string());
    }

    if let Some(tpl) = template_file {
        args.push("--chat-template-file".to_string());
        args.push(tpl.display().to_string());
    }

    if let Some(ref extra) = config.extra_args {
        // Tokenize extra arguments safely (no shell invocation; forbid overriding loopback --host/--port)
        let mut skip_next = false;
        for token in extra.split_whitespace() {
            if skip_next {
                skip_next = false;
                continue;
            }
            if matches!(token, "--host" | "-h" | "--port") {
                skip_next = true;
                continue;
            }
            if token.starts_with("--host=") || token.starts_with("--port=") {
                continue;
            }
            args.push(token.to_string());
        }
    }

    args
}

/// Parses live `tok/s` and KV-cache metrics from `llama-server`'s Prometheus `/metrics` endpoint.
pub fn parse_llama_prometheus_metrics(body: &str, ctx_total: u64, metrics: &mut LlamaSlotMetrics) {
    metrics.kv_cache_total_tokens = ctx_total;
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(metric_key) = parts.next() else {
            continue;
        };
        let Some(val_str) = parts.next() else {
            continue;
        };
        let Ok(val) = val_str.parse::<f64>() else {
            continue;
        };
        if !val.is_finite() {
            continue;
        }
        let base_key = metric_key.split('{').next().unwrap_or(metric_key);
        match base_key {
            "llamacpp:predicted_tokens_seconds" => {
                if val > 0.0 {
                    metrics.predicted_tokens_per_sec = Some((val * 100.0).round() / 100.0);
                }
            }
            "llamacpp:prompt_tokens_seconds" => {
                if val > 0.0 {
                    metrics.prompt_tokens_per_sec = Some((val * 100.0).round() / 100.0);
                }
            }
            "llamacpp:kv_cache_usage_ratio" => {
                metrics.kv_cache_usage_percent = (val.clamp(0.0, 1.0) * 10_000.0).round() / 100.0;
            }
            "llamacpp:kv_cache_tokens" => {
                metrics.kv_cache_used_tokens = val.max(0.0) as u64;
                if ctx_total > 0 && metrics.kv_cache_usage_percent == 0.0 {
                    metrics.kv_cache_usage_percent =
                        ((val / ctx_total as f64).clamp(0.0, 1.0) * 10_000.0).round() / 100.0;
                }
            }
            "llamacpp:requests_processing" => {
                metrics.active_requests = val.max(0.0) as u32;
            }
            _ => {}
        }
    }
}

/// Parses timing lines emitted to `llama-server` stderr/stdout (e.g. `eval time = ... (48.21 tokens per second)`).
pub fn parse_llama_log_line_metrics(line: &str, metrics: &mut LlamaSlotMetrics) {
    let lower = line.to_ascii_lowercase();
    if let Some(pos) = lower.find("tokens per second") {
        let prefix = &line[..pos];
        let num_str = prefix
            .trim_end()
            .rsplit(|c: char| !c.is_ascii_digit() && c != '.')
            .next()
            .unwrap_or("");
        if let Ok(tps) = num_str.parse::<f64>() {
            if tps.is_finite() && tps > 0.0 {
                let rounded = (tps * 100.0).round() / 100.0;
                if lower.contains("prompt eval time") {
                    metrics.prompt_tokens_per_sec = Some(rounded);
                } else if lower.contains("eval time") {
                    metrics.predicted_tokens_per_sec = Some(rounded);
                }
            }
        }
    }
    if lower.contains("http server listening") || lower.contains("server is listening on") {
        metrics.health_ok = true;
    }
}

// -----------------------------------------------------------------------------
// Multi-Slot Process Supervisor & LlamaManager Service
// -----------------------------------------------------------------------------

struct ManagedSlot {
    config_id: String,
    name: String,
    role: String,
    backend: String,
    ctx_size: u64,
    port: u16,
    pid: u32,
    started_at_epoch_ms: u64,
    child: Child,
    logs: Arc<Mutex<VecDeque<String>>>,
    metrics: Arc<Mutex<LlamaSlotMetrics>>,
    last_error: Option<String>,
}

pub struct LlamaManager {
    binaries_dir: PathBuf,
    fetcher: Box<dyn ReleaseFetcher>,
    slots: Mutex<HashMap<String, ManagedSlot>>,
    cached_release: Mutex<Option<LlamaReleaseInfo>>,
    install_progress: Arc<Mutex<LlamaInstallProgress>>,
}

impl Drop for LlamaManager {
    fn drop(&mut self) {
        self.stop_all_slots_internal();
    }
}

impl LlamaManager {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            binaries_dir: data_dir.join("binaries").join("llama-server"),
            fetcher: Box::new(GithubReleaseFetcher),
            slots: Mutex::new(HashMap::new()),
            cached_release: Mutex::new(None),
            install_progress: Arc::new(Mutex::new(LlamaInstallProgress::default())),
        }
    }

    #[cfg(test)]
    pub fn with_fetcher(data_dir: &Path, fetcher: Box<dyn ReleaseFetcher>) -> Self {
        Self {
            binaries_dir: data_dir.join("binaries").join("llama-server"),
            fetcher,
            slots: Mutex::new(HashMap::new()),
            cached_release: Mutex::new(None),
            install_progress: Arc::new(Mutex::new(LlamaInstallProgress::default())),
        }
    }

    pub fn get_install_progress(&self) -> LlamaInstallProgress {
        self.install_progress
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    fn update_install_progress<F: FnOnce(&mut LlamaInstallProgress)>(&self, updater: F) {
        if let Ok(mut guard) = self.install_progress.lock() {
            updater(&mut guard);
        }
    }

    pub fn get_binary_status(
        &self,
        conn: &Connection,
        telemetry: &HardwareTelemetry,
        preferred_setting: &str,
    ) -> Result<LlamaBinaryStatus, LlamaError> {
        let (recommended_backend, detected_gpu_summary) =
            recommend_backend_from_telemetry(telemetry, std::env::consts::OS, preferred_setting);
        let supported_backends = supported_backends_for_hardware(telemetry, std::env::consts::OS);
        let installed_binaries = list_installed_binaries(conn)?;
        let latest_release = self.cached_release.lock().ok().and_then(|g| g.clone());
        Ok(LlamaBinaryStatus {
            recommended_backend,
            supported_backends,
            detected_gpu_summary,
            installed_binaries,
            latest_release,
        })
    }

    /// Queries recent `ggml-org/llama.cpp` GitHub releases (including `bXXXXX` binary builds)
    /// and selects the latest release containing a precompiled asset for `backend` without holding `db_conn`.
    pub fn check_updates_shared(
        &self,
        db_conn: &Mutex<Connection>,
        backend: &str,
    ) -> Result<LlamaReleaseInfo, LlamaError> {
        let (info, _, _) = self.resolve_release_and_assets_shared(db_conn, backend)?;
        Ok(info)
    }

    fn resolve_release_and_assets_shared(
        &self,
        db_conn: &Mutex<Connection>,
        backend: &str,
    ) -> Result<(LlamaReleaseInfo, ReleaseCatalogMeta, ReleaseAssetMeta), LlamaError> {
        if !matches!(backend, "cuda" | "vulkan" | "rocm" | "metal" | "cpu") {
            return Err(LlamaError::InvalidInput(format!(
                "unsupported llama-server backend: {backend}"
            )));
        }

        let installed_version: Option<String> = {
            let conn = db_conn
                .lock()
                .map_err(|e| LlamaError::Database(e.to_string()))?;
            conn.query_row(
                "SELECT version_tag FROM llama_binaries WHERE backend = ?1",
                [backend],
                |row| row.get(0),
            )
            .optional()?
        };

        let releases = self.fetcher.fetch_recent_releases()?;
        let (release, asset) = select_release_with_asset(
            &releases,
            std::env::consts::OS,
            std::env::consts::ARCH,
            backend,
        )
        .ok_or_else(|| {
            let tags: Vec<&str> = releases
                .iter()
                .take(5)
                .map(|r| r.tag_name.as_str())
                .collect();
            LlamaError::NotFound(format!(
                "no precompiled llama-server asset for {}/{}/{} in recent releases [{}]",
                std::env::consts::OS,
                std::env::consts::ARCH,
                backend,
                tags.join(", ")
            ))
        })?;

        let expected_sha256 = resolve_expected_sha256(self.fetcher.as_ref(), &release, &asset);
        let update_available = installed_version.as_deref() != Some(release.tag_name.as_str());

        let info = LlamaReleaseInfo {
            backend: backend.to_string(),
            version_tag: release.tag_name.clone(),
            asset_name: asset.name.clone(),
            download_url: asset.browser_download_url.clone(),
            expected_sha256,
            size_bytes: asset.size,
            update_available,
        };

        if let Ok(mut guard) = self.cached_release.lock() {
            *guard = Some(info.clone());
        }
        Ok((info, release, asset))
    }

    /// Downloads, SHA-256 verifies, safely extracts (including companion `cudart` runtime DLLs for CUDA),
    /// and registers a hardware-matched `llama-server` binary while publishing live progress updates.
    /// Does NOT hold `db_conn` across network or extraction I/O.
    pub fn install_or_update_binary_shared(
        &self,
        db_conn: &Mutex<Connection>,
        backend: &str,
    ) -> Result<LlamaBinaryRecord, LlamaError> {
        {
            let mut guard = self
                .install_progress
                .lock()
                .map_err(|e| LlamaError::Process(e.to_string()))?;
            if guard.active {
                return Err(LlamaError::Process(
                    "another llama-server binary installation is already in progress".to_string(),
                ));
            }
            *guard = LlamaInstallProgress {
                active: true,
                backend: Some(backend.to_string()),
                version_tag: None,
                stage: "checking".to_string(),
                asset_name: None,
                downloaded_bytes: 0,
                total_bytes: None,
                percent: 0.0,
                speed_bytes_per_sec: None,
                step_index: 1,
                step_count: 1,
                message: None,
            };
        }

        let result = self.run_install_pipeline(db_conn, backend);
        match &result {
            Ok(rec) => {
                self.update_install_progress(|p| {
                    p.active = false;
                    p.stage = "completed".to_string();
                    p.version_tag = Some(rec.version_tag.clone());
                    p.asset_name = Some(rec.asset_name.clone());
                    p.percent = 100.0;
                    p.speed_bytes_per_sec = None;
                    p.message = None;
                });
            }
            Err(err) => {
                self.update_install_progress(|p| {
                    p.active = false;
                    p.stage = "error".to_string();
                    p.speed_bytes_per_sec = None;
                    p.message = Some(err.to_string());
                });
            }
        }
        result
    }

    fn run_install_pipeline(
        &self,
        db_conn: &Mutex<Connection>,
        backend: &str,
    ) -> Result<LlamaBinaryRecord, LlamaError> {
        let (release_info, release_meta, primary_asset) =
            self.resolve_release_and_assets_shared(db_conn, backend)?;
        let expected_sha256 = release_info.expected_sha256.clone().ok_or_else(|| {
            LlamaError::VerificationFailed(format!(
                "refusing unverified download: release {} asset '{}' has no SHA-256 digest",
                release_info.version_tag, release_info.asset_name
            ))
        })?;

        let cudart_asset = if backend == "cuda" {
            select_companion_cudart_asset(&release_meta, &primary_asset)
        } else {
            None
        };
        let step_count = if cudart_asset.is_some() { 2 } else { 1 };

        let backend_dir = self.binaries_dir.join(backend);
        fs::create_dir_all(&backend_dir)?;

        let run_uuid = Uuid::new_v4().simple().to_string();
        let archive_tmp = backend_dir.join(format!(".download-{run_uuid}.tmp"));
        let cudart_tmp = backend_dir.join(format!(".cudart-{run_uuid}.tmp"));
        let staging_dir = backend_dir.join(format!(".staging-{run_uuid}"));
        fs::create_dir_all(&staging_dir)?;

        struct TempCleanup(PathBuf, PathBuf, PathBuf);
        impl Drop for TempCleanup {
            fn drop(&mut self) {
                let _ = fs::remove_file(&self.0);
                let _ = fs::remove_file(&self.1);
                let _ = fs::remove_dir_all(&self.2);
            }
        }
        let _cleanup = TempCleanup(archive_tmp.clone(), cudart_tmp.clone(), staging_dir.clone());

        // Step 1: Download, verify, and extract primary llama-server binary archive
        self.update_install_progress(|p| {
            p.version_tag = Some(release_info.version_tag.clone());
            p.asset_name = Some(release_info.asset_name.clone());
            p.stage = "downloading_binary".to_string();
            p.step_index = 1;
            p.step_count = step_count;
            p.downloaded_bytes = 0;
            p.total_bytes = Some(release_info.size_bytes);
            p.percent = 0.0;
        });

        let progress_arc = Arc::clone(&self.install_progress);
        let on_primary_progress = move |downloaded: u64, total: Option<u64>, speed: Option<f64>| {
            if let Ok(mut p) = progress_arc.lock() {
                p.downloaded_bytes = downloaded;
                p.total_bytes = total;
                p.speed_bytes_per_sec = speed;
                if let Some(t) = total.filter(|&v| v > 0) {
                    p.percent = ((downloaded as f64 / t as f64) * 100.0).clamp(0.0, 100.0);
                }
            }
        };

        let actual_sha256 = self.fetcher.download_to_file(
            &release_info.download_url,
            &archive_tmp,
            Some(release_info.size_bytes),
            &on_primary_progress,
        )?;

        self.update_install_progress(|p| {
            p.stage = "verifying_binary".to_string();
            p.speed_bytes_per_sec = None;
        });
        if !actual_sha256.eq_ignore_ascii_case(&expected_sha256) {
            return Err(LlamaError::VerificationFailed(format!(
                "SHA-256 mismatch for {}: expected {}, got {}",
                release_info.asset_name, expected_sha256, actual_sha256
            )));
        }

        self.update_install_progress(|p| {
            p.stage = "extracting_binary".to_string();
            p.percent = 100.0;
        });
        extract_archive_by_name(&release_info.asset_name, &archive_tmp, &staging_dir)?;

        // Step 2 (CUDA only): Download, verify, and extract matching `cudart` runtime DLLs/SOs
        if let Some(cudart_asset) = cudart_asset {
            let cudart_expected_sha =
                resolve_expected_sha256(self.fetcher.as_ref(), &release_meta, &cudart_asset)
                    .ok_or_else(|| {
                        LlamaError::VerificationFailed(format!(
                            "companion CUDA runtime '{}' has no SHA-256 digest",
                            cudart_asset.name
                        ))
                    })?;

            self.update_install_progress(|p| {
                p.asset_name = Some(cudart_asset.name.clone());
                p.stage = "downloading_cudart".to_string();
                p.step_index = 2;
                p.step_count = step_count;
                p.downloaded_bytes = 0;
                p.total_bytes = Some(cudart_asset.size);
                p.percent = 0.0;
                p.speed_bytes_per_sec = None;
            });

            let progress_arc = Arc::clone(&self.install_progress);
            let on_cudart_progress =
                move |downloaded: u64, total: Option<u64>, speed: Option<f64>| {
                    if let Ok(mut p) = progress_arc.lock() {
                        p.downloaded_bytes = downloaded;
                        p.total_bytes = total;
                        p.speed_bytes_per_sec = speed;
                        if let Some(t) = total.filter(|&v| v > 0) {
                            p.percent = ((downloaded as f64 / t as f64) * 100.0).clamp(0.0, 100.0);
                        }
                    }
                };

            let cudart_actual_sha = self.fetcher.download_to_file(
                &cudart_asset.browser_download_url,
                &cudart_tmp,
                Some(cudart_asset.size),
                &on_cudart_progress,
            )?;

            self.update_install_progress(|p| {
                p.stage = "verifying_cudart".to_string();
                p.speed_bytes_per_sec = None;
            });
            if !cudart_actual_sha.eq_ignore_ascii_case(&cudart_expected_sha) {
                return Err(LlamaError::VerificationFailed(format!(
                    "SHA-256 mismatch for {}: expected {}, got {}",
                    cudart_asset.name, cudart_expected_sha, cudart_actual_sha
                )));
            }

            self.update_install_progress(|p| {
                p.stage = "extracting_cudart".to_string();
                p.percent = 100.0;
            });
            extract_archive_by_name(&cudart_asset.name, &cudart_tmp, &staging_dir)?;
        }

        self.update_install_progress(|p| {
            p.stage = "finalizing".to_string();
            p.percent = 100.0;
            p.speed_bytes_per_sec = None;
        });

        let staged_binary = find_llama_server_binary(&staging_dir).ok_or_else(|| {
            LlamaError::Archive(format!(
                "archive {} does not contain llama-server binary",
                release_info.asset_name
            ))
        })?;
        let rel_binary = staged_binary
            .strip_prefix(&staging_dir)
            .map_err(|e| LlamaError::Archive(e.to_string()))?
            .to_path_buf();

        let safe_version_dir: String = release_info
            .version_tag
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let final_dir = backend_dir.join(&safe_version_dir);
        if final_dir.exists() {
            fs::remove_dir_all(&final_dir)?;
        }
        fs::rename(&staging_dir, &final_dir)?;

        let final_binary = final_dir.join(rel_binary);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&final_binary)?.permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&final_binary, perms)?;
        }

        let final_binary_str = final_binary.display().to_string();

        let record = {
            let mut conn = db_conn
                .lock()
                .map_err(|e| LlamaError::Database(e.to_string()))?;
            let existed: bool = conn.query_row(
                "SELECT COUNT(*) FROM llama_binaries WHERE backend = ?1",
                [backend],
                |row| row.get::<_, i64>(0),
            )? > 0;
            let tx = conn.transaction()?;
            tx.execute(
                "INSERT INTO llama_binaries (backend, version_tag, asset_name, binary_path, sha256)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(backend) DO UPDATE SET
                   version_tag = excluded.version_tag,
                   asset_name = excluded.asset_name,
                   binary_path = excluded.binary_path,
                   sha256 = excluded.sha256,
                   updated_at = datetime('now')",
                rusqlite::params![
                    backend,
                    &release_info.version_tag,
                    &release_info.asset_name,
                    &final_binary_str,
                    &actual_sha256
                ],
            )?;
            let action = if existed {
                "llama.binary.update"
            } else {
                "llama.binary.install"
            };
            db::record_audit_log(
                &tx,
                "user",
                action,
                Some(&release_info.asset_name),
                "ok",
                Some(&format!(
                    "backend={backend};version={};sha256={}",
                    release_info.version_tag,
                    &actual_sha256[..16]
                )),
            )?;
            tx.commit()?;
            load_binary_by_backend(&conn, backend)?
                .ok_or_else(|| LlamaError::NotFound(backend.to_string()))?
        };

        if let Ok(mut guard) = self.cached_release.lock() {
            if let Some(ref mut cached) = *guard {
                if cached.backend == backend && cached.version_tag == record.version_tag {
                    cached.update_available = false;
                }
            }
        }

        Ok(record)
    }

    // -------------------------------------------------------------------------
    // Per-Model Slot Configuration CRUD
    // -------------------------------------------------------------------------

    pub fn list_model_configs(
        &self,
        conn: &Connection,
    ) -> Result<Vec<LlamaModelConfig>, LlamaError> {
        let mut stmt = conn.prepare(
            "SELECT id, name, role, model_path, backend, ctx_size, n_gpu_layers, flash_attn,
                    kv_cache_type_k, kv_cache_type_v, prompt_caching, chat_template,
                    sampling_preset, temperature, top_p, top_k, repeat_penalty, parallel_slots,
                    port, repo_id, quant_tag, vram_budget_pct, gpu_memory_mode, vision_enabled,
                    mmproj_path, speculative_decoding, batch_size, ubatch_size, tensor_parallelism,
                    reasoning_budget, reasoning_budget_message, mmap_mode, checkpoints, cache_ram_mb,
                    extra_args, always_load_with_settings, target_tab, assigned_modules_json,
                    created_at, updated_at
             FROM llama_model_configs
             ORDER BY created_at ASC, rowid ASC",
        )?;
        let rows = stmt.query_map([], map_model_config_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn upsert_model_config(
        &self,
        conn: &mut Connection,
        input: LlamaModelConfigInput,
    ) -> Result<LlamaModelConfig, LlamaError> {
        input.validate()?;
        let normalized_name = input.name.trim().to_string();
        let normalized_path = input.model_path.trim().to_string();
        let normalized_tpl = input
            .chat_template
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        let normalized_extra = input
            .extra_args
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        let normalized_rb_msg = input
            .reasoning_budget_message
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        let id = input
            .id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| Uuid::new_v4().to_string());

        if !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        {
            return Err(LlamaError::InvalidInput(
                "model config id may only contain alphanumeric, '-' or '_' characters".to_string(),
            ));
        }

        let assigned_modules_json = serde_json::to_string(&input.assigned_modules)
            .unwrap_or_else(|_| "[\"chats\"]".to_string());

        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO llama_model_configs (
                id, name, role, model_path, backend, ctx_size, n_gpu_layers, flash_attn,
                kv_cache_type_k, kv_cache_type_v, prompt_caching, chat_template,
                sampling_preset, temperature, top_p, top_k, repeat_penalty, parallel_slots, port,
                repo_id, quant_tag, vram_budget_pct, gpu_memory_mode, vision_enabled, mmproj_path,
                speculative_decoding, batch_size, ubatch_size, tensor_parallelism,
                reasoning_budget, reasoning_budget_message, mmap_mode, checkpoints, cache_ram_mb,
                extra_args, always_load_with_settings, target_tab, assigned_modules_json
             ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19,
                ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32, ?33, ?34, ?35, ?36, ?37, ?38
             )
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                role = excluded.role,
                model_path = excluded.model_path,
                backend = excluded.backend,
                ctx_size = excluded.ctx_size,
                n_gpu_layers = excluded.n_gpu_layers,
                flash_attn = excluded.flash_attn,
                kv_cache_type_k = excluded.kv_cache_type_k,
                kv_cache_type_v = excluded.kv_cache_type_v,
                prompt_caching = excluded.prompt_caching,
                chat_template = excluded.chat_template,
                sampling_preset = excluded.sampling_preset,
                temperature = excluded.temperature,
                top_p = excluded.top_p,
                top_k = excluded.top_k,
                repeat_penalty = excluded.repeat_penalty,
                parallel_slots = excluded.parallel_slots,
                port = excluded.port,
                repo_id = excluded.repo_id,
                quant_tag = excluded.quant_tag,
                vram_budget_pct = excluded.vram_budget_pct,
                gpu_memory_mode = excluded.gpu_memory_mode,
                vision_enabled = excluded.vision_enabled,
                mmproj_path = excluded.mmproj_path,
                speculative_decoding = excluded.speculative_decoding,
                batch_size = excluded.batch_size,
                ubatch_size = excluded.ubatch_size,
                tensor_parallelism = excluded.tensor_parallelism,
                reasoning_budget = excluded.reasoning_budget,
                reasoning_budget_message = excluded.reasoning_budget_message,
                mmap_mode = excluded.mmap_mode,
                checkpoints = excluded.checkpoints,
                cache_ram_mb = excluded.cache_ram_mb,
                extra_args = excluded.extra_args,
                always_load_with_settings = excluded.always_load_with_settings,
                target_tab = excluded.target_tab,
                assigned_modules_json = excluded.assigned_modules_json,
                updated_at = datetime('now')",
            rusqlite::params![
                &id,
                &normalized_name,
                &input.role,
                &normalized_path,
                &input.backend,
                i64::from(input.ctx_size),
                i64::from(input.n_gpu_layers),
                &input.flash_attn,
                &input.kv_cache_type_k,
                &input.kv_cache_type_v,
                i64::from(input.prompt_caching),
                &normalized_tpl,
                &input.sampling_preset,
                input.temperature,
                input.top_p,
                i64::from(input.top_k),
                input.repeat_penalty,
                i64::from(input.parallel_slots),
                input.port.map(i64::from),
                &input.repo_id,
                &input.quant_tag,
                i64::from(input.vram_budget_pct),
                &input.gpu_memory_mode,
                i64::from(input.vision_enabled),
                &input.mmproj_path,
                &input.speculative_decoding,
                input.batch_size.map(i64::from),
                input.ubatch_size.map(i64::from),
                i64::from(input.tensor_parallelism),
                input.reasoning_budget.map(i64::from),
                &normalized_rb_msg,
                &input.mmap_mode,
                input.checkpoints.map(i64::from),
                input.cache_ram_mb.map(i64::from),
                &normalized_extra,
                i64::from(input.always_load_with_settings),
                &input.target_tab,
                &assigned_modules_json,
            ],
        )?;
        db::record_audit_log(
            &tx,
            "user",
            "llama.config.upsert",
            Some(&normalized_name),
            "ok",
            Some(&format!(
                "role={};ctx={};ngl={};fa={};kv={}/{};preset={}",
                input.role,
                input.ctx_size,
                input.n_gpu_layers,
                input.flash_attn,
                input.kv_cache_type_k,
                input.kv_cache_type_v,
                input.sampling_preset
            )),
        )?;
        tx.commit()?;

        load_model_config_by_id(conn, &id)?.ok_or(LlamaError::NotFound(id))
    }

    pub fn delete_model_config(
        &self,
        conn: &mut Connection,
        config_id: &str,
    ) -> Result<(), LlamaError> {
        // Ensure any running slot for this model config is cleanly stopped first
        let _ = self.stop_slot_internal(config_id);
        let existing = load_model_config_by_id(conn, config_id)?
            .ok_or_else(|| LlamaError::NotFound(config_id.to_string()))?;
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM llama_model_configs WHERE id = ?1", [config_id])?;
        db::record_audit_log(
            &tx,
            "user",
            "llama.config.delete",
            Some(&existing.name),
            "ok",
            Some(&existing.role),
        )?;
        tx.commit()?;
        let tpl_path = self
            .binaries_dir
            .join("templates")
            .join(format!("{config_id}.jinja"));
        let _ = fs::remove_file(tpl_path);
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Multi-Slot Process Supervision (Concurrent Chat + Embedding Slots)
    // -------------------------------------------------------------------------

    /// Starts a `llama-server` process for `config_id` using the installed hardware-matched binary.
    pub fn start_slot(
        &self,
        conn: &Connection,
        scrubber: Arc<SecretScrubber>,
        telemetry: &HardwareTelemetry,
        preferred_setting: &str,
        config_id: &str,
    ) -> Result<LlamaSlotStatus, LlamaError> {
        let config = load_model_config_by_id(conn, config_id)?
            .ok_or_else(|| LlamaError::NotFound(config_id.to_string()))?;

        let model_file = Path::new(&config.model_path);
        if !model_file.is_file() {
            return Err(LlamaError::NotFound(format!(
                "GGUF model file does not exist: {}",
                config.model_path
            )));
        }

        let resolved_backend = if config.backend == "auto" {
            let (rec, _) = recommend_backend_from_telemetry(
                telemetry,
                std::env::consts::OS,
                preferred_setting,
            );
            rec
        } else {
            config.backend.clone()
        };

        let binary_record = load_binary_by_backend(conn, &resolved_backend)?
            .or_else(|| list_installed_binaries(conn).ok()?.into_iter().find(|b| b.exists_on_disk))
            .ok_or_else(|| {
                LlamaError::NotFound(format!(
                    "no installed llama-server binary for backend '{resolved_backend}'; install one in the Models tab first"
                ))
            })?;

        if !Path::new(&binary_record.binary_path).is_file() {
            return Err(LlamaError::NotFound(format!(
                "installed llama-server binary missing on disk: {}",
                binary_record.binary_path
            )));
        }

        let template_path = if let Some(ref tpl_content) = config.chat_template {
            let tpl_dir = self.binaries_dir.join("templates");
            fs::create_dir_all(&tpl_dir)?;
            let p = tpl_dir.join(format!("{}.jinja", config.id));
            fs::write(&p, tpl_content)?;
            Some(p)
        } else {
            None
        };

        let port = self.allocate_slot_port(config.port)?;
        let args = build_llama_server_args(&config, port, template_path.as_deref());
        let status = self.spawn_slot_process(
            &config,
            &binary_record.backend,
            Path::new(&binary_record.binary_path),
            &args,
            port,
            scrubber,
            telemetry,
        )?;

        db::record_audit_log(
            conn,
            "user",
            "llama.slot.start",
            Some(&config.name),
            "ok",
            Some(&format!(
                "role={};backend={};port={};pid={:?}",
                config.role, binary_record.backend, port, status.pid
            )),
        )?;

        Ok(status)
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_slot_process(
        &self,
        config: &LlamaModelConfig,
        resolved_backend: &str,
        executable: &Path,
        args: &[String],
        port: u16,
        scrubber: Arc<SecretScrubber>,
        telemetry: &HardwareTelemetry,
    ) -> Result<LlamaSlotStatus, LlamaError> {
        let mut slots = self
            .slots
            .lock()
            .map_err(|e| LlamaError::Process(e.to_string()))?;

        if let Some(existing) = slots.get_mut(&config.id) {
            if existing.child.try_wait().ok().flatten().is_none() {
                return Err(LlamaError::Process(format!(
                    "slot '{}' is already running on port {}",
                    config.name, existing.port
                )));
            }
            slots.remove(&config.id);
        }

        if slots.values().any(|s| s.port == port) {
            return Err(LlamaError::Process(format!(
                "port {port} is already allocated to another active llama-server slot"
            )));
        }

        let mut cmd = Command::new(executable);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd.spawn().map_err(|e| {
            LlamaError::Process(format!(
                "failed to spawn llama-server ({}): {e}",
                executable.display()
            ))
        })?;

        let pid = child.id();
        let logs = Arc::new(Mutex::new(VecDeque::with_capacity(MAX_SLOT_LOG_LINES)));
        let metrics = Arc::new(Mutex::new(LlamaSlotMetrics {
            kv_cache_total_tokens: u64::from(config.ctx_size),
            ..LlamaSlotMetrics::default()
        }));

        if let Some(stdout) = child.stdout.take() {
            spawn_log_reader(
                stdout,
                Arc::clone(&logs),
                Arc::clone(&metrics),
                Arc::clone(&scrubber),
            );
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_log_reader(stderr, Arc::clone(&logs), Arc::clone(&metrics), scrubber);
        }

        let started_at_epoch_ms = now_epoch_ms();
        let managed = ManagedSlot {
            config_id: config.id.clone(),
            name: config.name.clone(),
            role: config.role.clone(),
            backend: resolved_backend.to_string(),
            ctx_size: u64::from(config.ctx_size),
            port,
            pid,
            started_at_epoch_ms,
            child,
            logs,
            metrics,
            last_error: None,
        };

        let snapshot = build_slot_status(&managed, "running", telemetry);
        slots.insert(config.id.clone(), managed);
        Ok(snapshot)
    }

    /// Stops a single running `llama-server` slot cleanly and logs `llama.slot.stop`.
    pub fn stop_slot(&self, conn: &Connection, config_id: &str) -> Result<bool, LlamaError> {
        let stopped_name = self.stop_slot_internal(config_id)?;
        if let Some(name) = stopped_name {
            db::record_audit_log(
                conn,
                "user",
                "llama.slot.stop",
                Some(&name),
                "ok",
                Some(config_id),
            )?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Cleanly terminates all running `llama-server` slots (called on user Stop All & app Exit).
    pub fn stop_all_slots(&self, conn: Option<&Connection>) -> usize {
        let count = self.stop_all_slots_internal();
        if count > 0 {
            if let Some(c) = conn {
                let _ = db::record_audit_log(
                    c,
                    "user",
                    "llama.slot.stop_all",
                    None,
                    "ok",
                    Some(&format!("stopped={count}")),
                );
            }
        }
        count
    }

    fn stop_slot_internal(&self, config_id: &str) -> Result<Option<String>, LlamaError> {
        let mut slots = self
            .slots
            .lock()
            .map_err(|e| LlamaError::Process(e.to_string()))?;
        let Some(mut slot) = slots.remove(config_id) else {
            return Ok(None);
        };
        let _ = slot.child.kill();
        let _ = slot.child.wait();
        Ok(Some(slot.name))
    }

    fn stop_all_slots_internal(&self) -> usize {
        let Ok(mut slots) = self.slots.lock() else {
            return 0;
        };
        let count = slots.len();
        for (_, mut slot) in slots.drain() {
            let _ = slot.child.kill();
            let _ = slot.child.wait();
        }
        count
    }

    /// Returns status, live `tok/s` / KV-cache / VRAM telemetry, and recent logs for all configured slots
    /// without holding `db_conn` across HTTP `/health` or `/metrics` probes.
    pub fn list_slots_shared(
        &self,
        db_conn: &Mutex<Connection>,
        telemetry: &HardwareTelemetry,
        probe_http_metrics: bool,
    ) -> Result<Vec<LlamaSlotStatus>, LlamaError> {
        let (configs, preferred_setting) = {
            let conn = db_conn
                .lock()
                .map_err(|e| LlamaError::Database(e.to_string()))?;
            let settings = db::get_app_settings(&conn)?;
            let cfgs = self.list_model_configs(&conn)?;
            (cfgs, settings.compute_backend)
        };
        self.list_slots_for_configs(configs, telemetry, &preferred_setting, probe_http_metrics)
    }

    /// Returns status, live `tok/s` / KV-cache / VRAM telemetry, and recent logs for all configured slots.
    pub fn list_slots(
        &self,
        conn: &Connection,
        telemetry: &HardwareTelemetry,
        preferred_setting: &str,
        probe_http_metrics: bool,
    ) -> Result<Vec<LlamaSlotStatus>, LlamaError> {
        let configs = self.list_model_configs(conn)?;
        self.list_slots_for_configs(configs, telemetry, preferred_setting, probe_http_metrics)
    }

    fn list_slots_for_configs(
        &self,
        configs: Vec<LlamaModelConfig>,
        telemetry: &HardwareTelemetry,
        preferred_setting: &str,
        probe_http_metrics: bool,
    ) -> Result<Vec<LlamaSlotStatus>, LlamaError> {
        let (rec_backend, _) =
            recommend_backend_from_telemetry(telemetry, std::env::consts::OS, preferred_setting);

        // Snapshot active ports/ctx_size without holding mutex during HTTP `/metrics` probes
        let active_probes: Vec<(String, u16, u64, Arc<Mutex<LlamaSlotMetrics>>)> = {
            let mut slots = self
                .slots
                .lock()
                .map_err(|e| LlamaError::Process(e.to_string()))?;
            let mut list = Vec::new();
            for slot in slots.values_mut() {
                if let Ok(Some(exit_status)) = slot.child.try_wait() {
                    if !exit_status.success() {
                        slot.last_error = Some(format!("exited with {exit_status}"));
                    }
                } else {
                    list.push((
                        slot.config_id.clone(),
                        slot.port,
                        slot.ctx_size,
                        Arc::clone(&slot.metrics),
                    ));
                }
            }
            list
        };

        if probe_http_metrics && !active_probes.is_empty() {
            if let Ok(client) = reqwest::Client::builder()
                .timeout(Duration::from_millis(400))
                .build()
            {
                if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    rt.block_on(async {
                        for (_id, port, ctx_total, metrics_arc) in &active_probes {
                            let health_url = format!("http://127.0.0.1:{port}/health");
                            let metrics_url = format!("http://127.0.0.1:{port}/metrics");
                            let health_ok = client
                                .get(&health_url)
                                .send()
                                .await
                                .is_ok_and(|r| r.status().is_success());
                            let metrics_body = match client.get(&metrics_url).send().await {
                                Ok(resp) if resp.status().is_success() => resp.text().await.ok(),
                                _ => None,
                            };
                            if let Ok(mut m) = metrics_arc.lock() {
                                m.health_ok = health_ok;
                                if let Some(body) = metrics_body {
                                    parse_llama_prometheus_metrics(&body, *ctx_total, &mut m);
                                }
                            }
                        }
                    });
                }
            }
        }

        let mut slots = self
            .slots
            .lock()
            .map_err(|e| LlamaError::Process(e.to_string()))?;

        let mut result = Vec::with_capacity(configs.len());
        for cfg in configs {
            if let Some(slot) = slots.get_mut(&cfg.id) {
                let state = match slot.child.try_wait() {
                    Ok(None) => "running",
                    Ok(Some(st)) if st.success() => "stopped",
                    Ok(Some(st)) => {
                        slot.last_error = Some(format!("exited with {st}"));
                        "error"
                    }
                    Err(e) => {
                        slot.last_error = Some(e.to_string());
                        "error"
                    }
                };
                result.push(build_slot_status(slot, state, telemetry));
            } else {
                let resolved_backend = if cfg.backend == "auto" {
                    rec_backend.clone()
                } else {
                    cfg.backend.clone()
                };
                let (vram_used_mb, vram_total_mb) = extract_primary_vram(telemetry);
                result.push(LlamaSlotStatus {
                    config_id: cfg.id,
                    name: cfg.name,
                    role: cfg.role,
                    backend: resolved_backend,
                    state: "stopped".to_string(),
                    port: cfg.port,
                    pid: None,
                    endpoint_url: None,
                    started_at_epoch_ms: None,
                    last_error: None,
                    metrics: LlamaSlotMetrics {
                        kv_cache_total_tokens: u64::from(cfg.ctx_size),
                        vram_used_mb,
                        vram_total_mb,
                        ..LlamaSlotMetrics::default()
                    },
                    recent_logs: Vec::new(),
                });
            }
        }
        Ok(result)
    }

    pub fn get_slot_logs(&self, config_id: &str) -> Result<Vec<String>, LlamaError> {
        let slots = self
            .slots
            .lock()
            .map_err(|e| LlamaError::Process(e.to_string()))?;
        let Some(slot) = slots.get(config_id) else {
            return Ok(Vec::new());
        };
        let logs = slot
            .logs
            .lock()
            .map(|q| q.iter().cloned().collect())
            .unwrap_or_default();
        Ok(logs)
    }

    fn allocate_slot_port(&self, requested: Option<u16>) -> Result<u16, LlamaError> {
        if let Some(p) = requested {
            return Ok(p);
        }
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| LlamaError::Process(format!("failed to bind free local port: {e}")))?;
        Ok(listener
            .local_addr()
            .map_err(|e| LlamaError::Process(e.to_string()))?
            .port())
    }
}

fn spawn_log_reader<R: Read + Send + 'static>(
    reader: R,
    logs: Arc<Mutex<VecDeque<String>>>,
    metrics: Arc<Mutex<LlamaSlotMetrics>>,
    scrubber: Arc<SecretScrubber>,
) {
    std::thread::spawn(move || {
        let buf = BufReader::new(reader);
        for line in buf.lines().map_while(Result::ok) {
            let safe_line = scrubber.scrub(&line).scrubbed_text;
            if let Ok(mut m) = metrics.lock() {
                parse_llama_log_line_metrics(&safe_line, &mut m);
            }
            if let Ok(mut q) = logs.lock() {
                if q.len() >= MAX_SLOT_LOG_LINES {
                    q.pop_front();
                }
                q.push_back(safe_line);
            }
        }
    });
}

fn extract_primary_vram(telemetry: &HardwareTelemetry) -> (Option<u64>, Option<u64>) {
    telemetry
        .gpus
        .first()
        .map(|g| {
            (
                g.vram_used_mb.map(|v| v.max(0.0).round() as u64),
                g.vram_total_mb.map(|v| v.max(0.0).round() as u64),
            )
        })
        .unwrap_or((None, None))
}

fn build_slot_status(
    slot: &ManagedSlot,
    state: &str,
    telemetry: &HardwareTelemetry,
) -> LlamaSlotStatus {
    let mut metrics = slot.metrics.lock().map(|m| m.clone()).unwrap_or_default();
    let (vram_used_mb, vram_total_mb) = extract_primary_vram(telemetry);
    metrics.vram_used_mb = vram_used_mb;
    metrics.vram_total_mb = vram_total_mb;
    let recent_logs = slot
        .logs
        .lock()
        .map(|q| q.iter().cloned().collect())
        .unwrap_or_default();
    LlamaSlotStatus {
        config_id: slot.config_id.clone(),
        name: slot.name.clone(),
        role: slot.role.clone(),
        backend: slot.backend.clone(),
        state: state.to_string(),
        port: Some(slot.port),
        pid: if state == "running" {
            Some(slot.pid)
        } else {
            None
        },
        endpoint_url: if state == "running" {
            Some(format!("http://127.0.0.1:{}", slot.port))
        } else {
            None
        },
        started_at_epoch_ms: Some(slot.started_at_epoch_ms),
        last_error: slot.last_error.clone(),
        metrics,
        recent_logs,
    }
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn list_installed_binaries(conn: &Connection) -> Result<Vec<LlamaBinaryRecord>, LlamaError> {
    let mut stmt = conn.prepare(
        "SELECT backend, version_tag, asset_name, binary_path, sha256, installed_at, updated_at
         FROM llama_binaries
         ORDER BY backend ASC",
    )?;
    let rows = stmt.query_map([], map_binary_row)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

fn load_binary_by_backend(
    conn: &Connection,
    backend: &str,
) -> Result<Option<LlamaBinaryRecord>, LlamaError> {
    conn.query_row(
        "SELECT backend, version_tag, asset_name, binary_path, sha256, installed_at, updated_at
         FROM llama_binaries
         WHERE backend = ?1",
        [backend],
        map_binary_row,
    )
    .optional()
    .map_err(LlamaError::from)
}

fn map_binary_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<LlamaBinaryRecord> {
    let binary_path: String = row.get(3)?;
    let exists_on_disk = Path::new(&binary_path).is_file();
    Ok(LlamaBinaryRecord {
        backend: row.get(0)?,
        version_tag: row.get(1)?,
        asset_name: row.get(2)?,
        binary_path,
        sha256: row.get(4)?,
        installed_at: row.get(5)?,
        updated_at: row.get(6)?,
        exists_on_disk,
    })
}

fn load_model_config_by_id(
    conn: &Connection,
    id: &str,
) -> Result<Option<LlamaModelConfig>, LlamaError> {
    conn.query_row(
        "SELECT id, name, role, model_path, backend, ctx_size, n_gpu_layers, flash_attn,
                kv_cache_type_k, kv_cache_type_v, prompt_caching, chat_template,
                sampling_preset, temperature, top_p, top_k, repeat_penalty, parallel_slots,
                port, repo_id, quant_tag, vram_budget_pct, gpu_memory_mode, vision_enabled,
                mmproj_path, speculative_decoding, batch_size, ubatch_size, tensor_parallelism,
                reasoning_budget, reasoning_budget_message, mmap_mode, checkpoints, cache_ram_mb,
                extra_args, always_load_with_settings, target_tab, assigned_modules_json,
                created_at, updated_at
         FROM llama_model_configs
         WHERE id = ?1",
        [id],
        map_model_config_row,
    )
    .optional()
    .map_err(LlamaError::from)
}

fn map_model_config_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<LlamaModelConfig> {
    let prompt_caching_int: i64 = row.get(10)?;
    let port_opt: Option<i64> = row.get(18)?;
    let assigned_modules_json: String = row.get(37)?;
    let assigned_modules: Vec<String> =
        serde_json::from_str(&assigned_modules_json).unwrap_or_else(|_| vec!["chats".to_string()]);
    Ok(LlamaModelConfig {
        id: row.get(0)?,
        name: row.get(1)?,
        role: row.get(2)?,
        model_path: row.get(3)?,
        backend: row.get(4)?,
        ctx_size: row.get::<_, i64>(5)? as u32,
        n_gpu_layers: row.get::<_, i64>(6)? as i32,
        flash_attn: row.get(7)?,
        kv_cache_type_k: row.get(8)?,
        kv_cache_type_v: row.get(9)?,
        prompt_caching: prompt_caching_int != 0,
        chat_template: row.get(11)?,
        sampling_preset: row.get(12)?,
        temperature: row.get(13)?,
        top_p: row.get(14)?,
        top_k: row.get::<_, i64>(15)? as u32,
        repeat_penalty: row.get(16)?,
        parallel_slots: row.get::<_, i64>(17)? as u32,
        port: port_opt.map(|p| p as u16),
        repo_id: row.get(19)?,
        quant_tag: row.get(20)?,
        vram_budget_pct: row.get::<_, i64>(21)? as u32,
        gpu_memory_mode: row.get(22)?,
        vision_enabled: row.get::<_, i64>(23)? != 0,
        mmproj_path: row.get(24)?,
        speculative_decoding: row.get(25)?,
        batch_size: row.get::<_, Option<i64>>(26)?.map(|v| v as u32),
        ubatch_size: row.get::<_, Option<i64>>(27)?.map(|v| v as u32),
        tensor_parallelism: row.get::<_, i64>(28)? != 0,
        reasoning_budget: row.get::<_, Option<i64>>(29)?.map(|v| v as i32),
        reasoning_budget_message: row.get(30)?,
        mmap_mode: row.get(31)?,
        checkpoints: row.get::<_, Option<i64>>(32)?.map(|v| v as u32),
        cache_ram_mb: row.get::<_, Option<i64>>(33)?.map(|v| v as u32),
        extra_args: row.get(34)?,
        always_load_with_settings: row.get::<_, i64>(35)? != 0,
        target_tab: row.get(36)?,
        assigned_modules,
        created_at: row.get(38)?,
        updated_at: row.get(39)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::GpuTelemetry;
    use zip::write::SimpleFileOptions;

    fn sample_telemetry(gpu_name: Option<&str>) -> HardwareTelemetry {
        HardwareTelemetry {
            cpu_usage_percent: 12.0,
            cpu_temperature_celsius: Some(48.0),
            cpu_temperature_source: Some("hwinfo".to_string()),
            ram_used_mb: 8192.0,
            ram_total_mb: 32768.0,
            gpus: gpu_name
                .map(|name| {
                    vec![GpuTelemetry {
                        name: name.to_string(),
                        utilization_percent: Some(15.0),
                        vram_used_mb: Some(4096.0),
                        vram_total_mb: Some(12288.0),
                        temperature_celsius: Some(52.0),
                        source: "nvidia-smi".to_string(),
                    }]
                })
                .unwrap_or_default(),
            sampled_at_epoch_ms: 1733200000000,
        }
    }

    fn build_test_zip(entries: &[(&str, &[u8])]) -> (Vec<u8>, String) {
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut cursor);
            let opts = SimpleFileOptions::default();
            for (name, content) in entries {
                zw.start_file(*name, opts).unwrap();
                zw.write_all(content).unwrap();
            }
            zw.finish().unwrap();
        }
        let bytes = cursor.into_inner();
        let sha = hex::encode(Sha256::digest(&bytes));
        (bytes, sha)
    }

    struct MockReleaseFetcher {
        releases: Vec<ReleaseCatalogMeta>,
        archives_by_url: HashMap<String, Vec<u8>>,
    }

    impl ReleaseFetcher for MockReleaseFetcher {
        fn fetch_recent_releases(&self) -> Result<Vec<ReleaseCatalogMeta>, LlamaError> {
            Ok(self.releases.clone())
        }

        fn fetch_text(&self, _url: &str) -> Result<String, LlamaError> {
            Ok(String::new())
        }

        fn download_to_file(
            &self,
            url: &str,
            dest: &Path,
            expected_total: Option<u64>,
            on_progress: DownloadProgressCallback<'_>,
        ) -> Result<String, LlamaError> {
            let bytes = self
                .archives_by_url
                .get(url)
                .ok_or_else(|| LlamaError::Network(format!("unexpected test URL: {url}")))?;
            let total = expected_total.or(Some(bytes.len() as u64));
            on_progress(0, total, None);
            fs::write(dest, bytes)?;
            on_progress(bytes.len() as u64, total, Some(10_000_000.0));
            Ok(hex::encode(Sha256::digest(bytes)))
        }
    }

    struct TestEnv {
        base: PathBuf,
        data_dir: PathBuf,
        db_conn: Mutex<Connection>,
    }

    impl TestEnv {
        fn new(name: &str) -> Self {
            let base =
                std::env::temp_dir().join(format!("myagent_llama_{name}_{}", Uuid::new_v4()));
            let data_dir = base.join(".myagent");
            fs::create_dir_all(&data_dir).unwrap();
            let conn = db::init_database(&data_dir.join("myagent.db")).unwrap();
            Self {
                base,
                data_dir,
                db_conn: Mutex::new(conn),
            }
        }
    }

    impl Drop for TestEnv {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    #[test]
    fn matches_hardware_backends_and_release_assets_for_all_platforms() {
        assert_eq!(
            recommend_backend_from_telemetry(
                &sample_telemetry(Some("NVIDIA GeForce RTX 4070")),
                "windows",
                "auto"
            )
            .0,
            "cuda"
        );
        assert_eq!(
            supported_backends_for_hardware(
                &sample_telemetry(Some("NVIDIA GeForce RTX 4070")),
                "windows"
            ),
            vec!["cuda", "vulkan", "cpu"]
        );
        assert_eq!(
            supported_backends_for_hardware(
                &sample_telemetry(Some("AMD Radeon RX 7900 XTX")),
                "windows"
            ),
            vec!["rocm", "vulkan", "cpu"]
        );
        assert_eq!(
            supported_backends_for_hardware(
                &sample_telemetry(Some("Intel Arc A770")),
                "windows"
            ),
            vec!["vulkan", "cpu"]
        );
        assert_eq!(
            supported_backends_for_hardware(
                &sample_telemetry(Some("Apple M4 Max")),
                "macos"
            ),
            vec!["metal", "cpu"]
        );
        assert_eq!(
            supported_backends_for_hardware(&sample_telemetry(None), "windows"),
            vec!["cpu"]
        );
        assert_eq!(
            recommend_backend_from_telemetry(
                &sample_telemetry(Some("AMD Radeon RX 7900 XTX")),
                "windows",
                "auto"
            )
            .0,
            "rocm"
        );
        assert_eq!(
            recommend_backend_from_telemetry(&sample_telemetry(None), "macos", "auto").0,
            "metal"
        );
        assert_eq!(
            recommend_backend_from_telemetry(&sample_telemetry(None), "windows", "auto").0,
            "cpu"
        );

        let source_only = ReleaseCatalogMeta {
            tag_name: "v1.1.0".to_string(),
            draft: false,
            assets: vec![],
        };
        let release = ReleaseCatalogMeta {
            tag_name: "b12973".to_string(),
            draft: false,
            assets: vec![
                ReleaseAssetMeta {
                    name: "cudart-llama-bin-win-cuda-12.4-x64.zip".to_string(),
                    browser_download_url: "https://github.com/ggml-org/llama.cpp/releases/download/b12973/cudart-llama-bin-win-cuda-12.4-x64.zip".to_string(),
                    size: 391_000_000,
                    digest: None,
                },
                ReleaseAssetMeta {
                    name: "llama-b12973-bin-win-cuda-12.4-x64.zip".to_string(),
                    browser_download_url: "https://github.com/ggml-org/llama.cpp/releases/download/b12973/llama-b12973-bin-win-cuda-12.4-x64.zip".to_string(),
                    size: 375_000_000,
                    digest: None,
                },
                ReleaseAssetMeta {
                    name: "llama-b12973-bin-win-vulkan-x64.zip".to_string(),
                    browser_download_url: "https://github.com/ggml-org/llama.cpp/releases/download/b12973/llama-b12973-bin-win-vulkan-x64.zip".to_string(),
                    size: 40_000_000,
                    digest: None,
                },
                ReleaseAssetMeta {
                    name: "llama-b12973-bin-win-rocm-10.0-x64.zip".to_string(),
                    browser_download_url: "https://github.com/ggml-org/llama.cpp/releases/download/b12973/llama-b12973-bin-win-rocm-10.0-x64.zip".to_string(),
                    size: 314_000_000,
                    digest: None,
                },
                ReleaseAssetMeta {
                    name: "llama-b12973-bin-win-cpu-x64.zip".to_string(),
                    browser_download_url: "https://github.com/ggml-org/llama.cpp/releases/download/b12973/llama-b12973-bin-win-cpu-x64.zip".to_string(),
                    size: 25_000_000,
                    digest: None,
                },
                ReleaseAssetMeta {
                    name: "llama-b12973-bin-macos-arm64.tar.gz".to_string(),
                    browser_download_url: "https://github.com/ggml-org/llama.cpp/releases/download/b12973/llama-b12973-bin-macos-arm64.tar.gz".to_string(),
                    size: 17_000_000,
                    digest: None,
                },
            ],
        };

        // Must skip source-only `v1.1.0` and select `b12973` + companion `cudart` runtime
        let (picked_rel, cuda_asset) =
            select_release_with_asset(&[source_only, release.clone()], "windows", "x86_64", "cuda")
                .unwrap();
        assert_eq!(picked_rel.tag_name, "b12973");
        assert!(cuda_asset.name.contains("cuda-12.4"));
        let companion = select_companion_cudart_asset(&picked_rel, &cuda_asset).unwrap();
        assert_eq!(companion.name, "cudart-llama-bin-win-cuda-12.4-x64.zip");

        assert!(
            select_release_asset(&release, "windows", "x86_64", "vulkan")
                .unwrap()
                .name
                .contains("vulkan")
        );
        assert!(select_release_asset(&release, "windows", "x86_64", "rocm")
            .unwrap()
            .name
            .contains("rocm"));
        assert!(select_release_asset(&release, "windows", "x86_64", "cpu")
            .unwrap()
            .name
            .contains("win-cpu"));
        assert!(select_release_asset(&release, "macos", "aarch64", "metal")
            .unwrap()
            .name
            .contains("macos-arm64"));
    }

    #[test]
    fn downloads_verifies_sha256_blocks_tampering_and_zip_slip_on_binary_install() {
        let env = TestEnv::new("binary_verify");
        let bin_name = if cfg!(target_os = "windows") {
            "llama-server.exe"
        } else {
            "llama-server"
        };
        let (backend, asset_name, cudart_name) = if cfg!(target_os = "windows") {
            (
                "cuda",
                "llama-b12973-bin-win-cuda-12.4-x64.zip",
                Some("cudart-llama-bin-win-cuda-12.4-x64.zip"),
            )
        } else if cfg!(target_os = "macos") {
            ("metal", "llama-b12973-bin-macos-arm64.zip", None)
        } else {
            ("vulkan", "llama-b12973-bin-ubuntu-vulkan-x64.zip", None)
        };

        let url_good =
            format!("https://github.com/ggml-org/llama.cpp/releases/download/b12973/{asset_name}");
        let (good_zip, good_sha) = build_test_zip(&[(bin_name, b"fake-llama-binary-v1")]);
        let mut good_assets = vec![ReleaseAssetMeta {
            name: asset_name.to_string(),
            browser_download_url: url_good.clone(),
            size: good_zip.len() as u64,
            digest: Some(format!("sha256:{good_sha}")),
        }];
        let mut good_archives = HashMap::from([(url_good, good_zip)]);

        if let Some(cudart) = cudart_name {
            let cudart_url =
                format!("https://github.com/ggml-org/llama.cpp/releases/download/b12973/{cudart}");
            let (cudart_zip, cudart_sha) =
                build_test_zip(&[("cudart64_12.dll", b"fake-cudart-dll")]);
            good_assets.push(ReleaseAssetMeta {
                name: cudart.to_string(),
                browser_download_url: cudart_url.clone(),
                size: cudart_zip.len() as u64,
                digest: Some(format!("sha256:{cudart_sha}")),
            });
            good_archives.insert(cudart_url, cudart_zip);
        }

        // 1. Skips source-only `v1.1.0`, verifies SHA-256 of primary + companion `cudart`, installs cleanly
        let mgr_good = LlamaManager::with_fetcher(
            &env.data_dir,
            Box::new(MockReleaseFetcher {
                releases: vec![
                    ReleaseCatalogMeta {
                        tag_name: "v1.1.0".to_string(),
                        draft: false,
                        assets: vec![],
                    },
                    ReleaseCatalogMeta {
                        tag_name: "b12973".to_string(),
                        draft: false,
                        assets: good_assets,
                    },
                ],
                archives_by_url: good_archives,
            }),
        );

        let installed = mgr_good
            .install_or_update_binary_shared(&env.db_conn, backend)
            .unwrap();
        let final_progress = mgr_good.get_install_progress();
        assert!(!final_progress.active);
        assert_eq!(final_progress.stage, "completed");
        assert_eq!(final_progress.percent, 100.0);
        assert_eq!(installed.version_tag, "b12973");
        assert_eq!(installed.sha256, good_sha);
        assert!(installed.exists_on_disk);
        let bin_path = Path::new(&installed.binary_path);
        assert!(bin_path.is_file());
        if cudart_name.is_some() {
            assert!(
                bin_path.parent().unwrap().join("cudart64_12.dll").is_file(),
                "companion CUDA runtime DLL must be extracted alongside llama-server.exe"
            );
        }

        // 2. Tampered SHA-256 MUST fail closed
        let url_bad =
            format!("https://github.com/ggml-org/llama.cpp/releases/download/b12974/{asset_name}");
        let (bad_zip, _) = build_test_zip(&[(bin_name, b"tampered-binary")]);
        let mgr_bad_sha = LlamaManager::with_fetcher(
            &env.data_dir,
            Box::new(MockReleaseFetcher {
                releases: vec![ReleaseCatalogMeta {
                    tag_name: "b12974".to_string(),
                    draft: false,
                    assets: vec![ReleaseAssetMeta {
                        name: asset_name.to_string(),
                        browser_download_url: url_bad.clone(),
                        size: bad_zip.len() as u64,
                        digest: Some(format!("sha256:{}", "a".repeat(64))),
                    }],
                }],
                archives_by_url: HashMap::from([(url_bad, bad_zip)]),
            }),
        );
        assert!(matches!(
            mgr_bad_sha.install_or_update_binary_shared(&env.db_conn, backend),
            Err(LlamaError::VerificationFailed(_))
        ));

        // 3. Zip-Slip path traversal archive MUST be rejected!
        let url_slip =
            format!("https://github.com/ggml-org/llama.cpp/releases/download/b12975/{asset_name}");
        let (slip_zip, slip_sha) =
            build_test_zip(&[("../escaped.exe", b"evil"), (bin_name, b"fake-llama")]);
        let mgr_slip = LlamaManager::with_fetcher(
            &env.data_dir,
            Box::new(MockReleaseFetcher {
                releases: vec![ReleaseCatalogMeta {
                    tag_name: "b12975".to_string(),
                    draft: false,
                    assets: vec![ReleaseAssetMeta {
                        name: asset_name.to_string(),
                        browser_download_url: url_slip.clone(),
                        size: slip_zip.len() as u64,
                        digest: Some(format!("sha256:{slip_sha}")),
                    }],
                }],
                archives_by_url: HashMap::from([(url_slip, slip_zip)]),
            }),
        );
        assert!(matches!(
            mgr_slip.install_or_update_binary_shared(&env.db_conn, backend),
            Err(LlamaError::Archive(_))
        ));
    }

    #[test]
    fn persists_per_model_configs_builds_args_and_parses_live_metrics() {
        let env = TestEnv::new("config_metrics");
        let mgr = LlamaManager::new(&env.data_dir);
        let mut conn = env.db_conn.lock().unwrap();

        let saved = mgr
            .upsert_model_config(
                &mut conn,
                LlamaModelConfigInput {
                    id: None,
                    name: "Qwen2.5-Coder-7B".to_string(),
                    role: "chat".to_string(),
                    model_path: "C:\\Models\\qwen2.5-coder-7b-q4_k_m.gguf".to_string(),
                    backend: "cuda".to_string(),
                    ctx_size: 16384,
                    n_gpu_layers: 999,
                    flash_attn: "on".to_string(),
                    kv_cache_type_k: "q8_0".to_string(),
                    kv_cache_type_v: "q4_0".to_string(),
                    prompt_caching: true,
                    chat_template: Some(
                        "{% for m in messages %}{{ m.content }}{% endfor %}".to_string(),
                    ),
                    sampling_preset: "coding".to_string(),
                    temperature: 0.2,
                    top_p: 0.9,
                    top_k: 40,
                    repeat_penalty: 1.05,
                    parallel_slots: 2,
                    port: Some(18081),
                    repo_id: Some("unsloth/Qwen2.5-Coder-7B-GGUF".to_string()),
                    quant_tag: Some("Q4_K_M".to_string()),
                    vram_budget_pct: 95,
                    gpu_memory_mode: "default".to_string(),
                    vision_enabled: false,
                    mmproj_path: None,
                    speculative_decoding: "off".to_string(),
                    batch_size: Some(2048),
                    ubatch_size: Some(512),
                    tensor_parallelism: false,
                    reasoning_budget: None,
                    reasoning_budget_message: None,
                    mmap_mode: "auto".to_string(),
                    checkpoints: None,
                    cache_ram_mb: None,
                    extra_args: Some("--rope-scaling yarn --host 0.0.0.0".to_string()),
                    always_load_with_settings: true,
                    target_tab: "chats".to_string(),
                    assigned_modules: vec!["chats".to_string(), "agents".to_string()],
                },
            )
            .unwrap();

        let tpl_path = Path::new("C:\\Templates\\chat.jinja");
        let args = build_llama_server_args(&saved, 18081, Some(tpl_path));
        assert!(args.contains(&"--host".to_string()));
        assert!(args.contains(&"127.0.0.1".to_string()));
        assert!(args.contains(&"--ctx-size".to_string()));
        assert!(args.contains(&"16384".to_string()));
        assert!(args.contains(&"--flash-attn".to_string()));
        assert!(args.contains(&"on".to_string()));
        assert!(args.contains(&"--cache-type-k".to_string()));
        assert!(args.contains(&"q8_0".to_string()));
        assert!(args.contains(&"--cache-type-v".to_string()));
        assert!(args.contains(&"q4_0".to_string()));
        assert!(args.contains(&"--cache-reuse".to_string()));
        assert!(args.contains(&"--metrics".to_string()));
        assert!(args.contains(&"--chat-template-file".to_string()));

        // Parse Prometheus `/metrics` & llama-server log lines
        let mut metrics = LlamaSlotMetrics::default();
        let prom = r#"
# HELP llamacpp:predicted_tokens_seconds Average generation throughput
llamacpp:predicted_tokens_seconds 64.351
llamacpp:prompt_tokens_seconds 412.88
llamacpp:kv_cache_usage_ratio 0.275
llamacpp:kv_cache_tokens 4505
llamacpp:requests_processing 1
"#;
        parse_llama_prometheus_metrics(prom, 16384, &mut metrics);
        assert_eq!(metrics.predicted_tokens_per_sec, Some(64.35));
        assert_eq!(metrics.prompt_tokens_per_sec, Some(412.88));
        assert_eq!(metrics.kv_cache_used_tokens, 4505);
        assert_eq!(metrics.kv_cache_usage_percent, 27.5);
        assert_eq!(metrics.active_requests, 1);

        let mut log_metrics = LlamaSlotMetrics::default();
        parse_llama_log_line_metrics(
            "slot 0: eval time = 512.00 ms / 25 tokens ( 20.48 ms per token, 48.83 tokens per second)",
            &mut log_metrics,
        );
        assert_eq!(log_metrics.predicted_tokens_per_sec, Some(48.83));
    }

    #[test]
    fn supervises_multiple_concurrent_slots_captures_scrubbed_logs_and_shuts_down_cleanly() {
        let env = TestEnv::new("multi_slot");
        let mgr = LlamaManager::new(&env.data_dir);
        let scrubber = Arc::new(SecretScrubber::new());
        let telemetry = sample_telemetry(Some("NVIDIA GeForce RTX 4070"));

        let (chat_cfg, embed_cfg) = {
            let mut conn = env.db_conn.lock().unwrap();
            let chat = mgr
                .upsert_model_config(
                    &mut conn,
                    LlamaModelConfigInput {
                        id: None,
                        name: "Chat LLM Slot".to_string(),
                        role: "chat".to_string(),
                        model_path: "dummy-chat.gguf".to_string(),
                        backend: "cpu".to_string(),
                        ctx_size: 8192,
                        n_gpu_layers: 0,
                        flash_attn: "auto".to_string(),
                        kv_cache_type_k: "q8_0".to_string(),
                        kv_cache_type_v: "q8_0".to_string(),
                        prompt_caching: true,
                        chat_template: None,
                        sampling_preset: "balanced".to_string(),
                        temperature: 0.7,
                        top_p: 0.9,
                        top_k: 40,
                        repeat_penalty: 1.1,
                        parallel_slots: 1,
                        port: None,
                        repo_id: None,
                        quant_tag: None,
                        vram_budget_pct: 95,
                        gpu_memory_mode: "default".to_string(),
                        vision_enabled: false,
                        mmproj_path: None,
                        speculative_decoding: "off".to_string(),
                        batch_size: None,
                        ubatch_size: None,
                        tensor_parallelism: false,
                        reasoning_budget: None,
                        reasoning_budget_message: None,
                        mmap_mode: "auto".to_string(),
                        checkpoints: None,
                        cache_ram_mb: None,
                        extra_args: None,
                        always_load_with_settings: true,
                        target_tab: "chats".to_string(),
                        assigned_modules: vec!["chats".to_string()],
                    },
                )
                .unwrap();
            let embed = mgr
                .upsert_model_config(
                    &mut conn,
                    LlamaModelConfigInput {
                        id: None,
                        name: "BGE-M3 Embedding Slot".to_string(),
                        role: "embedding".to_string(),
                        model_path: "dummy-bge.gguf".to_string(),
                        backend: "cpu".to_string(),
                        ctx_size: 4096,
                        n_gpu_layers: 0,
                        flash_attn: "auto".to_string(),
                        kv_cache_type_k: "f16".to_string(),
                        kv_cache_type_v: "f16".to_string(),
                        prompt_caching: false,
                        chat_template: None,
                        sampling_preset: "precise".to_string(),
                        temperature: 0.1,
                        top_p: 0.9,
                        top_k: 20,
                        repeat_penalty: 1.0,
                        parallel_slots: 2,
                        port: None,
                        repo_id: None,
                        quant_tag: None,
                        vram_budget_pct: 95,
                        gpu_memory_mode: "default".to_string(),
                        vision_enabled: false,
                        mmproj_path: None,
                        speculative_decoding: "off".to_string(),
                        batch_size: None,
                        ubatch_size: None,
                        tensor_parallelism: false,
                        reasoning_budget: None,
                        reasoning_budget_message: None,
                        mmap_mode: "auto".to_string(),
                        checkpoints: None,
                        cache_ram_mb: None,
                        extra_args: None,
                        always_load_with_settings: true,
                        target_tab: "rag".to_string(),
                        assigned_modules: vec!["rag".to_string()],
                    },
                )
                .unwrap();
            (chat, embed)
        };

        // Spawn two real long-running concurrent dummy processes simulating Chat + Embedding slots
        let (exe, args): (&Path, Vec<String>) = if cfg!(target_os = "windows") {
            (
                Path::new("cmd.exe"),
                vec![
                    "/c".to_string(),
                    "echo eval time = 100.0 ms / 10 tokens ( 55.50 tokens per second) sk-proj-1234567890ABCDEFGHIJKLMN & ping -n 20 127.0.0.1 >nul".to_string(),
                ],
            )
        } else {
            (
                Path::new("/bin/sh"),
                vec![
                    "-c".to_string(),
                    "echo 'eval time = 100.0 ms / 10 tokens ( 55.50 tokens per second) sk-proj-1234567890ABCDEFGHIJKLMN'; sleep 20".to_string(),
                ],
            )
        };

        let port1 = mgr.allocate_slot_port(None).unwrap();
        let port2 = mgr.allocate_slot_port(None).unwrap();
        assert_ne!(port1, port2);

        let s1 = mgr
            .spawn_slot_process(
                &chat_cfg,
                "cpu",
                exe,
                &args,
                port1,
                Arc::clone(&scrubber),
                &telemetry,
            )
            .unwrap();
        let s2 = mgr
            .spawn_slot_process(&embed_cfg, "cpu", exe, &args, port2, scrubber, &telemetry)
            .unwrap();

        assert_eq!(s1.state, "running");
        assert_eq!(s2.state, "running");
        assert_ne!(s1.pid, s2.pid);

        // Give stdout readers a brief moment to ingest & scrub the log line
        std::thread::sleep(Duration::from_millis(250));
        let conn = env.db_conn.lock().unwrap();
        let listed = mgr.list_slots(&conn, &telemetry, "auto", false).unwrap();
        assert_eq!(listed.len(), 2);
        assert!(listed.iter().all(|s| s.state == "running"));
        let chat_slot = listed.iter().find(|s| s.config_id == chat_cfg.id).unwrap();
        assert_eq!(chat_slot.metrics.predicted_tokens_per_sec, Some(55.5));
        assert!(chat_slot
            .recent_logs
            .iter()
            .any(|l| l.contains("[REDACTED:openai_key]") && !l.contains("sk-proj-1234567890")));

        // Stopping one slot MUST leave the second slot running
        assert!(mgr.stop_slot(&conn, &chat_cfg.id).unwrap());
        let after_one = mgr.list_slots(&conn, &telemetry, "auto", false).unwrap();
        assert_eq!(
            after_one
                .iter()
                .find(|s| s.config_id == chat_cfg.id)
                .unwrap()
                .state,
            "stopped"
        );
        assert_eq!(
            after_one
                .iter()
                .find(|s| s.config_id == embed_cfg.id)
                .unwrap()
                .state,
            "running"
        );

        // stop_all_slots cleanly terminates remaining slots
        let stopped_remaining = mgr.stop_all_slots(Some(&conn));
        assert_eq!(stopped_remaining, 1);
        let after_all = mgr.list_slots(&conn, &telemetry, "auto", false).unwrap();
        assert!(after_all.iter().all(|s| s.state == "stopped"));
    }
}
