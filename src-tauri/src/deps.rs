//! System information, dependency checks and the one-click installer for
//! missing components (FFmpeg). Everything here is best-effort: the app must
//! stay usable even when a probe fails.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager};

use crate::engine;
use crate::state::AppState;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn hidden(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

/// Runs a PowerShell snippet and returns its stdout, trimmed.
#[cfg(windows)]
fn powershell(script: &str) -> String {
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    hidden(&mut cmd);
    match cmd.output() {
        Ok(output) if output.status.success() => {
            String::from_utf8_lossy(&output.stdout).trim().to_string()
        }
        _ => String::new(),
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gpu {
    pub name: String,
    pub driver: String,
    pub memory_mb: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemInfo {
    pub version: String,
    pub os: String,
    pub arch: String,
    pub cpu: String,
    pub cores: usize,
    pub ram_gb: f64,
    pub gpus: Vec<Gpu>,
    pub encoders: Vec<String>,
    pub ffmpeg_version: String,
    pub ffmpeg_path: String,
    pub ffprobe_path: String,
    pub output_dir: String,
    pub data_dir: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Dependency {
    pub id: String,
    pub name: String,
    pub detail: String,
    /// ok | missing | optional
    pub status: String,
    /// install | link | ""
    pub action: String,
    pub path: String,
}

#[cfg(windows)]
fn gpus_and_system() -> (Vec<Gpu>, String, f64) {
    // AdapterRAM nel WMI è un int32 e si ferma a 4 GB: la VRAM vera sta nel
    // registro della classe display, unita qui per nome dell'adattatore.
    let script = concat!(
        "$vram = @{};",
        "$cls = 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e968-e325-11ce-bfc1-08002be10318}';",
        "Get-ChildItem $cls -ErrorAction SilentlyContinue | ForEach-Object {",
        "  $p = Get-ItemProperty $_.PSPath -ErrorAction SilentlyContinue;",
        "  if ($p.DriverDesc -and $p.'HardwareInformation.qwMemorySize') { $vram[$p.DriverDesc] = [uint64]$p.'HardwareInformation.qwMemorySize' }",
        "};",
        "$gpus = @(Get-CimInstance Win32_VideoController | ForEach-Object {",
        "  $name = $_.Name; $mem = 0;",
        "  if ($vram.ContainsKey($name)) { $mem = $vram[$name] } elseif ($_.AdapterRAM -gt 0) { $mem = [uint64]$_.AdapterRAM };",
        "  [pscustomobject]@{ Name = $name; DriverVersion = $_.DriverVersion; Memory = $mem }",
        "});",
        "$cpu = (Get-CimInstance Win32_Processor | Select-Object -First 1 -ExpandProperty Name);",
        "$ram = [math]::Round((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory/1GB,1);",
        "@{ gpus = $gpus; cpu = $cpu; ram = $ram } | ConvertTo-Json -Compress -Depth 4"
    );
    let raw = powershell(script);
    if raw.is_empty() {
        return (Vec::new(), String::new(), 0.0);
    }
    let Ok(json) = serde_json::from_str::<Value>(&raw) else {
        return (Vec::new(), String::new(), 0.0);
    };

    let mut gpus: Vec<Gpu> = Vec::new();
    let list = if json["gpus"].is_array() {
        json["gpus"].as_array().cloned().unwrap_or_default()
    } else if json["gpus"].is_object() {
        vec![json["gpus"].clone()]
    } else {
        Vec::new()
    };
    for entry in list {
        let name = entry["Name"].as_str().unwrap_or("").trim().to_string();
        if name.is_empty() {
            continue;
        }
        // Virtual adapters (Basic Render Driver) are noise in a GPU list.
        let lower = name.to_ascii_lowercase();
        if lower.contains("basic render") || lower.contains("remote display") {
            continue;
        }
        let driver = entry["DriverVersion"].as_str().unwrap_or("").to_string();
        let memory = entry["Memory"]
            .as_u64()
            .map(|value| value / (1024 * 1024))
            .unwrap_or(0);
        gpus.push(Gpu {
            name,
            driver,
            memory_mb: memory,
        });
    }

    let cpu = json["cpu"].as_str().unwrap_or("").to_string();
    let ram = json["ram"].as_f64().unwrap_or(0.0);
    (gpus, cpu, ram)
}

/// Linux/macOS: le stesse informazioni lette da /proc e /etc/os-release, senza
/// dipendenze esterne. Le GPU restano vuote: gli encoder li scopre FFmpeg.
#[cfg(not(windows))]
fn gpus_and_system() -> (Vec<Gpu>, String, f64) {
    let cpu = std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|text| {
            text.lines()
                .find(|line| line.starts_with("model name"))
                .and_then(|line| line.split(':').nth(1).map(|value| value.trim().to_string()))
                .or_else(|| {
                    text.lines()
                        .find(|line| line.starts_with("Model"))
                        .and_then(|line| line.split(':').nth(1).map(|value| value.trim().to_string()))
                })
        })
        .unwrap_or_default();

    let ram = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|text| {
            text.lines()
                .find(|line| line.starts_with("MemTotal"))
                .and_then(|line| line.split_whitespace().nth(1))
                .and_then(|value| value.parse::<f64>().ok())
        })
        .map(|kb| (kb / 1024.0 / 1024.0 * 10.0).round() / 10.0)
        .unwrap_or(0.0);

    (Vec::new(), cpu, ram)
}

#[cfg(windows)]
fn os_name() -> String {
    format!(
        "Windows {}",
        powershell("(Get-CimInstance Win32_OperatingSystem).Caption")
            .replace("Microsoft ", "")
    )
    .trim()
    .to_string()
}

#[cfg(not(windows))]
fn os_name() -> String {
    std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|text| {
            text.lines()
                .find(|line| line.starts_with("PRETTY_NAME="))
                .map(|line| {
                    line.trim_start_matches("PRETTY_NAME=")
                        .trim_matches('"')
                        .to_string()
                })
        })
        .unwrap_or_else(|| "Linux".to_string())
}

fn tool_version(tool: &Path) -> String {
    let mut cmd = Command::new(tool);
    cmd.arg("-version")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    hidden(&mut cmd);
    match cmd.output() {
        Ok(output) if output.status.success() => {
            let text = String::from_utf8_lossy(&output.stdout);
            let first = text.lines().next().unwrap_or("").trim().to_string();
            first
                .split("Copyright")
                .next()
                .unwrap_or(&first)
                .trim()
                .to_string()
        }
        _ => String::new(),
    }
}

pub fn system_info(app: &AppHandle, state: &AppState) -> SystemInfo {
    let (gpus, cpu, ram) = gpus_and_system();
    let ffmpeg = state.ffmpeg().or_else(|| engine::resolve_tool("ffmpeg"));
    let ffprobe = state.ffprobe().or_else(|| engine::resolve_tool("ffprobe"));

    SystemInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        os: os_name(),
        arch: std::env::consts::ARCH.to_string(),
        cpu,
        cores: std::thread::available_parallelism()
            .map(|value| value.get())
            .unwrap_or(1),
        ram_gb: ram,
        gpus,
        encoders: state
            .hardware
            .lock()
            .map(|list| list.clone())
            .unwrap_or_default(),
        ffmpeg_version: ffmpeg
            .as_ref()
            .map(|path| tool_version(path))
            .unwrap_or_default(),
        ffmpeg_path: ffmpeg
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default(),
        ffprobe_path: ffprobe
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default(),
        output_dir: String::new(),
        data_dir: app
            .path()
            .app_data_dir()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default(),
    }
}

#[cfg(not(windows))]
fn webview2_present() -> bool {
    // Su Linux il runtime WebKit è una dipendenza del pacchetto: se l'app è in
    // esecuzione, c'è.
    true
}

#[cfg(windows)]
fn webview2_present() -> bool {
    let script = concat!(
        "$paths = @(",
        "'HKLM:\\SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}',",
        "'HKLM:\\SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}',",
        "'HKCU:\\SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'",
        ");",
        "($paths | Where-Object { Test-Path $_ }).Count -gt 0"
    );
    powershell(script).eq_ignore_ascii_case("true")
}

pub fn check(app: &AppHandle, state: &AppState) -> Vec<Dependency> {
    let mut list: Vec<Dependency> = Vec::new();

    let ffmpeg = state.ffmpeg().or_else(|| engine::resolve_tool("ffmpeg"));
    let ffprobe = state.ffprobe().or_else(|| engine::resolve_tool("ffprobe"));

    list.push(match &ffmpeg {
        Some(path) => Dependency {
            id: "ffmpeg".into(),
            name: "FFmpeg".into(),
            detail: tool_version(path),
            status: "ok".into(),
            action: String::new(),
            path: path.to_string_lossy().into_owned(),
        },
        None => Dependency {
            id: "ffmpeg".into(),
            name: "FFmpeg".into(),
            detail: "Encoder engine not found".into(),
            status: "missing".into(),
            action: "install".into(),
            path: String::new(),
        },
    });

    list.push(match &ffprobe {
        Some(path) => Dependency {
            id: "ffprobe".into(),
            name: "FFprobe".into(),
            detail: "Media inspection ready".into(),
            status: "ok".into(),
            action: String::new(),
            path: path.to_string_lossy().into_owned(),
        },
        None => Dependency {
            id: "ffprobe".into(),
            name: "FFprobe".into(),
            detail: "Media inspection missing".into(),
            status: "missing".into(),
            action: "install".into(),
            path: String::new(),
        },
    });

    let webview = webview2_present();
    list.push(Dependency {
        id: "webview2".into(),
        name: "WebView2 runtime".into(),
        detail: if webview {
            "Installed".into()
        } else {
            "Missing: the interface cannot render".into()
        },
        status: if webview { "ok".into() } else { "missing".into() },
        action: if webview { String::new() } else { "link".into() },
        path: String::new(),
    });

    let data_dir = app.path().app_data_dir().unwrap_or_default();
    let writable = std::fs::create_dir_all(&data_dir).is_ok();
    list.push(Dependency {
        id: "data".into(),
        name: "App data folder".into(),
        detail: if writable {
            "Writable".into()
        } else {
            "Not writable".into()
        },
        status: if writable { "ok".into() } else { "missing".into() },
        action: String::new(),
        path: data_dir.to_string_lossy().into_owned(),
    });

    list
}

fn bin_dir(app: &AppHandle) -> PathBuf {
    app.path()
        .app_data_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("bin")
}

#[cfg(windows)]
fn find_binary(root: &Path, name: &str) -> Option<PathBuf> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path
                .file_name()
                .map(|file| file.eq_ignore_ascii_case(name))
                .unwrap_or(false)
            {
                return Some(path);
            }
        }
    }
    None
}

