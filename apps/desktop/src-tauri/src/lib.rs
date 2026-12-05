mod chat_manager;
mod command_guard;
mod data_dir;
mod db;
mod fs_guard;
mod hf_hub;
mod llama_manager;
mod sandbox;
mod scrubber;
mod supervisor;
mod telemetry;
mod vault;

use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::{Manager, RunEvent, State};
use zeroize::Zeroizing;

use crate::chat_manager::{
    prepare_attachment_from_bytes, prepare_attachment_from_path, ChatAttachment, ChatConversation,
    ChatConversationDetail, ChatConversationPatch, ChatExportPayload, ChatFolder, ChatManager,
    ChatSearchHit, ChatSendRequest, ChatSendResult, ChatStreamStatus,
};
use crate::command_guard::{
    CommandAssessment, CommandGuard, CommandSubmissionResult, HitlApprovalRequest, NtfsAclStatus,
};
use crate::db::{AppSettings, AuditLogEntry, LanguagePreferences, SidebarLayout};
use crate::fs_guard::{FsPolicyGuard, FsPolicyRule, ShadowBackupEntry};
use crate::hf_hub::{
    calculate_vram_estimate, HfDownloadProgress, HfDownloadSettings, HfHubManager, HfModelDetail,
    HfModelSummary, HfSearchQuery, HfSupportedFormats, HfTokenStatus, LocalModelRecord,
    VramEstimateRequest, VramEstimateResponse,
};
use crate::llama_manager::{
    LlamaBinaryRecord, LlamaBinaryStatus, LlamaInstallProgress, LlamaManager, LlamaModelConfig,
    LlamaModelConfigInput, LlamaReleaseInfo, LlamaSlotStatus,
};
use crate::sandbox::{
    SandboxConfig, SandboxEnvironmentStatus, SandboxExecutionResult, SandboxManager,
    SandboxMountSpec,
};
use crate::scrubber::{ScrubResult, SecretScrubber};
use crate::supervisor::{ProcessSupervisor, SidecarStatus};
use crate::telemetry::{HardwareTelemetry, TelemetryMonitor};
use crate::vault::{CredentialVault, VaultEntryInput, VaultEntrySummary, VaultStatus};

pub struct AppState {
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    pub db_conn: Arc<Mutex<rusqlite::Connection>>,
    pub supervisor: Arc<ProcessSupervisor>,
    pub telemetry: Arc<TelemetryMonitor>,
    pub vault: Arc<CredentialVault>,
    pub scrubber: Arc<SecretScrubber>,
    pub fs_guard: Arc<FsPolicyGuard>,
    pub command_guard: Arc<CommandGuard>,
    pub sandbox: Arc<SandboxManager>,
    pub llama_manager: Arc<LlamaManager>,
    pub hf_hub: Arc<HfHubManager>,
    pub chat_manager: Arc<ChatManager>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapInfo {
    pub data_dir: String,
    pub db_path: String,
    pub sidecar: SidecarStatus,
}

#[tauri::command]
fn get_bootstrap_info(state: State<'_, AppState>) -> BootstrapInfo {
    BootstrapInfo {
        data_dir: state.data_dir.display().to_string(),
        db_path: state.db_path.display().to_string(),
        sidecar: state.supervisor.status(),
    }
}

#[tauri::command]
fn get_language_preferences(state: State<'_, AppState>) -> Result<LanguagePreferences, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    db::get_language_preferences(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_language_preferences(
    state: State<'_, AppState>,
    preferences: LanguagePreferences,
) -> Result<LanguagePreferences, String> {
    let mut conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    db::set_language_preferences(&mut conn, &preferences).map_err(|e| e.to_string())?;
    Ok(preferences)
}

#[tauri::command]
fn get_sidebar_layout(state: State<'_, AppState>) -> Result<SidebarLayout, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    db::get_sidebar_layout(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_sidebar_layout(
    state: State<'_, AppState>,
    layout: SidebarLayout,
) -> Result<SidebarLayout, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    db::set_sidebar_layout(&conn, &layout).map_err(|e| e.to_string())?;
    Ok(layout)
}

