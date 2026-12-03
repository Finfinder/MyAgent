use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use thiserror::Error;
use uuid::Uuid;

use crate::db;
use crate::fs_guard::{FsGuardError, FsPolicyGuard};
use crate::scrubber::SecretScrubber;

const SANDBOX_CONFIG_SETTING_KEY: &str = "sandbox_config";
const MAX_CAPTURE_BYTES: usize = 512 * 1024;
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Error)]
pub enum SandboxError {
    #[error("Invalid sandbox input: {0}")]
    InvalidInput(String),
    #[error("Sandbox mount denied: {0}")]
    MountDenied(String),
    #[error("Sandbox backend unavailable: {0}")]
    BackendUnavailable(String),
    #[error("Sandbox execution failed: {0}")]
    ExecutionFailed(String),
    #[error("Filesystem policy error: {0}")]
    FsPolicy(#[from] FsGuardError),
    #[error("Database error: {0}")]
    Database(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

impl From<rusqlite::Error> for SandboxError {
    fn from(value: rusqlite::Error) -> Self {
        Self::Database(value.to_string())
    }
}

impl From<db::DbError> for SandboxError {
    fn from(value: db::DbError) -> Self {
        Self::Database(value.to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SandboxBackendProbe {
    pub backend: String,
    pub available: bool,
    pub version: Option<String>,
    pub details: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SandboxEnvironmentStatus {
    pub platform: String,
    pub recommended_backend: Option<String>,
    pub backends: Vec<SandboxBackendProbe>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SandboxConfig {
    pub preferred_backend: String,
    pub memory_limit_mb: u32,
    pub cpu_limit_percent: u32,
    pub max_processes: u32,
    pub timeout_seconds: u32,
    pub network_enabled: bool,
    pub container_image: String,
}

impl Default for SandboxConfig {
    fn default() -> Self {
        Self {
            preferred_backend: "auto".to_string(),
            memory_limit_mb: 512,
            cpu_limit_percent: 50,
            max_processes: 32,
            timeout_seconds: 30,
            network_enabled: false,
            container_image: "alpine:3.20".to_string(),
        }
    }
}

impl SandboxConfig {
    pub fn validate(&self) -> Result<(), SandboxError> {
        if !matches!(
            self.preferred_backend.as_str(),
            "auto" | "docker" | "podman" | "wsl2" | "windows_native"
        ) {
            return Err(SandboxError::InvalidInput(format!(
                "unsupported sandbox backend: {}",
                self.preferred_backend
            )));
        }
        if !(64..=32_768).contains(&self.memory_limit_mb) {
            return Err(SandboxError::InvalidInput(
                "memory_limit_mb must be between 64 and 32768".to_string(),
            ));
        }
        if !(10..=100).contains(&self.cpu_limit_percent) {
            return Err(SandboxError::InvalidInput(
                "cpu_limit_percent must be between 10 and 100".to_string(),
            ));
        }
        if !(4..=256).contains(&self.max_processes) {
            return Err(SandboxError::InvalidInput(
                "max_processes must be between 4 and 256".to_string(),
            ));
        }
        if !(1..=600).contains(&self.timeout_seconds) {
            return Err(SandboxError::InvalidInput(
                "timeout_seconds must be between 1 and 600".to_string(),
            ));
        }
        validate_container_image(&self.container_image)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SandboxMountSpec {
    pub host_path: String,
    pub container_path: String,
    pub mode: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ValidatedMount {
    host_display: String,
    container_path: String,
    mode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SandboxExecutionResult {
    pub run_id: String,
    pub backend_used: String,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
    pub scratch_dir: String,
    pub network_enabled: bool,
    pub mounts_applied: Vec<SandboxMountSpec>,
}

#[derive(Debug, Clone)]
pub struct ToolRunOutput {
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Abstraction over external container / WSL2 CLI commands for clean testability.
pub trait RuntimeProbeAndRunner: Send + Sync {
    fn is_windows(&self) -> bool;
    fn run_command(
        &self,
        program: &str,
        args: &[String],
        timeout: Duration,
    ) -> Result<ToolRunOutput, SandboxError>;
}

pub struct SystemRuntimeRunner;

impl RuntimeProbeAndRunner for SystemRuntimeRunner {
    fn is_windows(&self) -> bool {
        cfg!(target_os = "windows")
    }

    fn run_command(
        &self,
        program: &str,
        args: &[String],
        timeout: Duration,
    ) -> Result<ToolRunOutput, SandboxError> {
        run_process_with_timeout(program, args, timeout)
    }
}

pub struct SandboxManager {
    runner: Box<dyn RuntimeProbeAndRunner>,
}

impl Default for SandboxManager {
    fn default() -> Self {
        Self::new()
    }
}

impl SandboxManager {
    pub fn new() -> Self {
        Self {
            runner: Box::new(SystemRuntimeRunner),
        }
    }

    #[cfg(test)]
    pub fn with_runner(runner: Box<dyn RuntimeProbeAndRunner>) -> Self {
        Self { runner }
    }

    /// Loads persisted sandbox defaults from SQLite `app_preferences`, falling back to safe defaults.
    pub fn get_config(&self, conn: &Connection) -> Result<SandboxConfig, SandboxError> {
        let raw: Option<String> = conn
            .query_row(
                "SELECT value FROM app_preferences WHERE key = ?1",
                [SANDBOX_CONFIG_SETTING_KEY],
                |row| row.get(0),
            )
            .optional()?;
        match raw {
            Some(json) => {
                let cfg: SandboxConfig = serde_json::from_str(&json)
                    .map_err(|e| SandboxError::Database(format!("corrupt sandbox_config: {e}")))?;
                cfg.validate()?;
                Ok(cfg)
            }
            None => Ok(SandboxConfig::default()),
        }
    }

    /// Validates and persists sandbox defaults into SQLite `app_preferences` + immutable `audit_logs`.
    pub fn set_config(
        &self,
        conn: &mut Connection,
        config: SandboxConfig,
    ) -> Result<SandboxConfig, SandboxError> {
        config.validate()?;
        let json =
            serde_json::to_string(&config).map_err(|e| SandboxError::Database(e.to_string()))?;
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO app_preferences (key, value, updated_at)
             VALUES (?1, ?2, datetime('now'))
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = datetime('now')",
            rusqlite::params![SANDBOX_CONFIG_SETTING_KEY, &json],
        )?;
        let details = format!(
            "backend={};mem={}MB;cpu={}%;procs={};timeout={}s;net={}",
            config.preferred_backend,
            config.memory_limit_mb,
            config.cpu_limit_percent,
            config.max_processes,
            config.timeout_seconds,
            config.network_enabled
        );
        db::record_audit_log(
            &tx,
            "user",
            "sandbox.config.update",
            Some(&config.preferred_backend),
            "ok",
            Some(&details),
        )?;
        tx.commit()?;
        Ok(config)
    }

    /// Probes Docker, Podman, WSL2, and Windows Native AppContainer + Job Objects availability.
    /// Does NOT hold any database locks during subprocess probing.
    pub fn detect_environment(&self) -> SandboxEnvironmentStatus {
        let is_win = self.runner.is_windows();
        let mut backends = Vec::with_capacity(4);

        // 1. Docker daemon probe
        let docker_probe = match self.runner.run_command(
            "docker",
            &[
                "info".to_string(),
                "--format".to_string(),
                "{{.ServerVersion}}".to_string(),
            ],
            PROBE_TIMEOUT,
        ) {
            Ok(out)
                if !out.timed_out && out.exit_code == Some(0) && !out.stdout.trim().is_empty() =>
            {
                SandboxBackendProbe {
                    backend: "docker".to_string(),
                    available: true,
                    version: Some(out.stdout.trim().to_string()),
                    details: "Docker Engine daemon reachable".to_string(),
                }
            }
            Ok(out) => SandboxBackendProbe {
                backend: "docker".to_string(),
                available: false,
                version: None,
                details: if out.timed_out {
                    "Docker probe timed out".to_string()
                } else {
                    let msg = out.stderr.trim();
                    if msg.is_empty() {
                        "Docker daemon not running".to_string()
                    } else {
                        truncate_str(msg, 120)
                    }
                },
            },
            Err(_) => SandboxBackendProbe {
                backend: "docker".to_string(),
                available: false,
                version: None,
                details: "Docker CLI not installed".to_string(),
            },
        };
        backends.push(docker_probe);

        // 2. Podman probe
        let podman_probe = match self.runner.run_command(
            "podman",
            &[
                "info".to_string(),
                "--format".to_string(),
                "{{.Version.Version}}".to_string(),
            ],
            PROBE_TIMEOUT,
        ) {
            Ok(out)
                if !out.timed_out && out.exit_code == Some(0) && !out.stdout.trim().is_empty() =>
            {
                SandboxBackendProbe {
                    backend: "podman".to_string(),
                    available: true,
                    version: Some(out.stdout.trim().to_string()),
                    details: "Podman runtime reachable".to_string(),
                }
            }
            Ok(out) => SandboxBackendProbe {
                backend: "podman".to_string(),
                available: false,
                version: None,
                details: if out.timed_out {
                    "Podman probe timed out".to_string()
                } else {
                    "Podman machine not running".to_string()
                },
            },
            Err(_) => SandboxBackendProbe {
                backend: "podman".to_string(),
                available: false,
                version: None,
                details: "Podman CLI not installed".to_string(),
            },
        };
        backends.push(podman_probe);

        // 3. WSL2 probe (Windows only)
        let wsl_probe = if is_win {
            match self.runner.run_command(
                "wsl",
                &["-l".to_string(), "-v".to_string()],
                PROBE_TIMEOUT,
            ) {
                Ok(out) if !out.timed_out && out.exit_code == Some(0) => {
                    let wsl2_distros = parse_wsl2_distros(&out.stdout);
                    if !wsl2_distros.is_empty() {
                        SandboxBackendProbe {
                            backend: "wsl2".to_string(),
                            available: true,
                            version: Some(format!("WSL2 ({})", wsl2_distros.join(", "))),
                            details: "WSL2 Linux kernel available (pair with Docker/Podman for container isolation)"
                                .to_string(),
                        }
                    } else {
                        SandboxBackendProbe {
                            backend: "wsl2".to_string(),
                            available: false,
                            version: None,
                            details: "No WSL2 distributions installed".to_string(),
                        }
                    }
                }
                _ => SandboxBackendProbe {
                    backend: "wsl2".to_string(),
                    available: false,
                    version: None,
                    details: "WSL2 not available".to_string(),
                },
            }
        } else {
            SandboxBackendProbe {
                backend: "wsl2".to_string(),
                available: false,
                version: None,
                details: "WSL2 is only available on Windows".to_string(),
            }
        };
        backends.push(wsl_probe);

        // 4. Zero-config Windows Native AppContainer + Job Objects
        let win_native_probe = if is_win {
            SandboxBackendProbe {
                backend: "windows_native".to_string(),
                available: true,
                version: Some("AppContainer + Job Objects".to_string()),
                details: "Zero-config Windows kernel isolation (no Docker required)".to_string(),
            }
        } else {
            SandboxBackendProbe {
                backend: "windows_native".to_string(),
                available: false,
                version: None,
                details: "Windows AppContainer/Job Objects are only available on Windows"
                    .to_string(),
            }
        };
        backends.push(win_native_probe);

        let recommended_backend = if backends[0].available {
            Some("docker".to_string())
        } else if backends[1].available {
            Some("podman".to_string())
        } else if backends[3].available {
            Some("windows_native".to_string())
        } else if backends[2].available {
            Some("wsl2".to_string())
        } else {
            None
        };

        SandboxEnvironmentStatus {
            platform: if is_win {
                "windows".to_string()
            } else {
                std::env::consts::OS.to_string()
            },
            recommended_backend,
            backends,
        }
    }

    /// Executes a command inside the resolved sandbox backend without holding `db_conn` during execution.
    /// - Validates all explicit mounts (`:ro` / `:rw`) against `FsPolicyGuard` (blocking `.myagent`,
    ///   symlinks, unpermitted host paths, and `:rw` mounts of `RO` folders).
    /// - Enforces CPU, RAM, process-count, network, and timeout limits with guaranteed process-tree cleanup.
    /// - Scrubs `stdout` and `stderr` via `SecretScrubber` and logs `sandbox.execute` in `audit_logs`.
    #[allow(clippy::too_many_arguments)]
    pub fn execute_command_shared(
        &self,
        db_conn: &Mutex<Connection>,
        fs_guard: &FsPolicyGuard,
        scrubber: &SecretScrubber,
        actor: &str,
        command: &str,
        mounts: &[SandboxMountSpec],
        backend_override: Option<&str>,
        config_override: Option<SandboxConfig>,
    ) -> Result<SandboxExecutionResult, SandboxError> {
        let trimmed_cmd = command.trim();
        if trimmed_cmd.is_empty() {
            return Err(SandboxError::InvalidInput(
                "sandbox command cannot be empty".to_string(),
            ));
        }

        // Phase 1: Load config & validate mounts against FsPolicyGuard under brief DB lock
        let (config, validated_mounts) = {
            let conn = db_conn
                .lock()
                .map_err(|e| SandboxError::Database(e.to_string()))?;
            let cfg = match config_override {
                Some(c) => {
                    c.validate()?;
                    c
                }
                None => self.get_config(&conn)?,
            };
            let checked = validate_mounts(&conn, fs_guard, mounts)?;
            (cfg, checked)
        };

        let requested_backend = backend_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&config.preferred_backend);

        let resolved_backend = self.resolve_backend(requested_backend)?;

        let run_id = format!("sbx-{}", Uuid::new_v4().simple());
        let scratch_dir = create_isolated_scratch_dir(&run_id)?;
        let _scratch_guard = ScratchDirGuard(scratch_dir.clone());
        let scratch_display = normalize_display_path(&scratch_dir);

        let started = Instant::now();
        let raw_output = match resolved_backend.as_str() {
            "docker" | "podman" => self.execute_in_container(
                &resolved_backend,
                &run_id,
                &config,
                &scratch_dir,
                &validated_mounts,
                trimmed_cmd,
            )?,
            "windows_native" => execute_in_windows_native_sandbox(
                &run_id,
                &config,
                &scratch_dir,
                &validated_mounts,
                trimmed_cmd,
            )?,
            "wsl2" => {
                return Err(SandboxError::BackendUnavailable(
                    "Bare WSL2 mounts host drives (/mnt/c) without container isolation; enable Docker/Podman inside WSL2 or use Windows Native AppContainer sandbox"
                        .to_string(),
                ));
            }
            other => {
                return Err(SandboxError::InvalidInput(format!(
                    "unsupported resolved sandbox backend: {other}"
                )));
            }
        };
        let duration_ms = started.elapsed().as_millis() as u64;

        let safe_stdout = scrubber.scrub(&raw_output.stdout).scrubbed_text;
        let safe_stderr = scrubber.scrub(&raw_output.stderr).scrubbed_text;
        let safe_command = scrubber.scrub(trimmed_cmd).scrubbed_text;

        let mounts_applied: Vec<SandboxMountSpec> = validated_mounts
            .iter()
            .map(|m| SandboxMountSpec {
                host_path: m.host_display.clone(),
                container_path: m.container_path.clone(),
                mode: m.mode.clone(),
            })
            .collect();

        // Phase 2: Record immutable audit log entry
        {
            let conn = db_conn
                .lock()
                .map_err(|e| SandboxError::Database(e.to_string()))?;
            let status = if raw_output.timed_out {
                "timeout"
            } else if raw_output.exit_code == Some(0) {
                "ok"
            } else {
                "error"
            };
            let details = scrubber
                .scrub(&format!(
                    "run_id={run_id};backend={resolved_backend};exit={:?};timeout={};net={};mounts={}",
                    raw_output.exit_code,
                    raw_output.timed_out,
                    config.network_enabled,
                    mounts_applied.len()
                ))
                .scrubbed_text;
            db::record_audit_log(
                &conn,
                actor,
                "sandbox.execute",
                Some(&safe_command),
                status,
                Some(&details),
            )?;
        }

        Ok(SandboxExecutionResult {
            run_id,
            backend_used: resolved_backend,
            exit_code: raw_output.exit_code,
            timed_out: raw_output.timed_out,
            stdout: safe_stdout,
            stderr: safe_stderr,
            duration_ms,
            scratch_dir: scratch_display,
            network_enabled: config.network_enabled,
            mounts_applied,
        })
    }

    fn resolve_backend(&self, requested: &str) -> Result<String, SandboxError> {
        let env = self.detect_environment();
        if requested == "auto" {
            // In auto mode, prefer Docker -> Podman -> Windows Native AppContainer
            if env
                .backends
                .iter()
                .any(|b| b.backend == "docker" && b.available)
            {
                return Ok("docker".to_string());
            }
            if env
                .backends
                .iter()
                .any(|b| b.backend == "podman" && b.available)
            {
                return Ok("podman".to_string());
            }
            if env
                .backends
                .iter()
                .any(|b| b.backend == "windows_native" && b.available)
            {
                return Ok("windows_native".to_string());
            }
            return Err(SandboxError::BackendUnavailable(
                "No isolated sandbox backend (Docker, Podman, or Windows AppContainer) is available"
                    .to_string(),
            ));
        }

        let probe = env.backends.iter().find(|b| b.backend == requested);
        match probe {
            Some(p) if p.available => Ok(requested.to_string()),
            Some(p) => Err(SandboxError::BackendUnavailable(format!(
                "requested backend '{requested}' is unavailable: {}",
                p.details
            ))),
            None => Err(SandboxError::InvalidInput(format!(
                "unknown sandbox backend: {requested}"
            ))),
        }
    }

    fn execute_in_container(
        &self,
        runtime: &str,
        run_id: &str,
        config: &SandboxConfig,
        scratch_dir: &Path,
        mounts: &[ValidatedMount],
        command: &str,
    ) -> Result<ToolRunOutput, SandboxError> {
        let container_name = format!("myagent-{run_id}");
        let args = build_container_run_args(&container_name, config, scratch_dir, mounts, command);
        let timeout = Duration::from_secs(u64::from(config.timeout_seconds));
        let out = self.runner.run_command(runtime, &args, timeout)?;

        if out.timed_out {
            // Force-remove the container so nothing continues executing in the background!
            let _ = self.runner.run_command(
                runtime,
                &["rm".to_string(), "-f".to_string(), container_name],
                Duration::from_secs(5),
            );
        }

        Ok(out)
    }
}

/// Constructs hardened `docker run` / `podman run` arguments with explicit `:ro`/`:rw` mounts,
/// dropped capabilities, read-only rootfs, PID/RAM/CPU caps, and network toggle.
fn build_container_run_args(
    container_name: &str,
    config: &SandboxConfig,
    scratch_dir: &Path,
    mounts: &[ValidatedMount],
    command: &str,
) -> Vec<String> {
    let cpus = format!(
        "{:.2}",
        (f64::from(config.cpu_limit_percent) / 100.0).max(0.10)
    );
    let mem = format!("{}m", config.memory_limit_mb);
    let mut args = vec![
        "run".to_string(),
        "--rm".to_string(),
        "--init".to_string(),
        "--name".to_string(),
        container_name.to_string(),
        "--cap-drop=ALL".to_string(),
        "--security-opt=no-new-privileges:true".to_string(),
        "--read-only".to_string(),
        "--tmpfs".to_string(),
        "/tmp:rw,noexec,nosuid,size=64m".to_string(),
        "--memory".to_string(),
        mem.clone(),
        "--memory-swap".to_string(),
        mem,
        "--cpus".to_string(),
        cpus,
        "--pids-limit".to_string(),
        config.max_processes.to_string(),
    ];

    if !config.network_enabled {
        args.push("--network".to_string());
        args.push("none".to_string());
    }

    // Isolated scratch working directory mounted at /workspace
    args.push("-v".to_string());
    args.push(format!(
        "{}:/workspace:rw",
        normalize_display_path(scratch_dir)
    ));

    // Only explicitly validated host folders are mounted
    for m in mounts {
        args.push("-v".to_string());
        args.push(format!(
            "{}:{}:{}",
            m.host_display, m.container_path, m.mode
        ));
    }

    args.push("-w".to_string());
    args.push("/workspace".to_string());
    args.push(config.container_image.clone());
    args.push("/bin/sh".to_string());
    args.push("-c".to_string());
    args.push(command.to_string());
    args
}

fn validate_container_image(image: &str) -> Result<(), SandboxError> {
    let trimmed = image.trim();
    if trimmed.is_empty() || trimmed.len() > 256 {
        return Err(SandboxError::InvalidInput(
            "container image name must be 1..=256 characters".to_string(),
        ));
    }
    if trimmed.starts_with('-') {
        return Err(SandboxError::InvalidInput(
            "container image cannot start with '-'".to_string(),
        ));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | ':' | '@' | '-'))
    {
        return Err(SandboxError::InvalidInput(
            "container image contains invalid characters".to_string(),
        ));
    }
    Ok(())
}

fn validate_container_mount_target(target: &str) -> Result<String, SandboxError> {
    let trimmed = target.trim();
    if !trimmed.starts_with('/')
        || trimmed.len() < 2
        || trimmed.contains('\\')
        || trimmed.contains(':')
        || trimmed.contains('\0')
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(SandboxError::MountDenied(format!(
            "invalid container mount path: {target}"
        )));
    }
    if trimmed.split('/').any(|seg| seg == "..") {
        return Err(SandboxError::MountDenied(format!(
            "parent traversal not allowed in container mount path: {target}"
        )));
    }
    let normalized = trimmed.trim_end_matches('/');
    const RESERVED: &[&str] = &[
        "",
        "/workspace",
        "/tmp",
        "/proc",
        "/sys",
        "/dev",
        "/etc",
        "/bin",
        "/sbin",
        "/usr",
        "/lib",
        "/var",
        "/root",
    ];
    if RESERVED.contains(&normalized) {
        return Err(SandboxError::MountDenied(format!(
            "reserved container path cannot be mounted over: {target}"
        )));
    }
    Ok(normalized.to_string())
}

fn validate_mounts(
    conn: &Connection,
    fs_guard: &FsPolicyGuard,
    mounts: &[SandboxMountSpec],
) -> Result<Vec<ValidatedMount>, SandboxError> {
    let mut validated = Vec::with_capacity(mounts.len());
    let mut seen_targets: HashSet<String> = HashSet::new();

    for spec in mounts {
        if !matches!(spec.mode.as_str(), "ro" | "rw") {
            return Err(SandboxError::MountDenied(format!(
                "unsupported mount mode '{}' (expected 'ro' or 'rw')",
                spec.mode
            )));
        }

        let container_path = validate_container_mount_target(&spec.container_path)?;
        if !seen_targets.insert(container_path.clone()) {
            return Err(SandboxError::MountDenied(format!(
                "duplicate container mount path: {container_path}"
            )));
        }

        let raw_host = Path::new(spec.host_path.trim());
        if !raw_host.is_absolute() {
            return Err(SandboxError::MountDenied(format!(
                "mount host path must be absolute: {}",
                spec.host_path
            )));
        }

        let sym_meta = fs::symlink_metadata(raw_host).map_err(|e| {
            SandboxError::MountDenied(format!(
                "mount host path not accessible ({}): {e}",
                spec.host_path
            ))
        })?;
        if sym_meta.file_type().is_symlink() || !sym_meta.is_dir() {
            return Err(SandboxError::MountDenied(format!(
                "mount host path must be a real directory (not a symlink or file): {}",
                spec.host_path
            )));
        }

        let canon = fs::canonicalize(raw_host).map_err(|e| {
            SandboxError::MountDenied(format!(
                "failed to canonicalize mount host path ({}): {e}",
                spec.host_path
            ))
        })?;
        let display = normalize_display_path(&canon);

        // Hard-block mounting `.myagent` or ANY ancestor of `.myagent`!
        if fs_guard.is_protected_data_path(&canon, true) {
            return Err(SandboxError::MountDenied(format!(
                "cannot mount protected MyAgent data directory or its ancestor: {display}"
            )));
        }

        let policy = fs_guard
            .effective_policy_for_path(conn, &canon)?
            .ok_or_else(|| {
                SandboxError::MountDenied(format!(
                    "host path is not covered by any configured folder policy: {display}"
                ))
            })?;

        if spec.mode == "rw" {
            // Raw sandbox processes execute OS syscalls directly (bypassing FsPolicyGuard Shadow Backups),
            // so :rw mounts are permitted ONLY on 'full'-tier folders without stricter nested descendants!
            if policy.tier != "full" {
                return Err(SandboxError::MountDenied(format!(
                    ":rw mount requires 'full' folder policy (got '{}' for {}); mount as :ro instead",
                    policy.tier, display
                )));
            }
            let descendants = fs_guard.descendant_policies_for_path(conn, &canon)?;
            if descendants.iter().any(|d| d.tier != "full") {
                return Err(SandboxError::MountDenied(format!(
                    "cannot mount directory containing stricter nested folder policies as :rw: {display}"
                )));
            }
        }

        validated.push(ValidatedMount {
            host_display: display,
            container_path,
            mode: spec.mode.clone(),
        });
    }

    Ok(validated)
}

fn create_isolated_scratch_dir(run_id: &str) -> Result<PathBuf, SandboxError> {
    let base = std::env::temp_dir().join("myagent-sandboxes");
    fs::create_dir_all(&base)?;
    let dir = base.join(run_id);
    fs::create_dir_all(&dir)?;
    Ok(fs::canonicalize(&dir)?)
}

struct ScratchDirGuard(PathBuf);

impl Drop for ScratchDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn normalize_display_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    #[cfg(target_os = "windows")]
    if let Some(stripped) = s.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{stripped}");
    }
    #[cfg(target_os = "windows")]
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        return stripped.to_string();
    }
    s.into_owned()
}

fn truncate_str(s: &str, max_len: usize) -> String {
    if s.chars().count() <= max_len {
        s.to_string()
    } else {
        let cut: String = s.chars().take(max_len).collect();
        format!("{cut}...")
    }
}

/// Parses `wsl -l -v` output (normalizing UTF-16LE NUL bytes if present) and returns WSL2 distro names.
pub fn parse_wsl2_distros(raw: &str) -> Vec<String> {
    let cleaned: String = raw.chars().filter(|&c| c != '\0').collect();
    let mut distros = Vec::new();
    for (idx, line) in cleaned.lines().enumerate() {
        let trimmed = line.trim().trim_start_matches('*').trim();
        if idx == 0 || trimmed.is_empty() {
            continue;
        }
        let cols: Vec<&str> = trimmed.split_whitespace().collect();
        if cols.len() >= 3 && cols.last().copied() == Some("2") {
            distros.push(cols[0].to_string());
        }
    }
    distros
}

fn decode_os_output(bytes: &[u8]) -> String {
    // Handle Windows UTF-16LE output (e.g. `wsl.exe -l -v`) cleanly
    if bytes.len() >= 2 && bytes.len().is_multiple_of(2) {
        let nul_odd = bytes.iter().skip(1).step_by(2).filter(|&&b| b == 0).count();
        if nul_odd > bytes.len() / 4 {
            let u16s: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            return String::from_utf16_lossy(&u16s)
                .trim_start_matches('\u{feff}')
                .to_string();
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

fn read_capped_stream<R: std::io::Read>(mut reader: R) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let remaining = MAX_CAPTURE_BYTES.saturating_sub(buf.len());
                if remaining > 0 {
                    buf.extend_from_slice(&chunk[..n.min(remaining)]);
                }
            }
        }
    }
    buf
}

fn run_process_with_timeout(
    program: &str,
    args: &[String],
    timeout: Duration,
) -> Result<ToolRunOutput, SandboxError> {
    use std::process::{Command, Stdio};

    let mut cmd = Command::new(program);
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

    let mut child = cmd
        .spawn()
        .map_err(|e| SandboxError::ExecutionFailed(format!("spawn {program}: {e}")))?;

    let stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| SandboxError::ExecutionFailed("missing stdout pipe".to_string()))?;
    let stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| SandboxError::ExecutionFailed("missing stderr pipe".to_string()))?;

    let out_handle = std::thread::spawn(move || read_capped_stream(stdout_pipe));
    let err_handle = std::thread::spawn(move || read_capped_stream(stderr_pipe));

    let started = Instant::now();
    loop {
        if started.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            let out_bytes = out_handle.join().unwrap_or_default();
            let err_bytes = err_handle.join().unwrap_or_default();
            return Ok(ToolRunOutput {
                exit_code: None,
                timed_out: true,
                stdout: decode_os_output(&out_bytes),
                stderr: decode_os_output(&err_bytes),
            });
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                let out_bytes = out_handle.join().unwrap_or_default();
                let err_bytes = err_handle.join().unwrap_or_default();
                return Ok(ToolRunOutput {
                    exit_code: status.code(),
                    timed_out: false,
                    stdout: decode_os_output(&out_bytes),
                    stderr: decode_os_output(&err_bytes),
                });
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_handle.join();
                let _ = err_handle.join();
                return Err(SandboxError::ExecutionFailed(format!(
                    "wait {program}: {e}"
                )));
            }
        }
    }
}

// -----------------------------------------------------------------------------
// Mode B: Zero-Config Native Windows Sandbox (AppContainer + Job Objects)
// -----------------------------------------------------------------------------

#[cfg(not(target_os = "windows"))]
fn execute_in_windows_native_sandbox(
    _run_id: &str,
    _config: &SandboxConfig,
    _scratch_dir: &Path,
    _mounts: &[ValidatedMount],
    _command: &str,
) -> Result<ToolRunOutput, SandboxError> {
    Err(SandboxError::BackendUnavailable(
        "Windows AppContainer + Job Objects sandbox is only available on Windows".to_string(),
    ))
}

#[cfg(target_os = "windows")]
fn execute_in_windows_native_sandbox(
    run_id: &str,
    config: &SandboxConfig,
    scratch_dir: &Path,
    mounts: &[ValidatedMount],
    command: &str,
) -> Result<ToolRunOutput, SandboxError> {
    use std::ffi::OsStr;
    use std::mem::{size_of, zeroed};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, LocalFree, SetHandleInformation, BOOL, ERROR_SUCCESS, FALSE,
        HANDLE, HANDLE_FLAG_INHERIT, HLOCAL, INVALID_HANDLE_VALUE, TRUE, WAIT_OBJECT_0,
        WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Security::Authorization::{
        GetNamedSecurityInfoW, SetEntriesInAclW, SetNamedSecurityInfoW, EXPLICIT_ACCESS_W,
        GRANT_ACCESS, REVOKE_ACCESS, SE_FILE_OBJECT, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
    };
    use windows_sys::Win32::Security::Isolation::{
        CreateAppContainerProfile, DeleteAppContainerProfile,
        DeriveAppContainerSidFromAppContainerName,
    };
    use windows_sys::Win32::Security::{
        CreateWellKnownSid, FreeSid, WinCapabilityInternetClientSid, ACL,
        DACL_SECURITY_INFORMATION, PSID, SECURITY_ATTRIBUTES, SECURITY_CAPABILITIES,
        SID_AND_ATTRIBUTES, SUB_CONTAINERS_AND_OBJECTS_INHERIT,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ALL_ACCESS, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectCpuRateControlInformation,
        JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
        JOBOBJECT_CPU_RATE_CONTROL_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_CPU_RATE_CONTROL_ENABLE, JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP,
        JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_JOB_MEMORY,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::{
        CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess,
        InitializeProcThreadAttributeList, ResumeThread, UpdateProcThreadAttribute,
        WaitForSingleObject, CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT,
        EXTENDED_STARTUPINFO_PRESENT, LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION,
        PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
        STARTF_USESTDHANDLES, STARTUPINFOEXW,
    };

    const HRESULT_ALREADY_EXISTS: i32 = 0x8007_00B7_u32 as i32;
    const SE_GROUP_ENABLED: u32 = 0x0000_0004;

    fn to_wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    struct RawHandleGuard(HANDLE);
    impl Drop for RawHandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    struct JobHandleGuard(HANDLE);
    impl Drop for JobHandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                unsafe {
                    TerminateJobObject(self.0, 1);
                    CloseHandle(self.0);
                }
            }
        }
    }

    struct AppContainerGuard {
        profile_name_w: Vec<u16>,
        sid: PSID,
    }
    impl Drop for AppContainerGuard {
        fn drop(&mut self) {
            unsafe {
                if !self.sid.is_null() {
                    FreeSid(self.sid);
                }
                let _ = DeleteAppContainerProfile(self.profile_name_w.as_ptr());
            }
        }
    }

    struct MountAclGuard {
        path_w: Vec<u16>,
        sid: PSID,
    }
    impl Drop for MountAclGuard {
        fn drop(&mut self) {
            let _ = unsafe { modify_directory_sid_dacl(&self.path_w, self.sid, 0, false) };
        }
    }

    struct AttrListGuard(Vec<u8>);
    impl Drop for AttrListGuard {
        fn drop(&mut self) {
            if !self.0.is_empty() {
                unsafe {
                    DeleteProcThreadAttributeList(
                        self.0.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST
                    );
                }
            }
        }
    }

    unsafe fn modify_directory_sid_dacl(
        path_w: &[u16],
        sid: PSID,
        access_mask: u32,
        grant: bool,
    ) -> Result<(), SandboxError> {
        let mut old_dacl: *mut ACL = null_mut();
        let mut sd = null_mut();
        let err = GetNamedSecurityInfoW(
            path_w.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut old_dacl,
            null_mut(),
            &mut sd,
        );
        if err != ERROR_SUCCESS {
            return Err(SandboxError::ExecutionFailed(format!(
                "GetNamedSecurityInfoW failed with Win32 error {err}"
            )));
        }

        let ea = EXPLICIT_ACCESS_W {
            grfAccessPermissions: access_mask,
            grfAccessMode: if grant { GRANT_ACCESS } else { REVOKE_ACCESS },
            grfInheritance: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
            Trustee: TRUSTEE_W {
                pMultipleTrustee: null_mut(),
                MultipleTrusteeOperation: 0,
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_UNKNOWN,
                ptstrName: sid as *mut u16,
            },
        };

        let mut new_dacl: *mut ACL = null_mut();
        let set_err = SetEntriesInAclW(1, &ea, old_dacl, &mut new_dacl);
        if !sd.is_null() {
            LocalFree(sd as HLOCAL);
        }
        if set_err != ERROR_SUCCESS {
            return Err(SandboxError::ExecutionFailed(format!(
                "SetEntriesInAclW failed with Win32 error {set_err}"
            )));
        }

        let apply_err = SetNamedSecurityInfoW(
            path_w.as_ptr() as *mut u16,
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            new_dacl,
            null_mut(),
        );
        if !new_dacl.is_null() {
            LocalFree(new_dacl as HLOCAL);
        }
        if apply_err != ERROR_SUCCESS {
            return Err(SandboxError::ExecutionFailed(format!(
                "SetNamedSecurityInfoW failed with Win32 error {apply_err}"
            )));
        }
        Ok(())
    }

    // 1. Create a per-run Windows AppContainer profile & SID
    let profile_name = format!("MyAgent.Sandbox.{run_id}");
    let profile_name_w = to_wide_null(&profile_name);
    let display_name_w = to_wide_null("MyAgent Isolated Sandbox");
    let description_w = to_wide_null("Ephemeral AppContainer sandbox created by MyAgent");

    let mut appcontainer_sid: PSID = null_mut();
    let hr = unsafe {
        CreateAppContainerProfile(
            profile_name_w.as_ptr(),
            display_name_w.as_ptr(),
            description_w.as_ptr(),
            null(),
            0,
            &mut appcontainer_sid,
        )
    };
    if hr == HRESULT_ALREADY_EXISTS {
        let derive_hr = unsafe {
            DeriveAppContainerSidFromAppContainerName(
                profile_name_w.as_ptr(),
                &mut appcontainer_sid,
            )
        };
        if derive_hr < 0 || appcontainer_sid.is_null() {
            return Err(SandboxError::ExecutionFailed(format!(
                "DeriveAppContainerSidFromAppContainerName failed: 0x{:08X}",
                derive_hr as u32
            )));
        }
    } else if hr < 0 || appcontainer_sid.is_null() {
        return Err(SandboxError::ExecutionFailed(format!(
            "CreateAppContainerProfile failed: 0x{:08X}",
            hr as u32
        )));
    }

    let _ac_guard = AppContainerGuard {
        profile_name_w,
        sid: appcontainer_sid,
    };

    // 2. Grant the AppContainer SID explicit access ONLY to the isolated scratch dir & validated mounts
    let scratch_display = normalize_display_path(scratch_dir);
    let scratch_w = to_wide_null(&scratch_display);
    unsafe {
        modify_directory_sid_dacl(&scratch_w, appcontainer_sid, FILE_ALL_ACCESS, true)?;
    }

    let mut _mount_acl_guards: Vec<MountAclGuard> = Vec::with_capacity(mounts.len());
    for m in mounts {
        let mount_w = to_wide_null(&m.host_display);
        let mask = if m.mode == "rw" {
            FILE_ALL_ACCESS
        } else {
            FILE_GENERIC_READ | FILE_GENERIC_EXECUTE
        };
        unsafe {
            modify_directory_sid_dacl(&mount_w, appcontainer_sid, mask, true)?;
        }
        _mount_acl_guards.push(MountAclGuard {
            path_w: mount_w,
            sid: appcontainer_sid,
        });
    }

    // 3. Configure Windows Job Object (kill-on-close, memory cap, active process limit, CPU hard cap)
    let job_handle = unsafe { CreateJobObjectW(null(), null()) };
    if job_handle.is_null() {
        return Err(SandboxError::ExecutionFailed(format!(
            "CreateJobObjectW failed: {}",
            unsafe { GetLastError() }
        )));
    }
    let job_guard = JobHandleGuard(job_handle);

    let mut ext_limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
    ext_limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_JOB_MEMORY
        | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
    ext_limits.BasicLimitInformation.ActiveProcessLimit = config.max_processes;
    ext_limits.JobMemoryLimit = (config.memory_limit_mb as usize) * 1024 * 1024;

    let ext_ok = unsafe {
        SetInformationJobObject(
            job_guard.0,
            JobObjectExtendedLimitInformation,
            &ext_limits as *const _ as *const _,
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if ext_ok == 0 {
        return Err(SandboxError::ExecutionFailed(format!(
            "SetInformationJobObject(ExtendedLimit) failed: {}",
            unsafe { GetLastError() }
        )));
    }

    let mut cpu_limits: JOBOBJECT_CPU_RATE_CONTROL_INFORMATION = unsafe { zeroed() };
    cpu_limits.ControlFlags =
        JOB_OBJECT_CPU_RATE_CONTROL_ENABLE | JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP;
    cpu_limits.Anonymous.CpuRate = (config.cpu_limit_percent * 100).clamp(100, 10_000);
    let _ = unsafe {
        SetInformationJobObject(
            job_guard.0,
            JobObjectCpuRateControlInformation,
            &cpu_limits as *const _ as *const _,
            size_of::<JOBOBJECT_CPU_RATE_CONTROL_INFORMATION>() as u32,
        )
    };

    // 4. Configure AppContainer Security Capabilities (network disabled unless explicitly toggled on)
    let mut net_cap_sid_buf = [0u8; 68];
    let mut cap_list: Vec<SID_AND_ATTRIBUTES> = Vec::new();
    if config.network_enabled {
        let mut sid_len = net_cap_sid_buf.len() as u32;
        let ok = unsafe {
            CreateWellKnownSid(
                WinCapabilityInternetClientSid,
                null_mut(),
                net_cap_sid_buf.as_mut_ptr() as PSID,
                &mut sid_len,
            )
        };
        if ok != 0 {
            cap_list.push(SID_AND_ATTRIBUTES {
                Sid: net_cap_sid_buf.as_mut_ptr() as PSID,
                Attributes: SE_GROUP_ENABLED,
            });
        }
    }

    let mut sec_caps = SECURITY_CAPABILITIES {
        AppContainerSid: appcontainer_sid,
        Capabilities: if cap_list.is_empty() {
            null_mut()
        } else {
            cap_list.as_mut_ptr()
        },
        CapabilityCount: cap_list.len() as u32,
        Reserved: 0,
    };

    // 5. Create inheritable stdout/stderr pipes (restricting inheritance to ONLY these two handles)
    let sa = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: null_mut(),
        bInheritHandle: TRUE,
    };
    let mut stdout_read: HANDLE = null_mut();
    let mut stdout_write: HANDLE = null_mut();
    let mut stderr_read: HANDLE = null_mut();
    let mut stderr_write: HANDLE = null_mut();

    if unsafe { CreatePipe(&mut stdout_read, &mut stdout_write, &sa, 0) } == 0 {
        return Err(SandboxError::ExecutionFailed(format!(
            "CreatePipe(stdout) failed: {}",
            unsafe { GetLastError() }
        )));
    }
    let stdout_read_owned = unsafe { OwnedHandle::from_raw_handle(stdout_read as _) };
    let mut stdout_write_guard = Some(RawHandleGuard(stdout_write));

    if unsafe { CreatePipe(&mut stderr_read, &mut stderr_write, &sa, 0) } == 0 {
        return Err(SandboxError::ExecutionFailed(format!(
            "CreatePipe(stderr) failed: {}",
            unsafe { GetLastError() }
        )));
    }
    let stderr_read_owned = unsafe { OwnedHandle::from_raw_handle(stderr_read as _) };
    let mut stderr_write_guard = Some(RawHandleGuard(stderr_write));

    unsafe {
        SetHandleInformation(stdout_read, HANDLE_FLAG_INHERIT, 0);
        SetHandleInformation(stderr_read, HANDLE_FLAG_INHERIT, 0);
    }

    let mut inherited_handles = [stdout_write, stderr_write];

    // 6. Initialize ProcThreadAttributeList with SECURITY_CAPABILITIES + HANDLE_LIST
    let mut attr_size: usize = 0;
    unsafe {
        InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut attr_size);
    }
    let mut attr_guard = AttrListGuard(vec![0u8; attr_size]);
    let attr_list = attr_guard.0.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST;
    if unsafe { InitializeProcThreadAttributeList(attr_list, 2, 0, &mut attr_size) } == 0 {
        return Err(SandboxError::ExecutionFailed(format!(
            "InitializeProcThreadAttributeList failed: {}",
            unsafe { GetLastError() }
        )));
    }

    if unsafe {
        UpdateProcThreadAttribute(
            attr_list,
            0,
            PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES as usize,
            &mut sec_caps as *mut _ as *const _,
            size_of::<SECURITY_CAPABILITIES>(),
            null_mut(),
            null_mut(),
        )
    } == 0
    {
        return Err(SandboxError::ExecutionFailed(format!(
            "UpdateProcThreadAttribute(SECURITY_CAPABILITIES) failed: {}",
            unsafe { GetLastError() }
        )));
    }

    if unsafe {
        UpdateProcThreadAttribute(
            attr_list,
            0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            inherited_handles.as_mut_ptr() as *const _,
            size_of::<[HANDLE; 2]>(),
            null_mut(),
            null_mut(),
        )
    } == 0
    {
        return Err(SandboxError::ExecutionFailed(format!(
            "UpdateProcThreadAttribute(HANDLE_LIST) failed: {}",
            unsafe { GetLastError() }
        )));
    }

    // 7. Build sanitized, alphabetically sorted Unicode environment block (zero host secret leakage!)
    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    let system_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
    let comspec = format!(r"{system_root}\System32\cmd.exe");
    let mut env_entries = vec![
        format!("APPDATA={scratch_display}"),
        format!("ComSpec={comspec}"),
        format!("LOCALAPPDATA={scratch_display}"),
        format!("MYAGENT_SANDBOX_DIR={scratch_display}"),
        format!(
            "PATH={system_root}\\System32;{system_root};{system_root}\\System32\\WindowsPowerShell\\v1.0"
        ),
        "PATHEXT=.COM;.EXE;.BAT;.CMD".to_string(),
        format!("SystemDrive={system_drive}"),
        format!("SystemRoot={system_root}"),
        format!("TEMP={scratch_display}"),
        format!("TMP={scratch_display}"),
        format!("USERPROFILE={scratch_display}"),
        format!("windir={system_root}"),
    ];
    env_entries.sort_by_key(|entry| entry.split('=').next().unwrap_or("").to_ascii_uppercase());
    let mut env_block: Vec<u16> = Vec::new();
    for entry in &env_entries {
        env_block.extend(OsStr::new(entry).encode_wide());
        env_block.push(0);
    }
    env_block.push(0);

    // 8. CreateProcessW suspended inside AppContainer, assign to Job Object, then ResumeThread
    let mut startup: STARTUPINFOEXW = unsafe { zeroed() };
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = null_mut();
    startup.StartupInfo.hStdOutput = stdout_write;
    startup.StartupInfo.hStdError = stderr_write;
    startup.lpAttributeList = attr_list;

    let app_w = to_wide_null(&comspec);
    let mut cmdline_w = to_wide_null(&format!("\"{comspec}\" /d /s /c {command}"));
    let mut pi: PROCESS_INFORMATION = unsafe { zeroed() };

    let created: BOOL = unsafe {
        CreateProcessW(
            app_w.as_ptr(),
            cmdline_w.as_mut_ptr(),
            null(),
            null(),
            TRUE,
            EXTENDED_STARTUPINFO_PRESENT
                | CREATE_SUSPENDED
                | CREATE_NO_WINDOW
                | CREATE_UNICODE_ENVIRONMENT,
            env_block.as_ptr() as *const _,
            scratch_w.as_ptr(),
            &startup.StartupInfo,
            &mut pi,
        )
    };

    // Always close parent's write ends immediately after CreateProcessW so readers see EOF cleanly
    drop(stdout_write_guard.take());
    drop(stderr_write_guard.take());

    if created == FALSE {
        return Err(SandboxError::ExecutionFailed(format!(
            "CreateProcessW(AppContainer) failed with Win32 error {}",
            unsafe { GetLastError() }
        )));
    }

    let proc_guard = RawHandleGuard(pi.hProcess);
    let thread_guard = RawHandleGuard(pi.hThread);

    if unsafe { AssignProcessToJobObject(job_guard.0, proc_guard.0) } == 0 {
        return Err(SandboxError::ExecutionFailed(format!(
            "AssignProcessToJobObject failed with Win32 error {}",
            unsafe { GetLastError() }
        )));
    }

    let stdout_file = std::fs::File::from(stdout_read_owned);
    let stderr_file = std::fs::File::from(stderr_read_owned);
    let out_thread = std::thread::spawn(move || read_capped_stream(stdout_file));
    let err_thread = std::thread::spawn(move || read_capped_stream(stderr_file));

    if unsafe { ResumeThread(thread_guard.0) } == u32::MAX {
        return Err(SandboxError::ExecutionFailed(format!(
            "ResumeThread failed with Win32 error {}",
            unsafe { GetLastError() }
        )));
    }

    let timeout_ms =
        u32::try_from(u64::from(config.timeout_seconds) * 1000).unwrap_or(u32::MAX - 1);
    let wait_res = unsafe { WaitForSingleObject(proc_guard.0, timeout_ms) };

    let (exit_code, timed_out) = if wait_res == WAIT_OBJECT_0 {
        let mut code: u32 = 0;
        let ok = unsafe { GetExitCodeProcess(proc_guard.0, &mut code) };
        // Terminate the entire Job Object so no detached grandchild survives after root exits!
        unsafe {
            TerminateJobObject(job_guard.0, 0);
        }
        (if ok != 0 { Some(code as i32) } else { None }, false)
    } else if wait_res == WAIT_TIMEOUT {
        unsafe {
            TerminateJobObject(job_guard.0, 1);
        }
        (None, true)
    } else {
        unsafe {
            TerminateJobObject(job_guard.0, 1);
        }
        return Err(SandboxError::ExecutionFailed(format!(
            "WaitForSingleObject failed: 0x{wait_res:08X}"
        )));
    };

    // Ensure all handles to the job/process are terminated before joining pipe readers
    drop(proc_guard);
    drop(thread_guard);
    drop(job_guard);

    let out_bytes = out_thread.join().unwrap_or_default();
    let err_bytes = err_thread.join().unwrap_or_default();

    Ok(ToolRunOutput {
        exit_code,
        timed_out,
        stdout: decode_os_output(&out_bytes),
        stderr: decode_os_output(&err_bytes),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    type RecordedCallLog = Arc<Mutex<Vec<(String, Vec<String>)>>>;

    struct MockRuntimeRunner {
        windows: bool,
        docker_version: Option<String>,
        podman_version: Option<String>,
        wsl_output: Option<String>,
        exec_timed_out: bool,
        calls: RecordedCallLog,
    }

    impl RuntimeProbeAndRunner for MockRuntimeRunner {
        fn is_windows(&self) -> bool {
            self.windows
        }

        fn run_command(
            &self,
            program: &str,
            args: &[String],
            _timeout: Duration,
        ) -> Result<ToolRunOutput, SandboxError> {
            self.calls
                .lock()
                .unwrap()
                .push((program.to_string(), args.to_vec()));

            if program == "docker" && args.first().map(String::as_str) == Some("info") {
                return match &self.docker_version {
                    Some(v) => Ok(ToolRunOutput {
                        exit_code: Some(0),
                        timed_out: false,
                        stdout: format!("{v}\n"),
                        stderr: String::new(),
                    }),
                    None => Err(SandboxError::ExecutionFailed("not found".to_string())),
                };
            }
            if program == "podman" && args.first().map(String::as_str) == Some("info") {
                return match &self.podman_version {
                    Some(v) => Ok(ToolRunOutput {
                        exit_code: Some(0),
                        timed_out: false,
                        stdout: format!("{v}\n"),
                        stderr: String::new(),
                    }),
                    None => Err(SandboxError::ExecutionFailed("not found".to_string())),
                };
            }
            if program == "wsl" {
                return match &self.wsl_output {
                    Some(out) => Ok(ToolRunOutput {
                        exit_code: Some(0),
                        timed_out: false,
                        stdout: out.clone(),
                        stderr: String::new(),
                    }),
                    None => Err(SandboxError::ExecutionFailed("not found".to_string())),
                };
            }
            if args.first().map(String::as_str) == Some("run") {
                return Ok(ToolRunOutput {
                    exit_code: if self.exec_timed_out { None } else { Some(0) },
                    timed_out: self.exec_timed_out,
                    stdout: "hello from container sk-proj-1234567890ABCDEFGHIJKLMN\n".to_string(),
                    stderr: String::new(),
                });
            }
            Ok(ToolRunOutput {
                exit_code: Some(0),
                timed_out: false,
                stdout: String::new(),
                stderr: String::new(),
            })
        }
    }

    struct TestEnv {
        base: PathBuf,
        db_conn: Mutex<Connection>,
        fs_guard: FsPolicyGuard,
        scrubber: SecretScrubber,
    }

    impl TestEnv {
        fn new(name: &str) -> Self {
            let base =
                std::env::temp_dir().join(format!("myagent_sandbox_{name}_{}", Uuid::new_v4()));
            let data_dir = base.join(".myagent");
            fs::create_dir_all(&data_dir).unwrap();
            let conn = db::init_database(&data_dir.join("myagent.db")).unwrap();
            let fs_guard = FsPolicyGuard::new(&data_dir).unwrap();
            let scrubber = SecretScrubber::new();
            Self {
                base,
                db_conn: Mutex::new(conn),
                fs_guard,
                scrubber,
            }
        }
    }

    impl Drop for TestEnv {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    #[test]
    fn auto_detects_docker_podman_wsl2_and_zero_config_windows_native() {
        let calls = Arc::new(Mutex::new(Vec::new()));

        // Case 1: Docker + WSL2 + Windows Native available -> recommends docker
        let mgr_docker = SandboxManager::with_runner(Box::new(MockRuntimeRunner {
            windows: true,
            docker_version: Some("27.3.1".to_string()),
            podman_version: None,
            wsl_output: Some(
                "  NAME      STATE           VERSION\n* Ubuntu    Running         2\n".to_string(),
            ),
            exec_timed_out: false,
            calls: Arc::clone(&calls),
        }));
        let env1 = mgr_docker.detect_environment();
        assert_eq!(env1.recommended_backend.as_deref(), Some("docker"));
        assert!(env1.backends.iter().any(|b| b.backend == "docker"
            && b.available
            && b.version.as_deref() == Some("27.3.1")));
        assert!(env1
            .backends
            .iter()
            .any(|b| b.backend == "wsl2" && b.available));
        assert!(env1
            .backends
            .iter()
            .any(|b| b.backend == "windows_native" && b.available));

        // Case 2: No Docker, Podman available -> recommends podman
        let mgr_podman = SandboxManager::with_runner(Box::new(MockRuntimeRunner {
            windows: true,
            docker_version: None,
            podman_version: Some("5.2.0".to_string()),
            wsl_output: None,
            exec_timed_out: false,
            calls: Arc::clone(&calls),
        }));
        let env2 = mgr_podman.detect_environment();
        assert_eq!(env2.recommended_backend.as_deref(), Some("podman"));

        // Case 3: Neither Docker nor Podman installed on Windows -> zero-config fallback to windows_native!
        let mgr_native = SandboxManager::with_runner(Box::new(MockRuntimeRunner {
            windows: true,
            docker_version: None,
            podman_version: None,
            wsl_output: None,
            exec_timed_out: false,
            calls: Arc::clone(&calls),
        }));
        let env3 = mgr_native.detect_environment();
        assert_eq!(env3.recommended_backend.as_deref(), Some("windows_native"));
    }

    #[test]
    fn enforces_container_mount_policies_resource_limits_network_toggle_and_timeout_cleanup() {
        let env = TestEnv::new("container");
        let ro_dir = env.base.join("docs_ro");
        let full_dir = env.base.join("work_full");
        let unpermitted_dir = env.base.join("host_private");
        fs::create_dir_all(&ro_dir).unwrap();
        fs::create_dir_all(&full_dir).unwrap();
        fs::create_dir_all(&unpermitted_dir).unwrap();

        {
            let mut conn = env.db_conn.lock().unwrap();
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

        let calls = Arc::new(Mutex::new(Vec::new()));
        let mgr = SandboxManager::with_runner(Box::new(MockRuntimeRunner {
            windows: true,
            docker_version: Some("27.3.1".to_string()),
            podman_version: None,
            wsl_output: None,
            exec_timed_out: true,
            calls: Arc::clone(&calls),
        }));

        // 1. Reject unpermitted host directory mount
        let err_unpermitted = mgr.execute_command_shared(
            &env.db_conn,
            &env.fs_guard,
            &env.scrubber,
            "agent",
            "ls /mnt/private",
            &[SandboxMountSpec {
                host_path: unpermitted_dir.display().to_string(),
                container_path: "/mnt/private".to_string(),
                mode: "ro".to_string(),
            }],
            Some("docker"),
            None,
        );
        assert!(matches!(err_unpermitted, Err(SandboxError::MountDenied(_))));

        // 2. Reject mounting RO policy folder as :rw
        let err_ro_rw = mgr.execute_command_shared(
            &env.db_conn,
            &env.fs_guard,
            &env.scrubber,
            "agent",
            "touch /mnt/docs/hack",
            &[SandboxMountSpec {
                host_path: ro_dir.display().to_string(),
                container_path: "/mnt/docs".to_string(),
                mode: "rw".to_string(),
            }],
            Some("docker"),
            None,
        );
        assert!(matches!(err_ro_rw, Err(SandboxError::MountDenied(_))));

        // 3. Reject mounting `.myagent` data dir
        let err_data_dir = mgr.execute_command_shared(
            &env.db_conn,
            &env.fs_guard,
            &env.scrubber,
            "agent",
            "ls /mnt/data",
            &[SandboxMountSpec {
                host_path: env.base.join(".myagent").display().to_string(),
                container_path: "/mnt/data".to_string(),
                mode: "ro".to_string(),
            }],
            Some("docker"),
            None,
        );
        assert!(matches!(err_data_dir, Err(SandboxError::MountDenied(_))));

        // 4. Valid :ro + :rw mounts with network disabled + timeout cleanup + stdout secret scrubbing!
        let cfg = SandboxConfig {
            preferred_backend: "docker".to_string(),
            memory_limit_mb: 256,
            cpu_limit_percent: 50,
            max_processes: 16,
            timeout_seconds: 5,
            network_enabled: false,
            container_image: "alpine:3.20".to_string(),
        };
        let res = mgr
            .execute_command_shared(
                &env.db_conn,
                &env.fs_guard,
                &env.scrubber,
                "agent",
                "ls /mnt/docs",
                &[
                    SandboxMountSpec {
                        host_path: ro_dir.display().to_string(),
                        container_path: "/mnt/docs".to_string(),
                        mode: "ro".to_string(),
                    },
                    SandboxMountSpec {
                        host_path: full_dir.display().to_string(),
                        container_path: "/mnt/work".to_string(),
                        mode: "rw".to_string(),
                    },
                ],
                Some("docker"),
                Some(cfg),
            )
            .unwrap();

        assert_eq!(res.backend_used, "docker");
        assert!(res.timed_out);
        assert!(!res.stdout.contains("sk-proj-1234567890"));
        assert!(res.stdout.contains("[REDACTED:openai_key]"));

        // Verify hardened Docker CLI flags AND `docker rm -f <container>` timeout cleanup!
        let recorded = calls.lock().unwrap();
        let run_call = recorded
            .iter()
            .find(|(prog, args)| {
                prog == "docker" && args.first().map(String::as_str) == Some("run")
            })
            .expect("expected docker run invocation");
        assert!(run_call.1.contains(&"--cap-drop=ALL".to_string()));
        assert!(run_call.1.contains(&"--read-only".to_string()));
        assert!(run_call.1.contains(&"--network".to_string()));
        assert!(run_call.1.contains(&"none".to_string()));
        assert!(run_call.1.contains(&"256m".to_string()));
        assert!(run_call.1.contains(&"0.50".to_string()));
        assert!(run_call.1.contains(&"16".to_string()));
        assert!(run_call.1.iter().any(|a| a.ends_with(":/mnt/docs:ro")));
        assert!(run_call.1.iter().any(|a| a.ends_with(":/mnt/work:rw")));

        let rm_call = recorded.iter().find(|(prog, args)| {
            prog == "docker" && args.first().map(String::as_str) == Some("rm")
        });
        assert!(
            rm_call.is_some(),
            "timed-out container MUST be force-removed with docker rm -f"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn enforces_real_windows_appcontainer_host_isolation_ro_mount_and_job_object_timeout() {
        let env = TestEnv::new("win_native_live");
        let host_secret_dir = env.base.join("host_secret_outside");
        let mounted_ro_dir = env.base.join("mounted_ro");
        fs::create_dir_all(&host_secret_dir).unwrap();
        fs::create_dir_all(&mounted_ro_dir).unwrap();

        let host_secret_file = host_secret_dir.join("secret.txt");
        let ro_file = mounted_ro_dir.join("readme.txt");
        fs::write(&host_secret_file, "TOP_SECRET_HOST_CONTENT_999").unwrap();
        fs::write(&ro_file, "ALLOWED_RO_CONTENT_123").unwrap();

        {
            let mut conn = env.db_conn.lock().unwrap();
            env.fs_guard
                .upsert_policy(
                    &mut conn,
                    &mounted_ro_dir.display().to_string(),
                    "ro",
                    true,
                    None,
                )
                .unwrap();
        }

        let mgr = SandboxManager::new();
        let cfg = SandboxConfig {
            preferred_backend: "windows_native".to_string(),
            memory_limit_mb: 256,
            cpu_limit_percent: 50,
            max_processes: 16,
            timeout_seconds: 10,
            network_enabled: false,
            container_image: "alpine:3.20".to_string(),
        };

        // 1. Sandboxed AppContainer process MUST NOT be able to read unmounted host file!
        let read_host_res = mgr
            .execute_command_shared(
                &env.db_conn,
                &env.fs_guard,
                &env.scrubber,
                "agent",
                &format!("type \"{}\"", host_secret_file.display()),
                &[],
                Some("windows_native"),
                Some(cfg.clone()),
            )
            .unwrap();
        assert_eq!(read_host_res.backend_used, "windows_native");
        assert!(!read_host_res.timed_out);
        assert_ne!(read_host_res.exit_code, Some(0));
        assert!(
            !read_host_res.stdout.contains("TOP_SECRET_HOST_CONTENT_999"),
            "AppContainer MUST NOT read unmounted host files! stdout={:?} stderr={:?}",
            read_host_res.stdout,
            read_host_res.stderr
        );

        // 2. Sandboxed AppContainer process CAN read mounted :ro file and write in scratch dir,
        //    but CANNOT modify or delete files in the :ro mount!
        let ro_mounts = vec![SandboxMountSpec {
            host_path: mounted_ro_dir.display().to_string(),
            container_path: "/mnt/ro".to_string(),
            mode: "ro".to_string(),
        }];
        let ro_test_cmd = format!(
            "type \"{ro}\" && echo scratch_ok > scratch.txt && type scratch.txt && (echo tampered > \"{ro}\" || echo WRITE_DENIED)",
            ro = ro_file.display()
        );
        let ro_res = mgr
            .execute_command_shared(
                &env.db_conn,
                &env.fs_guard,
                &env.scrubber,
                "agent",
                &ro_test_cmd,
                &ro_mounts,
                Some("windows_native"),
                Some(cfg.clone()),
            )
            .unwrap();
        assert!(
            ro_res.stdout.contains("ALLOWED_RO_CONTENT_123"),
            "AppContainer should read mounted :ro file; stdout={:?} stderr={:?}",
            ro_res.stdout,
            ro_res.stderr
        );
        assert!(ro_res.stdout.contains("scratch_ok"));
        assert!(ro_res.stdout.contains("WRITE_DENIED"));
        assert_eq!(
            fs::read_to_string(&ro_file).unwrap(),
            "ALLOWED_RO_CONTENT_123",
            ":ro mounted file MUST remain unmodified!"
        );
        // Ephemeral scratch dir MUST be cleaned up automatically after execution
        assert!(!Path::new(&ro_res.scratch_dir).exists());

        // 3. Network isolation: with `network_enabled: false`, AppContainer denies socket access (`ping`)!
        let net_res = mgr
            .execute_command_shared(
                &env.db_conn,
                &env.fs_guard,
                &env.scrubber,
                "agent",
                "ping -n 1 127.0.0.1",
                &[],
                Some("windows_native"),
                Some(cfg.clone()),
            )
            .unwrap();
        assert_ne!(
            net_res.exit_code,
            Some(0),
            "AppContainer without network capability MUST deny network access"
        );

        // 4. Timeout enforcement: Job Object MUST cleanly terminate a runaway child process tree on timeout!
        let timeout_cfg = SandboxConfig {
            timeout_seconds: 1,
            ..cfg
        };
        let timeout_res = mgr
            .execute_command_shared(
                &env.db_conn,
                &env.fs_guard,
                &env.scrubber,
                "agent",
                "(echo :loop & echo goto loop) > spin.bat && cmd /c spin.bat",
                &[],
                Some("windows_native"),
                Some(timeout_cfg),
            )
            .unwrap();
        assert!(
            timeout_res.timed_out,
            "Expected Job Object timeout termination, got {timeout_res:?}"
        );
        assert!(timeout_res.exit_code.is_none());
        assert!(!Path::new(&timeout_res.scratch_dir).exists());

        // 5. Verify audit_logs recorded sandbox executions
        let conn = env.db_conn.lock().unwrap();
        let logs = db::list_audit_logs(&conn, 20).unwrap();
        assert!(logs
            .iter()
            .any(|l| l.action == "sandbox.execute" && l.status == "timeout"));
        assert!(logs
            .iter()
            .any(|l| l.action == "sandbox.execute" && l.status == "ok"));
    }
}