fn emit_progress(app: &AppHandle, id: &str, stage: &str, percent: f64, done: bool) {
    let _ = app.emit(
        "dep:progress",
        serde_json::json!({
            "id": id,
            "stage": stage,
            "percent": percent,
            "done": done,
        }),
    );
}

/// Linux: FFmpeg arriva già dentro l'AppImage; se manca, si apre la pagina di
/// download invece di provare a installarlo per l'utente.
#[cfg(not(windows))]
fn install_ffmpeg(app: AppHandle) {
    emit_progress(
        &app,
        "ffmpeg",
        "Install FFmpeg with your package manager",
        0.0,
        true,
    );
    let _ = Command::new("xdg-open")
        .arg("https://ffmpeg.org/download.html")
        .spawn();
}

/// Installs FFmpeg + FFprobe into the app data folder. The download and the
/// extraction run through PowerShell, so there is no extra HTTP/zip crate and
/// nothing is written outside the user profile.
#[cfg(windows)]
fn install_ffmpeg(app: AppHandle) {
    let id = "ffmpeg";
    let dir = bin_dir(&app);
    let _ = std::fs::create_dir_all(&dir);

    let zip = std::env::temp_dir().join("molicompressor-ffmpeg.zip");
    let extract = std::env::temp_dir().join("molicompressor-ffmpeg");
    let _ = std::fs::remove_dir_all(&extract);
    let _ = std::fs::remove_file(&zip);

    emit_progress(&app, id, "Downloading FFmpeg…", 8.0, false);

    let url = "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip";
    let script = format!(
        "$ProgressPreference='SilentlyContinue'; Invoke-WebRequest -Uri '{}' -OutFile '{}'",
        url,
        zip.display()
    );
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script.as_str()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    hidden(&mut cmd);
    let status = cmd.status();

    if !matches!(status, Ok(value) if value.success()) {
        emit_progress(&app, id, "Download failed: check your connection", 0.0, true);
        return;
    }

    emit_progress(&app, id, "Extracting…", 62.0, false);
    let script = format!(
        "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
        zip.display(),
        extract.display()
    );
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script.as_str()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    hidden(&mut cmd);
    let status = cmd.status();

    if !matches!(status, Ok(value) if value.success()) {
        emit_progress(&app, id, "Extraction failed", 0.0, true);
        return;
    }

    emit_progress(&app, id, "Installing…", 88.0, false);

    let mut installed = 0;
    for name in ["ffmpeg.exe", "ffprobe.exe"] {
        if let Some(found) = find_binary(&extract, name) {
            let target = dir.join(name);
            if std::fs::copy(&found, &target).is_ok() {
                installed += 1;
            }
        }
    }

    let _ = std::fs::remove_dir_all(&extract);
    let _ = std::fs::remove_file(&zip);

    if installed == 0 {
        emit_progress(&app, id, "No FFmpeg binaries in the archive", 0.0, true);
        return;
    }

    // The queue resolves the tools again on every run, so the new binaries are
    // picked up without restarting the app.
    emit_progress(&app, id, "FFmpeg installed", 100.0, true);
}

pub fn install(app: AppHandle, id: String) -> Result<(), String> {
    match id.as_str() {
        "ffmpeg" | "ffprobe" => {
            std::thread::spawn(move || install_ffmpeg(app));
            Ok(())
        }
        "webview2" => {
            #[cfg(windows)]
            let _ = Command::new("explorer")
                .arg("https://developer.microsoft.com/microsoft-edge/webview2/")
                .spawn();
            #[cfg(not(windows))]
            let _ = Command::new("xdg-open")
                .arg("https://wiki.gnome.org/Projects/WebKitGtk")
                .spawn();
            Ok(())
        }
        other => Err(format!("Unknown component: {}", other)),
    }
}
