use serde::{Deserialize, Serialize};
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use sysinfo::{Components, CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const NVIDIA_SMI_TIMEOUT: Duration = Duration::from_millis(1500);
#[cfg(target_os = "windows")]
const FALLBACK_GPU_TIMEOUT: Duration = Duration::from_millis(2500);

// HWiNFO64 Shared Memory v2 constants (#pragma pack(1))
const HWINFO_SIGNATURE: u32 = 0x5369_5748; // "HWiS" in little-endian
const HWINFO_HEADER_MIN_SIZE: usize = 44;
const HWINFO_READING_TYPE_TEMP: u32 = 1;
const HWINFO_READING_MIN_SIZE: usize = 292; // covers tReading(4)+sensorIdx(4)+id(4)+labelOrig(128)+labelUser(128)+unit(16)+value(8)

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
    pub cpu_temperature_source: Option<String>,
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
            cpu_temperature_source: None,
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
            // Deferred fallback: only queried once if `nvidia-smi` does not provide GPU readings.
            let mut cached_fallback_gpus: Option<Vec<GpuTelemetry>> = None;

            // Initial CPU baseline refresh so subsequent percentage readings are accurate.
            sys.refresh_cpu_usage();
            sleep_interruptible(Duration::from_millis(250), &stop_bg);

            loop {
                if stop_bg.load(Ordering::SeqCst) {
                    break;
                }

                sys.refresh_cpu_usage();
                sys.refresh_memory();
                components.refresh(false);

                let cpu_usage = sys.global_cpu_usage().clamp(0.0, 100.0);
                let (cpu_temp, cpu_temp_source) = read_cpu_temperature(&components);

                let ram_used_mb = bytes_to_mb(sys.used_memory());
                let ram_total_mb = bytes_to_mb(sys.total_memory());

                let gpus = match query_nvidia_smi(&stop_bg) {
                    Some(nvidia_gpus) => nvidia_gpus,
                    None if stop_bg.load(Ordering::SeqCst) => Vec::new(),
                    None => cached_fallback_gpus
                        .get_or_insert_with(|| detect_fallback_gpus_once(&stop_bg))
                        .clone(),
                };

                let snapshot = HardwareTelemetry {
                    cpu_usage_percent: (cpu_usage * 10.0).round() / 10.0,
                    cpu_temperature_celsius: cpu_temp.map(|t| (t * 10.0).round() / 10.0),
                    cpu_temperature_source: cpu_temp_source,
                    ram_used_mb,
                    ram_total_mb,
                    gpus,
                    sampled_at_epoch_ms: now_epoch_ms(),
                };

                if let Ok(mut guard) = latest_bg.lock() {
                    *guard = snapshot;
                }

                sleep_interruptible(Duration::from_secs(2), &stop_bg);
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

/// Resolves the best available CPU temperature across layered providers:
/// 1. HWiNFO64 Shared Memory (Windows, zero-overhead direct Ring-0 sensor bridge when enabled)
/// 2. OS-native `sysinfo::Components` (Linux/macOS/Windows)
/// 3. Windows PDH `\Thermal Zone Information(*)\High Precision Temperature` (works without admin)
fn read_cpu_temperature(components: &Components) -> (Option<f32>, Option<String>) {
    #[cfg(target_os = "windows")]
    if let Some(temp) = read_hwinfo_cpu_temperature() {
        return (Some(temp), Some("hwinfo".to_string()));
    }

    if let Some(temp) = select_cpu_temperature(
        components
            .iter()
            .filter_map(|c| c.temperature().map(|temp| (c.label(), temp))),
    ) {
        return (Some(temp), Some("sysinfo".to_string()));
    }

    #[cfg(target_os = "windows")]
    if let Some(temp) = read_windows_pdh_thermal_zone() {
        return (Some(temp), Some("acpi-thermal-zone".to_string()));
    }

    (None, None)
}

fn sleep_interruptible(total: Duration, stop_flag: &AtomicBool) {
    let deadline = Instant::now() + total;
    while Instant::now() < deadline {
        if stop_flag.load(Ordering::SeqCst) {
            break;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        std::thread::sleep(remaining.min(Duration::from_millis(50)));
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

/// Converts Windows ACPI thermal zone tenths-of-Kelvin (e.g., `3010` -> `27.85°C`) into Celsius.
pub fn decikelvin_to_celsius(tenths_kelvin: f64) -> Option<f32> {
    if !tenths_kelvin.is_finite() || tenths_kelvin <= 0.0 {
        return None;
    }
    let celsius = (tenths_kelvin / 10.0) - 273.15;
    if celsius > 0.0 && celsius <= 130.0 {
        Some(celsius as f32)
    } else {
        None
    }
}

/// Runs a subprocess with a strict wall-clock deadline and cancellation check.
/// Kills and reaps the child if it exceeds `timeout` or if `stop_flag` is raised.
fn run_command_with_timeout(
    cmd: &mut Command,
    timeout: Duration,
    stop_flag: &AtomicBool,
) -> Option<String> {
    if stop_flag.load(Ordering::SeqCst) {
        return None;
    }

    let mut child = cmd.spawn().ok()?;
    let stdout_pipe = child.stdout.take()?;

    // Drain stdout concurrently so large output cannot block child exit on a full pipe.
    let reader_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut reader = stdout_pipe;
        let _ = reader.read_to_end(&mut buf);
        buf
    });

    let started = Instant::now();
    loop {
        if stop_flag.load(Ordering::SeqCst) || started.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader_handle.join();
            return None;
        }

        match child.try_wait() {
            Ok(Some(status)) => {
                let bytes = reader_handle.join().ok()?;
                if !status.success() {
                    return None;
                }
                return Some(String::from_utf8_lossy(&bytes).into_owned());
            }
            Ok(None) => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader_handle.join();
                return None;
            }
        }
    }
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
        let priority = if lower.contains("cpu package")
            || lower.contains("package")
            || lower.contains("tctl")
            || lower.contains("tdie")
            || lower.contains("ia cores")
            || lower.contains("rdzenie procesora")
        {
            4
        } else if lower == "cpu" || lower.contains("core max") || lower.contains("cpu (") {
            3
        } else if lower.contains("cpu") || lower.contains("coretemp") || lower.contains("k10temp") {
            2
        } else if lower.contains("core") || lower.contains("acpitz") || lower.contains("thermal") {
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

/// Parses an HWiNFO64 Shared Memory v2 (`HWiNFO_SENSORS_SHARED_MEM2`) byte buffer and extracts
/// the highest-priority CPU temperature sensor.
pub fn parse_hwinfo_shared_memory(buf: &[u8]) -> Option<f32> {
    if buf.len() < HWINFO_HEADER_MIN_SIZE {
        return None;
    }

    let signature = u32::from_le_bytes(buf[0..4].try_into().ok()?);
    if signature != HWINFO_SIGNATURE {
        return None;
    }

    let reading_offset = u32::from_le_bytes(buf[32..36].try_into().ok()?) as usize;
    let reading_size = u32::from_le_bytes(buf[36..40].try_into().ok()?) as usize;
    let num_readings = u32::from_le_bytes(buf[40..44].try_into().ok()?) as usize;

    if reading_size < HWINFO_READING_MIN_SIZE || num_readings == 0 {
        return None;
    }

    let mut labeled_temps: Vec<(String, f32)> = Vec::new();
    for i in 0..num_readings.min(4096) {
        let base = reading_offset.checked_add(i.checked_mul(reading_size)?)?;
        let end = base.checked_add(HWINFO_READING_MIN_SIZE)?;
        if end > buf.len() {
            break;
        }

        let reading_type = u32::from_le_bytes(buf[base..base + 4].try_into().ok()?);
        if reading_type != HWINFO_READING_TYPE_TEMP {
            continue;
        }

        let value = f64::from_le_bytes(buf[base + 284..base + 292].try_into().ok()?);
        if !value.is_finite() || value <= 0.0 || value > 130.0 {
            continue;
        }

        let label_orig = read_c_string(&buf[base + 12..base + 140]);
        let label_user = read_c_string(&buf[base + 140..base + 268]);
        let combined = if label_user.is_empty() || label_user == label_orig {
            label_orig
        } else {
            format!("{label_orig} {label_user}")
        };
        if !combined.is_empty() {
            labeled_temps.push((combined, value as f32));
        }
    }

    select_cpu_temperature(labeled_temps.iter().map(|(label, t)| (label.as_str(), *t)))
}

fn read_c_string(slice: &[u8]) -> String {
    let len = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..len]).trim().to_string()
}

/// Reads HWiNFO64 Shared Memory (`Global\HWiNFO_SENS_SM2` or `Local\HWiNFO_SENS_SM2`) natively
/// via Win32 file mapping API without spawning any subprocesses.
#[cfg(target_os = "windows")]
fn read_hwinfo_cpu_temperature() -> Option<f32> {
    use std::ffi::c_void;

    const FILE_MAP_READ: u32 = 0x0004;

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenFileMappingW(
            dw_desired_access: u32,
            b_inherit_handle: i32,
            lp_name: *const u16,
        ) -> *mut c_void;
        fn MapViewOfFile(
            h_file_mapping_object: *mut c_void,
            dw_desired_access: u32,
            dw_file_offset_high: u32,
            dw_file_offset_low: u32,
            dw_number_of_bytes_to_map: usize,
        ) -> *const u8;
        fn UnmapViewOfFile(lp_base_address: *const c_void) -> i32;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }

    for mapping_name in ["Global\\HWiNFO_SENS_SM2", "Local\\HWiNFO_SENS_SM2"] {
        let wide: Vec<u16> = mapping_name
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        // SAFETY: Win32 read-only view of an optional shared memory object; bounds are verified
        // from header offsets before slicing and handles/views are always released.
        unsafe {
            let handle = OpenFileMappingW(FILE_MAP_READ, 0, wide.as_ptr());
            if handle.is_null() {
                continue;
            }

            let header_ptr = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, HWINFO_HEADER_MIN_SIZE);
            if header_ptr.is_null() {
                CloseHandle(handle);
                continue;
            }

            let header = std::slice::from_raw_parts(header_ptr, HWINFO_HEADER_MIN_SIZE);
            let signature = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
            let reading_offset =
                u32::from_le_bytes([header[32], header[33], header[34], header[35]]) as usize;
            let reading_size =
                u32::from_le_bytes([header[36], header[37], header[38], header[39]]) as usize;
            let num_readings =
                u32::from_le_bytes([header[40], header[41], header[42], header[43]]) as usize;

            let total_size =
                if signature == HWINFO_SIGNATURE && reading_size >= HWINFO_READING_MIN_SIZE {
                    reading_size
                        .checked_mul(num_readings)
                        .and_then(|section| reading_offset.checked_add(section))
                } else {
                    None
                };

            UnmapViewOfFile(header_ptr.cast());

            let result = if let Some(size) =
                total_size.filter(|&s| (HWINFO_HEADER_MIN_SIZE..=16 * 1024 * 1024).contains(&s))
            {
                let full_ptr = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, size);
                if full_ptr.is_null() {
                    None
                } else {
                    let full_slice = std::slice::from_raw_parts(full_ptr, size);
                    let temp = parse_hwinfo_shared_memory(full_slice);
                    UnmapViewOfFile(full_ptr.cast());
                    temp
                }
            } else {
                None
            };

            CloseHandle(handle);
            if result.is_some() {
                return result;
            }
        }
    }

    None
}