#[tauri::command]
fn get_app_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    db::get_app_settings(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_app_settings(
    state: State<'_, AppState>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    db::set_app_settings(&conn, &settings).map_err(|e| e.to_string())?;
    Ok(settings)
}

#[tauri::command]
fn get_hardware_telemetry(state: State<'_, AppState>) -> HardwareTelemetry {
    state.telemetry.snapshot()
}

#[tauri::command]
fn get_vault_status(state: State<'_, AppState>) -> Result<VaultStatus, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state.vault.status(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
fn list_vault_entries(state: State<'_, AppState>) -> Result<Vec<VaultEntrySummary>, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state.vault.list_entries(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
fn create_vault_entry(
    state: State<'_, AppState>,
    input: VaultEntryInput,
) -> Result<VaultEntrySummary, String> {
    let mut conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    let summary = state
        .vault
        .create_entry(&mut conn, &input)
        .map_err(|e| e.to_string())?;
    let _ = state.scrubber.refresh_from_vault(&state.vault, &conn);
    Ok(summary)
}

#[tauri::command]
fn update_vault_entry(
    state: State<'_, AppState>,
    id: String,
    input: VaultEntryInput,
) -> Result<VaultEntrySummary, String> {
    let mut conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    let summary = state
        .vault
        .update_entry(&mut conn, &id, &input)
        .map_err(|e| e.to_string())?;
    let _ = state.scrubber.refresh_from_vault(&state.vault, &conn);
    Ok(summary)
}

#[tauri::command]
fn delete_vault_entry(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let mut conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .vault
        .delete_entry(&mut conn, &id)
        .map_err(|e| e.to_string())?;
    let _ = state.scrubber.refresh_from_vault(&state.vault, &conn);
    Ok(())
}

#[tauri::command]
fn lock_vault(state: State<'_, AppState>) -> Result<VaultStatus, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    let lock_result = state.vault.lock(&conn);
    // Always drop vault secret patterns from scrubber RAM even if the SQLite audit write fails,
    // because CredentialVault::lock clears the in-memory MEK before recording the audit log.
    state.scrubber.clear_vault_secrets();
    lock_result.map_err(|e| e.to_string())?;
    state.vault.status(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
async fn unlock_vault(
    state: State<'_, AppState>,
    master_password: Option<String>,
) -> Result<VaultStatus, String> {
    let db_conn = Arc::clone(&state.db_conn);
    let vault = Arc::clone(&state.vault);
    let scrubber = Arc::clone(&state.scrubber);
    let master_password = master_password.map(Zeroizing::new);
    tauri::async_runtime::spawn_blocking(move || {
        let status = vault
            .unlock_shared(&db_conn, master_password.as_deref().map(String::as_str))
            .map_err(|e| e.to_string())?;
        if let Ok(conn) = db_conn.lock() {
            let _ = scrubber.refresh_from_vault(&vault, &conn);
        }
        Ok(status)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn set_vault_master_password(
    state: State<'_, AppState>,
    new_password: String,
    current_password: Option<String>,
) -> Result<VaultStatus, String> {
    let db_conn = Arc::clone(&state.db_conn);
    let vault = Arc::clone(&state.vault);
    let scrubber = Arc::clone(&state.scrubber);
    let new_password = Zeroizing::new(new_password);
    let current_password = current_password.map(Zeroizing::new);
    tauri::async_runtime::spawn_blocking(move || {
        let mut conn = db_conn.lock().map_err(|e| e.to_string())?;
        let status = vault
            .set_master_password(
                &mut conn,
                &new_password,
                current_password.as_deref().map(String::as_str),
            )
            .map_err(|e| e.to_string())?;
        let _ = scrubber.refresh_from_vault(&vault, &conn);
        Ok(status)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn disable_vault_master_password(
    state: State<'_, AppState>,
    current_password: String,
) -> Result<VaultStatus, String> {
    let db_conn = Arc::clone(&state.db_conn);
    let vault = Arc::clone(&state.vault);
    let scrubber = Arc::clone(&state.scrubber);
    let current_password = Zeroizing::new(current_password);
    tauri::async_runtime::spawn_blocking(move || {
        let mut conn = db_conn.lock().map_err(|e| e.to_string())?;
        let status = vault
            .disable_master_password(&mut conn, &current_password)
            .map_err(|e| e.to_string())?;
        let _ = scrubber.refresh_from_vault(&vault, &conn);
        Ok(status)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn set_vault_windows_hello(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<VaultStatus, String> {
    let db_conn = Arc::clone(&state.db_conn);
    let vault = Arc::clone(&state.vault);
    tauri::async_runtime::spawn_blocking(move || {
        vault
            .set_windows_hello_shared(&db_conn, enabled)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn list_audit_logs(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<Vec<AuditLogEntry>, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    db::list_audit_logs(&conn, limit.unwrap_or(50)).map_err(|e| e.to_string())
}

#[tauri::command]
fn scrub_text(
    state: State<'_, AppState>,
    text: String,
    channel: String,
) -> Result<ScrubResult, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .scrubber
        .sanitize_for_llm_context(&conn, &channel, "user", &text)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_fs_policies(state: State<'_, AppState>) -> Result<Vec<FsPolicyRule>, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .fs_guard
        .list_policies(&conn)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn upsert_fs_policy(
    state: State<'_, AppState>,
    root_path: String,
    tier: String,
    soft_delete: bool,
    label: Option<String>,
) -> Result<FsPolicyRule, String> {
    let mut conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .fs_guard
        .upsert_policy(&mut conn, &root_path, &tier, soft_delete, label.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_fs_policy(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let mut conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .fs_guard
        .delete_policy(&mut conn, &id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_shadow_backups(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<Vec<ShadowBackupEntry>, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .fs_guard
        .list_shadow_backups(&conn, limit.unwrap_or(50))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn restore_shadow_backup(
    state: State<'_, AppState>,
    backup_id: String,
) -> Result<ShadowBackupEntry, String> {
    let mut conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .fs_guard
        .restore_shadow_backup(&mut conn, &backup_id, "user")
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn evaluate_shell_command(
    state: State<'_, AppState>,
    dialect: String,
    command: String,
    working_dir: Option<String>,
) -> Result<CommandAssessment, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .command_guard
        .evaluate_command(
            &conn,
            &state.fs_guard,
            &state.scrubber,
            &dialect,
            &command,
            working_dir.as_deref(),
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn submit_shell_command(
    state: State<'_, AppState>,
    dialect: String,
    command: String,
    working_dir: Option<String>,
) -> Result<CommandSubmissionResult, String> {
    let mut conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .command_guard
        .submit_command(
            &mut conn,
            &state.fs_guard,
            &state.scrubber,
            "user",
            &dialect,
            &command,
            working_dir.as_deref(),
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_hitl_approvals(
    state: State<'_, AppState>,
    status_filter: Option<String>,
    limit: Option<usize>,
) -> Result<Vec<HitlApprovalRequest>, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .command_guard
        .list_hitl_approvals(&conn, status_filter.as_deref(), limit.unwrap_or(50))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn decide_hitl_approval(
    state: State<'_, AppState>,
    approval_id: String,
    approved: bool,
    decision_note: Option<String>,
) -> Result<HitlApprovalRequest, String> {
    let mut conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .command_guard
        .decide_hitl_approval(
            &mut conn,
            &state.scrubber,
            &approval_id,
            approved,
            decision_note.as_deref(),
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_fs_policy_ntfs_deny_delete(
    state: State<'_, AppState>,
    policy_id: String,
) -> Result<NtfsAclStatus, String> {
    let db_conn = Arc::clone(&state.db_conn);
    let fs_guard = Arc::clone(&state.fs_guard);
    let command_guard = Arc::clone(&state.command_guard);
    tauri::async_runtime::spawn_blocking(move || {
        command_guard
            .get_ntfs_deny_delete_status_shared(&db_conn, &fs_guard, &policy_id)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn set_fs_policy_ntfs_deny_delete(
    state: State<'_, AppState>,
    policy_id: String,
    enabled: bool,
) -> Result<NtfsAclStatus, String> {
    let db_conn = Arc::clone(&state.db_conn);
    let fs_guard = Arc::clone(&state.fs_guard);
    let command_guard = Arc::clone(&state.command_guard);
    tauri::async_runtime::spawn_blocking(move || {
        command_guard
            .set_ntfs_deny_delete_shared(&db_conn, &fs_guard, &policy_id, enabled)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn get_sandbox_environment(
    state: State<'_, AppState>,
) -> Result<SandboxEnvironmentStatus, String> {
    let sandbox = Arc::clone(&state.sandbox);
    tauri::async_runtime::spawn_blocking(move || sandbox.detect_environment())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_sandbox_config(state: State<'_, AppState>) -> Result<SandboxConfig, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state.sandbox.get_config(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_sandbox_config(
    state: State<'_, AppState>,
    config: SandboxConfig,
) -> Result<SandboxConfig, String> {
    let mut conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .sandbox
        .set_config(&mut conn, config)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn run_sandbox_command(
    state: State<'_, AppState>,
    command: String,
    mounts: Option<Vec<SandboxMountSpec>>,
    backend_override: Option<String>,
    config_override: Option<SandboxConfig>,
) -> Result<SandboxExecutionResult, String> {
    let db_conn = Arc::clone(&state.db_conn);
    let fs_guard = Arc::clone(&state.fs_guard);
    let scrubber = Arc::clone(&state.scrubber);
    let sandbox = Arc::clone(&state.sandbox);
    let mounts = mounts.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        sandbox
            .execute_command_shared(
                &db_conn,
                &fs_guard,
                &scrubber,
                "user",
                &command,
                &mounts,
                backend_override.as_deref(),
                config_override,
            )
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn get_llama_binary_status(state: State<'_, AppState>) -> Result<LlamaBinaryStatus, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    let settings = db::get_app_settings(&conn).map_err(|e| e.to_string())?;
    let telemetry = state.telemetry.snapshot();
    state
        .llama_manager
        .get_binary_status(&conn, &telemetry, &settings.compute_backend)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn check_llama_binary_updates(
    state: State<'_, AppState>,
    backend: String,
) -> Result<LlamaReleaseInfo, String> {
    let db_conn = Arc::clone(&state.db_conn);
    let llama_manager = Arc::clone(&state.llama_manager);
    tauri::async_runtime::spawn_blocking(move || {
        llama_manager
            .check_updates_shared(&db_conn, &backend)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn get_llama_install_progress(state: State<'_, AppState>) -> LlamaInstallProgress {
    state.llama_manager.get_install_progress()
}

#[tauri::command]
async fn install_llama_binary(
    state: State<'_, AppState>,
    backend: String,
) -> Result<LlamaBinaryRecord, String> {
    let db_conn = Arc::clone(&state.db_conn);
    let llama_manager = Arc::clone(&state.llama_manager);
    tauri::async_runtime::spawn_blocking(move || {
        llama_manager
            .install_or_update_binary_shared(&db_conn, &backend)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn list_llama_model_configs(state: State<'_, AppState>) -> Result<Vec<LlamaModelConfig>, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .llama_manager
        .list_model_configs(&conn)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn upsert_llama_model_config(
    state: State<'_, AppState>,
    input: LlamaModelConfigInput,
) -> Result<LlamaModelConfig, String> {
    let mut conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .llama_manager
        .upsert_model_config(&mut conn, input)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_llama_model_config(state: State<'_, AppState>, config_id: String) -> Result<(), String> {
    let mut conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .llama_manager
        .delete_model_config(&mut conn, &config_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn list_llama_slots(state: State<'_, AppState>) -> Result<Vec<LlamaSlotStatus>, String> {
    let db_conn = Arc::clone(&state.db_conn);
    let llama_manager = Arc::clone(&state.llama_manager);
    let telemetry = state.telemetry.snapshot();
    tauri::async_runtime::spawn_blocking(move || {
        llama_manager
            .list_slots_shared(&db_conn, &telemetry, true)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn start_llama_slot(
    state: State<'_, AppState>,
    config_id: String,
) -> Result<LlamaSlotStatus, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    let settings = db::get_app_settings(&conn).map_err(|e| e.to_string())?;
    let telemetry = state.telemetry.snapshot();
    state
        .llama_manager
        .start_slot(
            &conn,
            Arc::clone(&state.scrubber),
            &telemetry,
            &settings.compute_backend,
            &config_id,
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn stop_llama_slot(state: State<'_, AppState>, config_id: String) -> Result<bool, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .llama_manager
        .stop_slot(&conn, &config_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn stop_all_llama_slots(state: State<'_, AppState>) -> Result<usize, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    Ok(state.llama_manager.stop_all_slots(Some(&conn)))
}

#[tauri::command]
fn get_llama_slot_logs(
    state: State<'_, AppState>,
    config_id: String,
) -> Result<Vec<String>, String> {
    state
        .llama_manager
        .get_slot_logs(&config_id)
        .map_err(|e| e.to_string())
}

// -----------------------------------------------------------------------------
// Hugging Face Model Hub, VRAM Calculator & Resumable Downloader IPC (#12)
// -----------------------------------------------------------------------------

#[tauri::command]
fn get_hf_supported_formats(state: State<'_, AppState>) -> Result<HfSupportedFormats, String> {
    let preferred = {
        let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
        db::get_app_settings(&conn)
            .map_err(|e| e.to_string())?
            .compute_backend
    };
    let telemetry = state.telemetry.snapshot();
    Ok(state.hf_hub.get_supported_formats(&telemetry, &preferred))
}

#[tauri::command]
fn get_hf_download_settings(state: State<'_, AppState>) -> Result<HfDownloadSettings, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .hf_hub
        .get_download_settings(&conn)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn set_hf_download_settings(
    state: State<'_, AppState>,
    settings: HfDownloadSettings,
) -> Result<HfDownloadSettings, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .hf_hub
        .set_download_settings(&conn, &settings)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_hf_token_status(state: State<'_, AppState>) -> Result<HfTokenStatus, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .hf_hub
        .get_hf_token_status(&conn, &state.vault)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn save_hf_token(state: State<'_, AppState>, token: String) -> Result<HfTokenStatus, String> {
    let token_zero = Zeroizing::new(token);
    let mut conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .hf_hub
        .save_hf_token(&mut conn, &state.vault, &state.scrubber, &token_zero)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_hf_token(state: State<'_, AppState>) -> Result<HfTokenStatus, String> {
    let mut conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .hf_hub
        .delete_hf_token(&mut conn, &state.vault, &state.scrubber)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn verify_hf_token(state: State<'_, AppState>) -> Result<HfTokenStatus, String> {
    let hf_hub = Arc::clone(&state.hf_hub);
    let db_conn = Arc::clone(&state.db_conn);
    let vault = Arc::clone(&state.vault);
    tauri::async_runtime::spawn_blocking(move || {
        hf_hub
            .verify_hf_token_shared(&db_conn, &vault)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn search_hf_models(
    state: State<'_, AppState>,
    query: HfSearchQuery,
) -> Result<Vec<HfModelSummary>, String> {
    let hf_hub = Arc::clone(&state.hf_hub);
    let db_conn = Arc::clone(&state.db_conn);
    let vault = Arc::clone(&state.vault);
    let telemetry = state.telemetry.snapshot();
    let preferred = {
        let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
        db::get_app_settings(&conn)
            .map_err(|e| e.to_string())?
            .compute_backend
    };
    tauri::async_runtime::spawn_blocking(move || {
        hf_hub
            .search_models_shared(&db_conn, &vault, &telemetry, &preferred, &query)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn get_hf_model_detail(
    state: State<'_, AppState>,
    repo_id: String,
) -> Result<HfModelDetail, String> {
    let hf_hub = Arc::clone(&state.hf_hub);
    let db_conn = Arc::clone(&state.db_conn);
    let vault = Arc::clone(&state.vault);
    let telemetry = state.telemetry.snapshot();
    let vram_limit = {
        let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
        db::get_app_settings(&conn)
            .map_err(|e| e.to_string())?
            .vram_limit_gb
    };
    tauri::async_runtime::spawn_blocking(move || {
        hf_hub
            .get_model_detail_shared(&db_conn, &vault, &telemetry, vram_limit, &repo_id)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn estimate_model_vram(
    state: State<'_, AppState>,
    request: VramEstimateRequest,
) -> Result<VramEstimateResponse, String> {
    let vram_limit = {
        let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
        db::get_app_settings(&conn)
            .map_err(|e| e.to_string())?
            .vram_limit_gb
    };
    let telemetry = state.telemetry.snapshot();
    Ok(calculate_vram_estimate(&request, &telemetry, vram_limit))
}

#[tauri::command]
fn start_hf_download(
    state: State<'_, AppState>,
    repo_id: String,
    quant_id: String,
) -> Result<HfDownloadProgress, String> {
    let vram_limit = {
        let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
        db::get_app_settings(&conn)
            .map_err(|e| e.to_string())?
            .vram_limit_gb
    };
    let telemetry = state.telemetry.snapshot();
    state
        .hf_hub
        .start_download_shared(
            Arc::clone(&state.db_conn),
            Arc::clone(&state.vault),
            telemetry,
            vram_limit,
            repo_id,
            quant_id,
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_hf_download_progress(state: State<'_, AppState>) -> HfDownloadProgress {
    state.hf_hub.get_download_progress()
}

#[tauri::command]
fn list_hf_downloads(state: State<'_, AppState>) -> Vec<HfDownloadProgress> {
    state.hf_hub.list_downloads()
}

#[tauri::command]
fn pause_hf_download(
    state: State<'_, AppState>,
    download_id: Option<String>,
) -> HfDownloadProgress {
    state.hf_hub.pause_download(download_id.as_deref())
}

#[tauri::command]
fn cancel_hf_download(
    state: State<'_, AppState>,
    download_id: Option<String>,
) -> HfDownloadProgress {
    state.hf_hub.cancel_download(download_id.as_deref())
}

#[tauri::command]
fn list_local_models(state: State<'_, AppState>) -> Result<Vec<LocalModelRecord>, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .hf_hub
        .list_local_models(&conn)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn toggle_pin_local_model(
    state: State<'_, AppState>,
    id: String,
    pinned: bool,
) -> Result<LocalModelRecord, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .hf_hub
        .toggle_pin_local_model(&conn, &id, pinned)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_local_model(
    state: State<'_, AppState>,
    id: String,
    delete_files: bool,
) -> Result<(), String> {
    let mut conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .hf_hub
        .delete_local_model(&mut conn, &id, delete_files)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn import_local_gguf_model(
    state: State<'_, AppState>,
    file_path: String,
) -> Result<LocalModelRecord, String> {
    let mut conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .hf_hub
        .import_local_gguf(&mut conn, &file_path)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn reveal_model_in_explorer(state: State<'_, AppState>, path: String) -> Result<(), String> {
    state
        .hf_hub
        .reveal_in_explorer(&path)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_models_directory(state: State<'_, AppState>) -> Result<String, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .hf_hub
        .open_models_directory(&conn)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn pick_models_directory(
    state: State<'_, AppState>,
) -> Result<Option<HfDownloadSettings>, String> {
    let hf_hub = Arc::clone(&state.hf_hub);
    let db_conn = Arc::clone(&state.db_conn);
    tauri::async_runtime::spawn_blocking(move || {
        hf_hub
            .pick_models_directory_shared(&db_conn)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

// -----------------------------------------------------------------------------
// Phase 4: Multi-threaded Chats, Branching, FTS5 Search & Split View Arena (#16)
// -----------------------------------------------------------------------------

#[tauri::command]
fn list_chat_folders(state: State<'_, AppState>) -> Result<Vec<ChatFolder>, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .chat_manager
        .list_folders(&conn)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn create_chat_folder(
    state: State<'_, AppState>,
    name: String,
    color: Option<String>,
) -> Result<ChatFolder, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .chat_manager
        .create_folder(&conn, &name, color.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn update_chat_folder(
    state: State<'_, AppState>,
    id: String,
    name: String,
    color: Option<String>,
) -> Result<ChatFolder, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .chat_manager
        .update_folder(&conn, &id, &name, color.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_chat_folder(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .chat_manager
        .delete_folder(&conn, &id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_chat_conversations(
    state: State<'_, AppState>,
    folder_id: Option<String>,
) -> Result<Vec<ChatConversation>, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .chat_manager
        .list_conversations(&conn, folder_id.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn create_chat_conversation(
    state: State<'_, AppState>,
    title: Option<String>,
    folder_id: Option<String>,
    model_config_id: Option<String>,
    secondary_model_config_id: Option<String>,
    split_view_enabled: Option<bool>,
    execution_mode: Option<String>,
    system_prompt: Option<String>,
) -> Result<ChatConversation, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .chat_manager
        .create_conversation(
            &conn,
            title.as_deref(),
            folder_id.as_deref(),
            model_config_id.as_deref(),
            secondary_model_config_id.as_deref(),
            split_view_enabled.unwrap_or(false),
            execution_mode.as_deref(),
            system_prompt.as_deref(),
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn update_chat_conversation(
    state: State<'_, AppState>,
    id: String,
    patch: ChatConversationPatch,
) -> Result<ChatConversation, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .chat_manager
        .update_conversation(&conn, &id, &patch)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_chat_conversation(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .chat_manager
        .delete_conversation(&conn, &id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_chat_conversation_detail(
    state: State<'_, AppState>,
    conversation_id: String,
) -> Result<ChatConversationDetail, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .chat_manager
        .get_conversation_detail(&conn, &conversation_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn search_chat_messages(
    state: State<'_, AppState>,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<ChatSearchHit>, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .chat_manager
        .search_messages(&conn, &query, limit.unwrap_or(30))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn export_chat_conversation(
    state: State<'_, AppState>,
    conversation_id: String,
    format: String,
    active_leaf_id: Option<String>,
) -> Result<ChatExportPayload, String> {
    let conn = state.db_conn.lock().map_err(|e| e.to_string())?;
    state
        .chat_manager
        .export_conversation(&conn, &conversation_id, &format, active_leaf_id.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn send_chat_message(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    request: ChatSendRequest,
) -> Result<ChatSendResult, String> {
    let telemetry = state.telemetry.snapshot();
    state
        .chat_manager
        .send_message_shared(
            Some(app),
            Arc::clone(&state.db_conn),
            Arc::clone(&state.llama_manager),
            Arc::clone(&state.scrubber),
            telemetry,
            request,
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn regenerate_chat_message(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    conversation_id: String,
    target_message_id: String,
    model_config_id: Option<String>,
) -> Result<ChatSendResult, String> {
    let telemetry = state.telemetry.snapshot();
    state
        .chat_manager
        .regenerate_message_shared(
            Some(app),
            Arc::clone(&state.db_conn),
            Arc::clone(&state.llama_manager),
            Arc::clone(&state.scrubber),
            telemetry,
            conversation_id,
            target_message_id,
            model_config_id,
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_chat_streams(
    state: State<'_, AppState>,
    conversation_id: Option<String>,
) -> Vec<ChatStreamStatus> {
    state
        .chat_manager
        .list_active_streams(conversation_id.as_deref())
}

#[tauri::command]
fn stop_chat_stream(state: State<'_, AppState>, stream_id: String) -> bool {
    state.chat_manager.stop_stream(&stream_id)
}

#[tauri::command]
fn stop_conversation_chat_streams(
    state: State<'_, AppState>,
    conversation_id: String,
) -> usize {
    state
        .chat_manager
        .stop_conversation_streams(&conversation_id)
}

#[tauri::command]
async fn pick_chat_attachments() -> Result<Vec<ChatAttachment>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dialog = rfd::FileDialog::new()
            .set_title("Select chat attachments (images, code, text, PDF)")
            .add_filter(
                "Supported attachments",
                &[
                    "png", "jpg", "jpeg", "webp", "gif", "pdf", "txt", "md", "json", "csv", "ts",
                    "tsx", "js", "jsx", "rs", "py", "go", "java", "c", "cpp", "h", "html", "css",
                    "sql", "yaml", "yml", "toml", "sh", "ps1",
                ],
            );
        let Some(paths) = dialog.pick_files() else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for p in paths {
            out.push(prepare_attachment_from_path(&p).map_err(|e| e.to_string())?);
        }
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn parse_chat_attachment(
    name: String,
    mime_type: Option<String>,
    base64_data: String,
) -> Result<ChatAttachment, String> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(base64_data.trim())
        .map_err(|e| format!("invalid base64 attachment payload: {e}"))?;
    prepare_attachment_from_bytes(&name, mime_type.as_deref(), &bytes).map_err(|e| e.to_string())
}

#[tauri::command]
async fn ping_engine(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let status = state.supervisor.status();
    if !status.running || status.port == 0 {
        return Err(status
            .last_error
            .unwrap_or_else(|| "Engine sidecar is not running".to_string()));
    }

    let url = format!("http://127.0.0.1:{}/health", status.port);
    let client = reqwest::Client::new();
    let resp = client
        .get(&url)
        .bearer_auth(state.supervisor.token())
        .send()
        .await
        .map_err(|e| format!("Failed to reach engine sidecar: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("Engine returned HTTP {}", resp.status()));
    }

    resp.json::<serde_json::Value>()
        .await
        .map_err(|e| format!("Invalid JSON from engine: {e}"))
}

fn resolve_engine_entrypoint() -> PathBuf {
    if let Ok(explicit) = std::env::var("MYAGENT_ENGINE_ENTRY") {
        return PathBuf::from(explicit);
    }

    // Development path relative to Cargo manifest directory: ../../packages/engine/dist/index.js
    let dev_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("packages")
        .join("engine")
        .join("dist")
        .join("index.js");

    if dev_path.exists() {
        return dev_path;
    }

    PathBuf::from("packages/engine/dist/index.js")
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let data_dir = data_dir::resolve_data_dir().expect("failed to resolve MyAgent data dir");
    data_dir::ensure_data_dir_structure(&data_dir).expect("failed to create MyAgent directories");

    let db_path = data_dir.join("myagent.db");
    let conn = db::init_database(&db_path).expect("failed to initialize SQLite database");
    let vault = Arc::new(CredentialVault::initialize_resilient(&conn));
    let scrubber = Arc::new(SecretScrubber::new());
    let _ = scrubber.refresh_from_vault(&vault, &conn);
    let fs_guard =
        Arc::new(FsPolicyGuard::new(&data_dir).expect("failed to initialize FS Policy Guard"));
    let command_guard = Arc::new(CommandGuard::new());
    let sandbox = Arc::new(SandboxManager::new());
    let llama_manager = Arc::new(LlamaManager::new(&data_dir));
    let llama_manager_for_exit = Arc::clone(&llama_manager);
    let hf_hub = Arc::new(HfHubManager::new(&data_dir));
    let chat_manager = Arc::new(ChatManager::new());

    let engine_entry = resolve_engine_entrypoint();
    let supervisor = Arc::new(ProcessSupervisor::new(data_dir.clone(), engine_entry));
    if let Err(err) = supervisor.start() {
        eprintln!("[myagent] warning: sidecar failed to start: {err}");
    }

    let supervisor_for_exit = Arc::clone(&supervisor);
    let telemetry = Arc::new(TelemetryMonitor::start());
    let telemetry_for_exit = Arc::clone(&telemetry);

    let app = tauri::Builder::default()
        .manage(AppState {
            data_dir,
            db_path,
            db_conn: Arc::new(Mutex::new(conn)),
            supervisor,
            telemetry,
            vault,
            scrubber,
            fs_guard,
            command_guard,
            sandbox,
            llama_manager,
            hf_hub,
            chat_manager,
        })
        .setup(|app| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.set_focus();
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_bootstrap_info,
            get_language_preferences,
            set_language_preferences,
            get_sidebar_layout,
            set_sidebar_layout,
            get_app_settings,
            set_app_settings,
            get_hardware_telemetry,
            get_vault_status,
            list_vault_entries,
            create_vault_entry,
            update_vault_entry,
            delete_vault_entry,
            lock_vault,
            unlock_vault,
            set_vault_master_password,
            disable_vault_master_password,
            set_vault_windows_hello,
            list_audit_logs,
            scrub_text,
            list_fs_policies,
            upsert_fs_policy,
            delete_fs_policy,
            list_shadow_backups,
            restore_shadow_backup,
            evaluate_shell_command,
            submit_shell_command,
            list_hitl_approvals,
            decide_hitl_approval,
            get_fs_policy_ntfs_deny_delete,
            set_fs_policy_ntfs_deny_delete,
            get_sandbox_environment,
            get_sandbox_config,
            set_sandbox_config,
            run_sandbox_command,
            get_llama_binary_status,
            check_llama_binary_updates,
            get_llama_install_progress,
            install_llama_binary,
            list_llama_model_configs,
            upsert_llama_model_config,
            delete_llama_model_config,
            list_llama_slots,
            start_llama_slot,
            stop_llama_slot,
            stop_all_llama_slots,
            get_llama_slot_logs,
            get_hf_supported_formats,
            get_hf_download_settings,
            set_hf_download_settings,
            get_hf_token_status,
            save_hf_token,
            delete_hf_token,
            verify_hf_token,
            search_hf_models,
            get_hf_model_detail,
            estimate_model_vram,
            start_hf_download,
            get_hf_download_progress,
            list_hf_downloads,
            pause_hf_download,
            cancel_hf_download,
            list_local_models,
            toggle_pin_local_model,
            delete_local_model,
            import_local_gguf_model,
            reveal_model_in_explorer,
            open_models_directory,
            pick_models_directory,
            list_chat_folders,
            create_chat_folder,
            update_chat_folder,
            delete_chat_folder,
            list_chat_conversations,
            create_chat_conversation,
            update_chat_conversation,
            delete_chat_conversation,
            get_chat_conversation_detail,
            search_chat_messages,
            export_chat_conversation,
            send_chat_message,
            regenerate_chat_message,
            list_chat_streams,
            stop_chat_stream,
            stop_conversation_chat_streams,
            pick_chat_attachments,
            parse_chat_attachment,
            ping_engine
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(move |_app_handle, event| {
        if matches!(event, RunEvent::Exit) {
            llama_manager_for_exit.stop_all_slots(None);
            telemetry_for_exit.stop();
            supervisor_for_exit.stop();
        }
    });
}
