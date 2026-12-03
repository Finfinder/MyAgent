use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SidecarStatus {
    pub running: bool,
    pub port: u16,
    pub pid: Option<u32>,
    pub restart_count: u32,
    pub last_error: Option<String>,
}

struct SupervisorInner {
    child: Option<Child>,
    port: u16,
    restart_count: u32,
    last_error: Option<String>,
}

/// Manages the lifecycle of the TypeScript orchestration sidecar process.
pub struct ProcessSupervisor {
    token: String,
    data_dir: PathBuf,
    engine_entry: PathBuf,
    shutting_down: Arc<AtomicBool>,
    inner: Arc<Mutex<SupervisorInner>>,
}

impl ProcessSupervisor {
    /// Creates a new supervisor with a freshly generated 256-bit bearer token.
    pub fn new(data_dir: PathBuf, engine_entry: PathBuf) -> Self {
        let mut raw_token = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut raw_token);
        let token = hex::encode(raw_token);

        Self {
            token,
            data_dir,
            engine_entry,
            shutting_down: Arc::new(AtomicBool::new(false)),
            inner: Arc::new(Mutex::new(SupervisorInner {
                child: None,
                port: 0,
                restart_count: 0,
                last_error: None,
            })),
        }
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn status(&self) -> SidecarStatus {
        let mut guard = self.inner.lock().expect("supervisor mutex poisoned");
        let running = if let Some(child) = guard.child.as_mut() {
            matches!(child.try_wait(), Ok(None))
        } else {
            false
        };
        let pid = if running {
            guard.child.as_ref().map(Child::id)
        } else {
            None
        };

        SidecarStatus {
            running,
            port: guard.port,
            pid,
            restart_count: guard.restart_count,
            last_error: guard.last_error.clone(),
        }
    }

    /// Spawns the engine sidecar and starts a background watchdog thread.
    pub fn start(&self) -> Result<u16, String> {
        let port = self.spawn_once()?;

        let inner_ref = Arc::clone(&self.inner);
        let shutting_down = Arc::clone(&self.shutting_down);
        let token = self.token.clone();
        let data_dir = self.data_dir.clone();
        let engine_entry = self.engine_entry.clone();

        std::thread::spawn(move || {
            let mut backoff_ms = 500_u64;
            loop {
                std::thread::sleep(Duration::from_secs(2));
                if shutting_down.load(Ordering::SeqCst) {
                    break;
                }

                let exited = {
                    let mut guard = inner_ref.lock().expect("supervisor mutex poisoned");
                    match guard.child.as_mut() {
                        Some(child) => match child.try_wait() {
                            Ok(Some(status)) => {
                                guard.last_error =
                                    Some(format!("Sidecar exited unexpectedly with {status}"));
                                guard.child = None;
                                true
                            }
                            Ok(None) => {
                                backoff_ms = 500;
                                false
                            }
                            Err(err) => {
                                guard.last_error = Some(err.to_string());
                                true
                            }
                        },
                        None => true,
                    }
                };

                if exited && !shutting_down.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(backoff_ms));
                    backoff_ms = (backoff_ms * 2).min(10_000);
                    if let Ok(new_port) = find_free_port() {
                        if let Ok(child) =
                            spawn_node_sidecar(&engine_entry, new_port, &token, &data_dir)
                        {
                            let mut guard = inner_ref.lock().expect("supervisor mutex poisoned");
                            guard.child = Some(child);
                            guard.port = new_port;
                            guard.restart_count += 1;
                        }
                    }
                }
            }
        });

        Ok(port)
    }

    fn spawn_once(&self) -> Result<u16, String> {
        let port = find_free_port().map_err(|e| e.to_string())?;
        let child = spawn_node_sidecar(&self.engine_entry, port, &self.token, &self.data_dir)?;

        let mut guard = self.inner.lock().expect("supervisor mutex poisoned");
        guard.child = Some(child);
        guard.port = port;
        guard.last_error = None;
        Ok(port)
    }

    /// Gracefully stops the sidecar child process.
    pub fn stop(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        let mut guard = self.inner.lock().expect("supervisor mutex poisoned");
        if let Some(mut child) = guard.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn find_free_port() -> Result<u16, std::io::Error> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    Ok(listener.local_addr()?.port())
}

fn spawn_node_sidecar(
    engine_entry: &Path,
    port: u16,
    token: &str,
    data_dir: &Path,
) -> Result<Child, String> {
    if !engine_entry.exists() {
        return Err(format!(
            "Engine entrypoint not found at {}",
            engine_entry.display()
        ));
    }

    let mut cmd = Command::new("node");
    cmd.arg(engine_entry)
        .env("MYAGENT_RPC_PORT", port.to_string())
        .env("MYAGENT_RPC_TOKEN", token)
        .env("MYAGENT_DATA_DIR", data_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    cmd.spawn()
        .map_err(|e| format!("Failed to spawn Node.js sidecar: {e}"))
}