/// Reads ACPI thermal zone temperatures natively via Windows PDH (`pdh.dll`), which works
/// without Administrator privileges and without spawning any subprocesses.
#[cfg(target_os = "windows")]
fn read_windows_pdh_thermal_zone() -> Option<f32> {
    use std::ffi::c_void;

    const PDH_FMT_DOUBLE: u32 = 0x0000_0200;
    const PDH_MORE_DATA: u32 = 0x8000_07D2;

    #[repr(C)]
    struct PdhFmtCounterValueItemW {
        sz_name: *const u16,
        c_status: u32,
        _pad: u32,
        double_value: f64,
    }

    #[link(name = "pdh")]
    extern "system" {
        fn PdhOpenQueryW(
            sz_data_source: *const u16,
            dw_user_data: usize,
            ph_query: *mut *mut c_void,
        ) -> u32;
        fn PdhAddEnglishCounterW(
            h_query: *mut c_void,
            sz_full_counter_path: *const u16,
            dw_user_data: usize,
            ph_counter: *mut *mut c_void,
        ) -> u32;
        fn PdhCollectQueryData(h_query: *mut c_void) -> u32;
        fn PdhGetFormattedCounterArrayW(
            h_counter: *mut c_void,
            dw_format: u32,
            lpdw_buffer_size: *mut u32,
            lpdw_item_count: *mut u32,
            item_buffer: *mut PdhFmtCounterValueItemW,
        ) -> u32;
        fn PdhCloseQuery(h_query: *mut c_void) -> u32;
    }

    let counter_path: Vec<u16> = "\\Thermal Zone Information(*)\\High Precision Temperature"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    // SAFETY: Standard Windows PDH query lifecycle; query handle is always closed and buffer is
    // sized dynamically from the first `PdhGetFormattedCounterArrayW` call.
    unsafe {
        let mut query: *mut c_void = std::ptr::null_mut();
        if PdhOpenQueryW(std::ptr::null(), 0, &mut query) != 0 || query.is_null() {
            return None;
        }

        let mut counter: *mut c_void = std::ptr::null_mut();
        let add_res = PdhAddEnglishCounterW(query, counter_path.as_ptr(), 0, &mut counter);
        if add_res != 0 || counter.is_null() {
            PdhCloseQuery(query);
            return None;
        }

        if PdhCollectQueryData(query) != 0 {
            PdhCloseQuery(query);
            return None;
        }

        let mut buf_size: u32 = 0;
        let mut item_count: u32 = 0;
        let probe_res = PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut buf_size,
            &mut item_count,
            std::ptr::null_mut(),
        );

        let mut best_temp: Option<f32> = None;
        if probe_res == PDH_MORE_DATA && buf_size > 0 && item_count > 0 {
            let align = std::mem::align_of::<PdhFmtCounterValueItemW>();
            let layout = std::alloc::Layout::from_size_align(buf_size as usize, align).ok();
            if let Some(layout) = layout {
                let raw_buf = std::alloc::alloc(layout);
                if !raw_buf.is_null() {
                    let items_ptr = raw_buf.cast::<PdhFmtCounterValueItemW>();
                    if PdhGetFormattedCounterArrayW(
                        counter,
                        PDH_FMT_DOUBLE,
                        &mut buf_size,
                        &mut item_count,
                        items_ptr,
                    ) == 0
                    {
                        let item_size = std::mem::size_of::<PdhFmtCounterValueItemW>();
                        let max_items = (buf_size as usize) / item_size;
                        let safe_count = (item_count as usize).min(max_items);
                        let items = std::slice::from_raw_parts(items_ptr, safe_count);
                        for item in items {
                            if item.c_status == 0 {
                                if let Some(celsius) = decikelvin_to_celsius(item.double_value) {
                                    best_temp = Some(match best_temp {
                                        Some(prev) => prev.max(celsius),
                                        None => celsius,
                                    });
                                }
                            }
                        }
                    }
                    std::alloc::dealloc(raw_buf, layout);
                }
            }
        }

        PdhCloseQuery(query);
        best_temp
    }
}

