mod data_dir;
mod db;
mod supervisor;
mod telemetry;

use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::{Manager, RunEvent, State};

use crate::db::{AppSettings, LanguagePreferences, SidebarLayout};
use crate::supervisor::{ProcessSupervisor, SidecarStatus};
use crate::telemetry::{HardwareTelemetry, TelemetryMonitor};

pub struct AppState {
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    pub db_conn: Mutex<rusqlite::Connection>,
    pub supervisor: Arc<ProcessSupervisor>,
    pub telemetry: Arc<TelemetryMonitor>,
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
            db_conn: Mutex::new(conn),
            supervisor,
            telemetry,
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
            ping_engine
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(move |_app_handle, event| {
        if matches!(event, RunEvent::Exit) {
            telemetry_for_exit.stop();
            supervisor_for_exit.stop();
        }
    });
}
