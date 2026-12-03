use serde::{Deserialize, Serialize};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use sysinfo::{Components, CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GpuTelemetry {
    pub name: String,
    pub utilization_percent: Option<f32>,
    pub vram_used_mb: Option<f64>,
    pub vram_total_mb: Option<f64>,
    pub temperature_celsius: Option<f32>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HardwareTelemetry {
    pub cpu_usage_percent: f32,
    pub cpu_temperature_celsius: Option<f32>,
    pub ram_used_mb: f64,
    pub ram_total_mb: f64,
    pub gpus: Vec<GpuTelemetry>,
    pub sampled_at_epoch_ms: u64,
}

impl Default for HardwareTelemetry {
    fn default() -> Self {
        Self {
            cpu_usage_percent: 0.0,
            cpu_temperature_celsius: None,
            ram_used_mb: 0.0,
            ram_total_mb: 0.0,
            gpus: Vec::new(),
            sampled_at_epoch_ms: now_epoch_ms(),
        }
    }
}

/// Continuously collects host CPU, RAM, GPU, VRAM, and temperature snapshots on a background thread
/// so IPC callers never block the UI thread.
pub struct TelemetryMonitor {
    latest: Arc<Mutex<HardwareTelemetry>>,
    stop_flag: Arc<AtomicBool>,
}

impl TelemetryMonitor {
    pub fn start() -> Self {
        let latest = Arc::new(Mutex::new(HardwareTelemetry::default()));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let latest_bg = Arc::clone(&latest);
        let stop_bg = Arc::clone(&stop_flag);

        std::thread::spawn(move || {
            let mut sys = System::new_with_specifics(
                RefreshKind::nothing()
                    .with_cpu(CpuRefreshKind::everything())
                    .with_memory(MemoryRefreshKind::everything()),
            );
            let mut components = Components::new_with_refreshed_list();
            let fallback_gpus = detect_fallback_gpus_once();

            // Initial CPU baseline refresh so subsequent percentage readings are accurate.
            sys.refresh_cpu_usage();
            std::thread::sleep(Duration::from_millis(250));

            loop {
                if stop_bg.load(Ordering::SeqCst) {
                    break;
                }

                sys.refresh_cpu_usage();
                sys.refresh_memory();
                components.refresh(false);

                let cpu_usage = sys.global_cpu_usage().clamp(0.0, 100.0);
                let cpu_temp = select_cpu_temperature(
                    components
                        .iter()
                        .filter_map(|c| c.temperature().map(|temp| (c.label(), temp))),
                );

                let ram_used_mb = bytes_to_mb(sys.used_memory());
                let ram_total_mb = bytes_to_mb(sys.total_memory());

                let gpus = query_nvidia_smi().unwrap_or_else(|| fallback_gpus.clone());

                let snapshot = HardwareTelemetry {
                    cpu_usage_percent: (cpu_usage * 10.0).round() / 10.0,
                    cpu_temperature_celsius: cpu_temp.map(|t| (t * 10.0).round() / 10.0),
                    ram_used_mb,
                    ram_total_mb,
                    gpus,
                    sampled_at_epoch_ms: now_epoch_ms(),
                };

                if let Ok(mut guard) = latest_bg.lock() {
                    *guard = snapshot;
                }

                // Sleep in short slices so shutdown is responsive.
                for _ in 0..20 {
                    if stop_bg.load(Ordering::SeqCst) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        });

        Self { latest, stop_flag }
    }

    pub fn snapshot(&self) -> HardwareTelemetry {
        self.latest
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub fn stop(&self) {
        self.stop_flag.store(true, Ordering::SeqCst);
    }
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn bytes_to_mb(bytes: u64) -> f64 {
    ((bytes as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0
}

/// Picks the best available CPU temperature sensor (in Celsius) from labeled thermal readings.
pub fn select_cpu_temperature<'a, I>(readings: I) -> Option<f32>
where
    I: IntoIterator<Item = (&'a str, f32)>,
{
    let mut best_priority: Option<(u8, f32)> = None;

    for (label, temp) in readings {
        if !temp.is_finite() || temp <= 0.0 || temp > 130.0 {
            continue;
        }
        let lower = label.to_ascii_lowercase();
        let priority = if lower.contains("package")
            || lower.contains("tctl")
            || lower.contains("tdie")
            || lower.contains("cpu")
        {
            3
        } else if lower.contains("coretemp") || lower.contains("k10temp") || lower.contains("core")
        {
            2
        } else if lower.contains("acpitz") || lower.contains("thermal") {
            1
        } else {
            0
        };

        if priority == 0 {
            continue;
        }

        match best_priority {
            Some((current_p, _)) if current_p >= priority => {}
            _ => best_priority = Some((priority, temp)),
        }
    }

    best_priority.map(|(_, temp)| temp)
}

/// Queries NVIDIA GPUs via `nvidia-smi` without spawning a visible console window.
fn query_nvidia_smi() -> Option<Vec<GpuTelemetry>> {
    let mut cmd = Command::new("nvidia-smi");
    cmd.args([
        "--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu",
        "--format=csv,noheader,nounits",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed = parse_nvidia_smi_csv(&stdout);
    if parsed.is_empty() {
        None
    } else {
        Some(parsed)
    }
}

/// Parses `nvidia-smi --query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu --format=csv,noheader,nounits`.
pub fn parse_nvidia_smi_csv(csv: &str) -> Vec<GpuTelemetry> {
    let mut gpus = Vec::new();
    for line in csv.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parts: Vec<&str> = trimmed.split(',').map(str::trim).collect();
        if parts.len() < 5 {
            continue;
        }
        let name = parts[0].to_string();
        if name.is_empty() {
            continue;
        }
        let utilization_percent = parse_optional_f32(parts[1]).map(|v| v.clamp(0.0, 100.0));
        let vram_used_mb = parse_optional_f64(parts[2]).filter(|v| *v >= 0.0);
        let vram_total_mb = parse_optional_f64(parts[3]).filter(|v| *v >= 0.0);
        let temperature_celsius = parse_optional_f32(parts[4]).filter(|v| *v > 0.0 && *v <= 130.0);

        gpus.push(GpuTelemetry {
            name,
            utilization_percent,
            vram_used_mb,
            vram_total_mb,
            temperature_celsius,
            source: "nvidia-smi".to_string(),
        });
    }
    gpus
}

fn parse_optional_f32(raw: &str) -> Option<f32> {
    raw.parse::<f32>().ok().filter(|v| v.is_finite())
}

fn parse_optional_f64(raw: &str) -> Option<f64> {
    raw.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// One-time lightweight fallback GPU adapter discovery when `nvidia-smi` is unavailable.
#[cfg(target_os = "windows")]
fn detect_fallback_gpus_once() -> Vec<GpuTelemetry> {
    let mut cmd = Command::new("powershell");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "Get-CimInstance Win32_VideoController | ForEach-Object { \"$($_.Name)|$($_.AdapterRAM)\" }",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .creation_flags(CREATE_NO_WINDOW);

    let Ok(output) = cmd.output() else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout
        .lines()
        .filter_map(|line| {
            let mut parts = line.trim().splitn(2, '|');
            let name = parts.next()?.trim();
            if name.is_empty() {
                return None;
            }
            let total_mb = parts
                .next()
                .and_then(|s| s.trim().parse::<u64>().ok())
                .filter(|b| *b > 0)
                .map(bytes_to_mb);

            Some(GpuTelemetry {
                name: name.to_string(),
                utilization_percent: None,
                vram_used_mb: None,
                vram_total_mb: total_mb,
                temperature_celsius: None,
                source: "wmi-fallback".to_string(),
            })
        })
        .collect()
}

#[cfg(not(target_os = "windows"))]
fn detect_fallback_gpus_once() -> Vec<GpuTelemetry> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nvidia_smi_csv_with_temperatures_and_na_fields() {
        let sample = "\
NVIDIA GeForce RTX 4090, 34, 8192, 24576, 56
NVIDIA GeForce RTX 3060, [N/A], 1024, 12288, [Not Supported]
";
        let gpus = parse_nvidia_smi_csv(sample);
        assert_eq!(gpus.len(), 2);

        assert_eq!(gpus[0].name, "NVIDIA GeForce RTX 4090");
        assert_eq!(gpus[0].utilization_percent, Some(34.0));
        assert_eq!(gpus[0].vram_used_mb, Some(8192.0));
        assert_eq!(gpus[0].vram_total_mb, Some(24576.0));
        assert_eq!(gpus[0].temperature_celsius, Some(56.0));

        assert_eq!(gpus[1].name, "NVIDIA GeForce RTX 3060");
        assert_eq!(gpus[1].utilization_percent, None);
        assert_eq!(gpus[1].vram_used_mb, Some(1024.0));
        assert_eq!(gpus[1].vram_total_mb, Some(12288.0));
        assert_eq!(gpus[1].temperature_celsius, None);
    }

    #[test]
    fn selects_highest_priority_valid_cpu_temperature() {
        let readings = vec![
            ("NVMe Composite", 38.0),
            ("acpitz", 45.0),
            ("coretemp Core 0", 52.0),
            ("CPU Package", 58.5),
            ("Broken Sensor", 0.0),
        ];
        assert_eq!(select_cpu_temperature(readings), Some(58.5));
        assert_eq!(select_cpu_temperature(vec![("NVMe", 40.0)]), None);
    }
}