/// Queries NVIDIA GPUs via `nvidia-smi` with a strict deadline and hidden console on Windows.
fn query_nvidia_smi(stop_flag: &AtomicBool) -> Option<Vec<GpuTelemetry>> {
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

    let stdout = run_command_with_timeout(&mut cmd, NVIDIA_SMI_TIMEOUT, stop_flag)?;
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

/// Parses `name|qwMemorySizeBytes` lines from the 64-bit Windows display-adapter registry fallback.
/// Never relies on 32-bit `Win32_VideoController.AdapterRAM`; reports `None` if 64-bit VRAM size is absent.
pub fn parse_windows_gpu_fallback(output: &str) -> Vec<GpuTelemetry> {
    output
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
                source: "registry-64bit".to_string(),
            })
        })
        .collect()
}

fn parse_optional_f32(raw: &str) -> Option<f32> {
    raw.parse::<f32>().ok().filter(|v| v.is_finite())
}

fn parse_optional_f64(raw: &str) -> Option<f64> {
    raw.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Deferred one-time fallback GPU adapter discovery on Windows using the 64-bit
/// `HardwareInformation.qwMemorySize` registry value (never truncated 32-bit `AdapterRAM`).
#[cfg(target_os = "windows")]
fn detect_fallback_gpus_once(stop_flag: &AtomicBool) -> Vec<GpuTelemetry> {
    let script = r#"
$base = 'HKLM:\SYSTEM\ControlSet001\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}'
Get-ChildItem -Path $base -ErrorAction SilentlyContinue | Where-Object { $_.PSChildName -match '^\d{4}$' } | ForEach-Object {
  $p = Get-ItemProperty -Path $_.PSPath -ErrorAction SilentlyContinue
  $name = $p.DriverDesc
  if ($name) {
    $mem = $p.'HardwareInformation.qwMemorySize'
    if ($mem -is [uint64] -or $mem -is [int64]) {
      "$name|$mem"
    } else {
      "$name|"
    }
  }
}
"#;

    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);

    match run_command_with_timeout(&mut cmd, FALLBACK_GPU_TIMEOUT, stop_flag) {
        Some(stdout) => parse_windows_gpu_fallback(&stdout),
        None => Vec::new(),
    }
}

#[cfg(not(target_os = "windows"))]
fn detect_fallback_gpus_once(_stop_flag: &AtomicBool) -> Vec<GpuTelemetry> {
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
    fn parses_64bit_windows_fallback_vram_above_4gib_and_missing_values() {
        // 16 GiB = 17_179_869_184 bytes (> u32::MAX)
        let sample = "AMD Radeon RX 7900 XTX|17179869184\nIntel UHD Graphics|\n";
        let gpus = parse_windows_gpu_fallback(sample);
        assert_eq!(gpus.len(), 2);

        assert_eq!(gpus[0].name, "AMD Radeon RX 7900 XTX");
        assert_eq!(gpus[0].vram_total_mb, Some(16384.0));
        assert_eq!(gpus[0].vram_used_mb, None);

        assert_eq!(gpus[1].name, "Intel UHD Graphics");
        assert_eq!(gpus[1].vram_total_mb, None);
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

    #[test]
    fn converts_decikelvin_to_celsius_safely() {
        let temp = decikelvin_to_celsius(3010.0).expect("valid decikelvin");
        assert!((temp - 27.85).abs() < 0.05);
        assert_eq!(decikelvin_to_celsius(0.0), None);
        assert_eq!(decikelvin_to_celsius(5000.0), None);
    }

    #[test]
    fn parses_hwinfo_shared_memory_binary_layout() {
        let reading_size: usize = 316;
        let reading_offset: usize = 44;
        let num_readings: usize = 2;
        let mut buf = vec![0u8; reading_offset + reading_size * num_readings];

        // Header
        buf[0..4].copy_from_slice(&HWINFO_SIGNATURE.to_le_bytes());
        buf[32..36].copy_from_slice(&(reading_offset as u32).to_le_bytes());
        buf[36..40].copy_from_slice(&(reading_size as u32).to_le_bytes());
        buf[40..44].copy_from_slice(&(num_readings as u32).to_le_bytes());

        // Reading 0: Motherboard CPU sensor = 47.5 C
        let r0 = reading_offset;
        buf[r0..r0 + 4].copy_from_slice(&HWINFO_READING_TYPE_TEMP.to_le_bytes());
        buf[r0 + 12..r0 + 15].copy_from_slice(b"CPU");
        buf[r0 + 284..r0 + 292].copy_from_slice(&47.5_f64.to_le_bytes());

        // Reading 1: Higher-priority IA Cores (Polish label) = 41.0 C
        let r1 = reading_offset + reading_size;
        buf[r1..r1 + 4].copy_from_slice(&HWINFO_READING_TYPE_TEMP.to_le_bytes());
        buf[r1 + 12..r1 + 20].copy_from_slice(b"IA Cores");
        buf[r1 + 140..r1 + 160].copy_from_slice(b"Rdzenie procesora IA");
        buf[r1 + 284..r1 + 292].copy_from_slice(&41.0_f64.to_le_bytes());

        assert_eq!(parse_hwinfo_shared_memory(&buf), Some(41.0));
    }
}
