use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use serde::Serialize;
use serde_json::Value;

use crate::presets::{self, Preset};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn hidden(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

fn exe_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{}.exe", name)
    } else {
        name.to_string()
    }
}

fn from_path(file: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(file);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Cartelle aggiuntive in cui cercare gli eseguibili: Tauri le riempie all'avvio
/// con la `resource_dir` del pacchetto (AppImage, .deb, NSIS o portable), così
/// FFmpeg è sempre quello che viaggia con l'app.
fn tool_dirs() -> &'static Mutex<Vec<PathBuf>> {
    static DIRS: OnceLock<Mutex<Vec<PathBuf>>> = OnceLock::new();
    DIRS.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn add_tool_dir(dir: PathBuf) {
    if let Ok(mut list) = tool_dirs().lock() {
        if !list.contains(&dir) {
            list.push(dir);
        }
    }
}

/// Su Linux l'eseguibile deve avere il bit di esecuzione: se un archivio o un
/// filesystem lo ha perso, l'app se lo rimette invece di dichiarare FFmpeg
/// "non funzionante".
#[cfg(unix)]
fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(metadata) = std::fs::metadata(path) {
        let mode = metadata.permissions().mode();
        if mode & 0o111 == 0 {
            let mut permissions = metadata.permissions();
            permissions.set_mode(mode | 0o755);
            let _ = std::fs::set_permissions(path, permissions);
        }
    }
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) {}

/// Ordine di ricerca: variabile d'ambiente, cartella risorse del pacchetto,
/// accanto all'eseguibile (build portable), cartella resources del progetto,
/// PATH.
pub fn resolve_tool(name: &str) -> Option<PathBuf> {
    let file = exe_name(name);
    let env_key = format!("{}_PATH", name.to_ascii_uppercase());
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(list) = tool_dirs().lock() {
        for dir in list.iter() {
            candidates.push(dir.join(&file));
        }
    }
    if let Ok(value) = std::env::var(&env_key) {
        if !value.is_empty() {
            candidates.push(PathBuf::from(value));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(&file));
            candidates.push(dir.join("resources").join(&file));
        }
    }
    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("resources")
            .join(&file),
    );
    candidates.push(PathBuf::from("resources").join(&file));
    // Layout dell'AppImage: gli eseguibili stanno in usr/bin, le risorse in
    // usr/lib/<prodotto>. Le stesse cartelle accanto all'eseguibile coprono il
    // pacchetto .deb e l'esecuzione da cartella.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("..").join("lib").join("molicompressor").join(&file));
            candidates.push(dir.join("..").join("resources").join(&file));
        }
    }

    // Componenti installati dall'app (scheda Info → Dependencies).
    for key in ["APPDATA", "LOCALAPPDATA", "XDG_DATA_HOME"] {
        if let Some(base) = std::env::var_os(key) {
            candidates.push(
                PathBuf::from(base)
                    .join("com.moli.molicompressor")
                    .join("bin")
                    .join(&file),
            );
        }
    }

    if std::env::var_os("XDG_DATA_HOME").is_none() {
        if let Some(home) = std::env::var_os("HOME") {
            candidates.push(
                PathBuf::from(home)
                    .join(".local")
                    .join("share")
                    .join("com.moli.molicompressor")
                    .join("bin")
                    .join(&file),
            );
        }
    }

    // Layout dei pacchetti Linux: usr/bin/<app> accanto a usr/lib/<nome>/ che
    // contiene le risorse (AppImage e .deb usano nomi leggermente diversi).
    if let Ok(exe) = std::env::current_exe() {
        if let Some(prefix) = exe.parent().and_then(|bin| bin.parent()) {
            for folder in ["lib", "share"] {
                if let Ok(entries) = std::fs::read_dir(prefix.join(folder)) {
                    for entry in entries.flatten() {
                        candidates.push(entry.path().join(&file));
                    }
                }
            }
        }
    }

    for candidate in candidates {
        if candidate.is_file() {
            make_executable(&candidate);
            return Some(candidate);
        }
    }
    let fallback = from_path(&file).or_else(|| from_path(name));
    if let Some(path) = &fallback {
        make_executable(path);
    }
    fallback
}

/* ---------------------------------------------------------------- partial */

/// Nome del file temporaneo usato durante la codifica: sta nella stessa
/// cartella dell'output e conserva l'estensione finale, perché FFmpeg sceglie
/// il muxer proprio da quella.
pub fn partial_path(output: &Path) -> PathBuf {
    let parent = output.parent().unwrap_or_else(|| Path::new("."));
    let name = output
        .file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "output".to_string());
    parent.join(format!(".moli-part-{}", name))
}

/// Cancella un'eventuale codifica interrotta: il file finale non è mai a metà.
pub fn remove_partial(output: &Path) {
    let _ = std::fs::remove_file(partial_path(output));
}

/* ---------------------------------------------------------------- probe */

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Probe {
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub has_video: bool,
    pub audio_tracks: Vec<u32>,
    pub default_audio: Option<u32>,
    pub subtitle_tracks: Vec<u32>,
}

fn rate(value: &str) -> f64 {
    let mut parts = value.split('/');
    let a: f64 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let b: f64 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1.0);
    if b > 0.0 {
        a / b
    } else {
        a
    }
}

pub fn probe(ffprobe: &Path, file: &Path) -> Result<Probe, String> {
    let mut cmd = Command::new(ffprobe);
    cmd.args([
        "-v",
        "error",
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
    ])
    .arg(file)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    hidden(&mut cmd);

    let output = cmd
        .output()
        .map_err(|error| format!("ffprobe failed to start: {}", error))?;
    if !output.status.success() {
        let details = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if details.is_empty() {
            "ffprobe could not read the file".to_string()
        } else {
            details
        });
    }

    let json: Value = serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("Invalid ffprobe output: {}", error))?;

    let mut result = Probe::default();
    if let Some(streams) = json["streams"].as_array() {
        for stream in streams {
            let kind = stream["codec_type"].as_str().unwrap_or("");
            let index = stream["index"].as_u64().unwrap_or(0) as u32;
            match kind {
                "video" => {
                    if stream["disposition"]["attached_pic"].as_u64().unwrap_or(0) == 1 {
                        continue;
                    }
                    if !result.has_video {
                        result.has_video = true;
                        result.width = stream["width"].as_u64().unwrap_or(0) as u32;
                        result.height = stream["height"].as_u64().unwrap_or(0) as u32;
                        result.fps = rate(stream["avg_frame_rate"].as_str().unwrap_or("0/1"));
                    }
                }
                "audio" => {
                    result.audio_tracks.push(index);
                    // La traccia "default" è quella che il player userebbe: è
                    // l'italiano in un mkv multi-lingua, non la prima in ordine.
                    if result.default_audio.is_none()
                        && stream["disposition"]["default"].as_u64().unwrap_or(0) == 1
                    {
                        result.default_audio = Some(index);
                    }
                }
                "subtitle" => result.subtitle_tracks.push(index),
                _ => {}
            }
        }
    }

    result.duration = json["format"]["duration"]
        .as_str()
        .and_then(|value| value.parse::<f64>().ok())
        .or_else(|| {
            json["streams"]
                .as_array()
                .and_then(|streams| {
                    streams
                        .iter()
                        .find_map(|stream| stream["duration"].as_str())
                })
                .and_then(|value| value.parse::<f64>().ok())
        })
        .unwrap_or(0.0);
    Ok(result)
}

/* ---------------------------------------------------------------- plan */

fn target_height(resolution: &str) -> Option<u32> {
    match resolution {
        "2160p" => Some(2160),
        "1440p" => Some(1440),
        "1080p" => Some(1080),
        "900p" => Some(900),
        "720p" => Some(720),
        "480p" => Some(480),
        "360p" => Some(360),
        _ => None,
    }
}

/// "1,3" → ordinali validi (0-based) delle tracce audio scelte a mano.
fn parse_ordinals(text: &str, total: usize) -> Vec<usize> {
    let mut picked: Vec<usize> = Vec::new();
    for chunk in text.split([',', ';', ' ', '|']) {
        if let Ok(value) = chunk.trim().parse::<usize>() {
            if value >= 1 && value <= total && !picked.contains(&(value - 1)) {
                picked.push(value - 1);
            }
        }
    }
    picked.sort_unstable();
    picked
}

fn video_filter(preset: &Preset, probe: &Probe) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if preset.deinterlace == "on" {
        parts.push("yadif=0:-1:0".into());
    }
    if preset.denoise == "on" {
        // Denoise leggero: toglie grana e bande di compressione senza
        // impastare i dettagli come farebbe un filtro aggressivo.
        parts.push("hqdn3d=2:1:2:3".into());
    }
    if let Some(height) = target_height(&preset.resolution) {
        // Solo riduzione: un video 720p non viene ingrandito a 1080p.
        if probe.height > height {
            parts.push(format!("scale=-2:{}:flags=lanczos", height));
        }
    }
    if preset.fps != "source" {
        if let Ok(fps) = preset.fps.parse::<u32>() {
            parts.push(format!("fps={}", fps));
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(","))
    }
}

fn codec_args(preset: &Preset, encoder: &str, threads: u32) -> Vec<String> {
    let mut args: Vec<String> = vec!["-c:v".into(), encoder.into()];
    let quality = preset.quality.to_string();

    if encoder == "libvpx-vp9" {
        args.push("-crf".into());
        args.push(quality);
        args.push("-b:v".into());
        args.push("0".into());
        args.push("-row-mt".into());
        args.push("1".into());
        args.push("-deadline".into());
        args.push("good".into());
        args.push("-cpu-used".into());
        args.push("2".into());
        if threads > 0 {
            args.push("-threads".into());
            args.push(threads.to_string());
        }
        return args;
    }

    if encoder == "libx265" || encoder == "libx264" {
        args.push("-preset".into());
        args.push(preset.speed.clone());
        args.push("-crf".into());
        args.push(quality);
        args.push("-pix_fmt".into());
        args.push("yuv420p".into());
        if !preset.custom.is_empty() {
            args.push(if encoder == "libx265" {
                "-x265-params".into()
            } else {
                "-x264-params".into()
            });
            args.push(preset.custom.clone());
        }
        if threads > 0 {
            args.push("-threads".into());
            args.push(threads.to_string());
        }
    } else if encoder.ends_with("_nvenc") {
        args.push("-preset".into());
        let speed = if preset.speed.len() == 2 && preset.speed.starts_with('p') {
            preset.speed.clone()
        } else {
            "p5".to_string()
        };
        args.push(speed);
        // Qualità massima possibile sull'encoder hardware: senza questi
        // parametri NVENC produce file grandi con artefatti nei dettagli.
        args.push("-tune".into());
        args.push("hq".into());
        args.push("-rc".into());
        args.push("vbr".into());
        args.push("-cq".into());
        args.push(quality);
        args.push("-b:v".into());
        args.push("0".into());
        args.push("-rc-lookahead".into());
        args.push("32".into());
        args.push("-spatial-aq".into());
        args.push("1".into());
        args.push("-aq-strength".into());
        args.push("8".into());
        args.push("-temporal-aq".into());
        args.push("1".into());
        args.push("-bf".into());
        args.push(if encoder.contains("hevc") { "5" } else { "4" }.into());
        args.push("-multipass".into());
        args.push("fullres".into());
    } else if encoder.ends_with("_qsv") {
        args.push("-preset".into());
        args.push("slow".into());
        args.push("-global_quality".into());
        args.push(quality);
        args.push("-look_ahead".into());
        args.push("1".into());
    } else if encoder.ends_with("_amf") {
        args.push("-quality".into());
        args.push("quality".into());
        args.push("-rc".into());
        args.push("cqp".into());
        args.push("-qp_i".into());
        args.push(quality.clone());
        args.push("-qp_p".into());
        args.push(quality);
    } else {
        args.push("-crf".into());
        args.push(quality);
    }

    if encoder == "libx265" || encoder.contains("hevc") {
        args.push("-tag:v".into());
        args.push("hvc1".into());
    }
    args
}

pub fn build_video_args(
    preset: &Preset,
    probe: &Probe,
    encoder: &str,
    input: &Path,
    output: &Path,
    threads: u32,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "warning".into(),
        "-nostdin".into(),
        "-y".into(),
        "-progress".into(),
        "pipe:1".into(),
        // Un aggiornamento ogni mezzo secondo: la UI resta fluida e il processo
        // non viene disturbato.
        "-stats_period".into(),
        "0.5".into(),
        "-nostats".into(),
        // Decodifica sulla GPU: la CPU resta libera per l'encoder.
        "-hwaccel".into(),
        "auto".into(),
        "-i".into(),
        input.to_string_lossy().into_owned(),
    ];

    if let Some(filter) = video_filter(preset, probe) {
        if threads > 0 {
            args.push("-filter_threads".into());
            args.push(threads.to_string());
        }
        args.push("-vf".into());
        args.push(filter);
    }

    args.push("-map".into());
    args.push("0:v:0".into());

    let tracks = &probe.audio_tracks;
    let merge = preset.audio_tracks == "merge";

    if tracks.is_empty() || preset.audio_codec == "none" {
        args.push("-an".into());
    } else {
        let default_ordinal = probe
            .default_audio
            .and_then(|stream| tracks.iter().position(|index| *index == stream))
            .unwrap_or(0);
        let ordinals: Vec<usize> = match preset.audio_tracks.as_str() {
            "first" => vec![default_ordinal],
            "custom" => {
                let picked = parse_ordinals(&preset.audio_selection, tracks.len());
                if picked.is_empty() {
                    vec![default_ordinal]
                } else {
                    picked
                }
            }
            _ => (0..tracks.len()).collect(),
        };

        if merge && ordinals.len() > 1 {
            // Tutte le tracce diventano una sola: ogni ingresso viene portato
            // allo stesso formato, poi `amix` le somma senza clipping.
            let mut chain = String::new();
            let mut labels = String::new();
            for (slot, ordinal) in ordinals.iter().enumerate() {
                chain.push_str(&format!(
                    "[0:a:{}]aformat=sample_fmts=fltp:sample_rates={}:channel_layouts=stereo[a{}];",
                    ordinal, preset.audio_sample_rate, slot
                ));
                labels.push_str(&format!("[a{}]", slot));
            }
            chain.push_str(&format!(
                "{}amix=inputs={}:duration=longest:dropout_transition=0:normalize=1[aout]",
                labels,
                ordinals.len()
            ));
            args.push("-filter_complex".into());
            args.push(chain);
            args.push("-map".into());
            args.push("[aout]".into());
        } else {
            for ordinal in &ordinals {
                args.push("-map".into());
                args.push(format!("0:{}", tracks[*ordinal]));
            }
        }

        // Con il mix non si può copiare: il flusso è nuovo e va codificato.
        if preset.audio_codec == "copy" && !merge {
            args.push("-c:a".into());
            args.push("copy".into());
        } else {
            args.push("-c:a".into());
            args.push(if preset.audio_codec == "opus" {
                "libopus".into()
            } else {
                "aac".into()
            });
            args.push("-b:a".into());
            args.push(format!("{}k", preset.audio_bitrate));
            if preset.audio_codec != "opus" {
                args.push("-ar".into());
                args.push(preset.audio_sample_rate.to_string());
            }
            match preset.audio_channels.as_str() {
                "stereo" => {
                    args.push("-ac".into());
                    args.push("2".into());
                }
                "mono" => {
                    args.push("-ac".into());
                    args.push("1".into());
                }
                _ => {}
            }
        }
    }

    // Sottotitoli: "auto" li tiene solo dove il container li supporta davvero.
    let keep_subs = preset.subtitles != "none"
        && !probe.subtitle_tracks.is_empty()
        && (preset.subtitles == "keep" || preset.container == "mkv");
    if keep_subs {
        args.push("-map".into());
        args.push("0:s?".into());
        args.push("-c:s".into());
        args.push(
            match preset.container.as_str() {
                "mkv" => "copy",
                "webm" => "webvtt",
                _ => "mov_text",
            }
            .into(),
        );
    } else {
        args.push("-sn".into());
    }

    args.extend(codec_args(preset, encoder, threads));

    if preset.keyint > 0 {
        args.push("-g".into());
        args.push(preset.keyint.to_string());
    }
    if preset.maxrate > 0 {
        args.push("-maxrate".into());
        args.push(format!("{}k", preset.maxrate));
        args.push("-bufsize".into());
        args.push(format!("{}k", preset.maxrate * 2));
    }

    args.push("-map_metadata".into());
    args.push(if preset.metadata == "strip" { "-1" } else { "0" }.into());
    if preset.container == "mp4" && preset.faststart != "off" {
        args.push("-movflags".into());
        args.push("+faststart".into());
    }
    args.push(output.to_string_lossy().into_owned());
    args
}

pub fn image_args(preset: &Preset, probe: &Probe, input: &Path, output: &Path) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostdin".into(),
        "-y".into(),
        "-i".into(),
        input.to_string_lossy().into_owned(),
    ];

    let max_edge = preset.image_max_edge;
    let longest = probe.width.max(probe.height);
    if max_edge > 0 && longest > max_edge && probe.width > 0 && probe.height > 0 {
        let ratio = max_edge as f64 / longest as f64;
        let width = ((probe.width as f64 * ratio).round() as u32).max(2) & !1;
        let height = ((probe.height as f64 * ratio).round() as u32).max(2) & !1;
        args.push("-vf".into());
        args.push(format!("scale={}:{}:flags=lanczos", width, height));
    }

    let quality = preset.image_quality.clamp(1, 31);
    let ext = output
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => {
            args.push("-c:v".into());
            args.push("mjpeg".into());
            args.push("-q:v".into());
            args.push(quality.to_string());
            args.push("-pix_fmt".into());
            args.push("yuvj420p".into());
        }
        "png" => {
            args.push("-c:v".into());
            args.push("png".into());
            args.push("-compression_level".into());
            args.push("9".into());
            args.push("-pred".into());
            args.push("mixed".into());
        }
        "webp" => {
            let webp_quality = (100i64 - quality as i64 * 3).clamp(30, 95);
            args.push("-c:v".into());
            args.push("libwebp".into());
            args.push("-quality".into());
            args.push(webp_quality.to_string());
            args.push("-compression_level".into());
            args.push("6".into());
        }
        _ => {}
    }

    // EXIF contiene l'orientamento: senza, le foto verticali ruotano.
    args.push("-map_metadata".into());
    args.push("0".into());
    args.push(output.to_string_lossy().into_owned());
    args
}

/* ---------------------------------------------------------------- run */

#[derive(Clone, Copy, Debug, Default)]
pub struct Progress {
    pub progress: f64,
    #[allow(dead_code)]
    pub seconds: f64,
    pub speed: f64,
    pub fps: f64,
    pub eta: Option<f64>,
}

pub fn kill_pid(pid: u32) {
    #[cfg(windows)]
    {
        let mut cmd = Command::new("taskkill");
        cmd.args(["/PID", &pid.to_string(), "/T", "/F"]);
        hidden(&mut cmd);
        let _ = cmd.output();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("kill")
            .args(["-9", &pid.to_string()])
            .output();
    }
}

pub fn run_ffmpeg(
    ffmpeg: &Path,
    args: &[String],
    duration: f64,
    pid_slot: &Mutex<Option<u32>>,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<(), String> {
    let mut cmd = Command::new(ffmpeg);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hidden(&mut cmd);

    crate::state::log(format!("$ ffmpeg {}", args.join(" ")));

    let mut child = cmd
        .spawn()
        .map_err(|error| format!("FFmpeg failed to start: {}", error))?;
    let child_id = child.id();
    if let Ok(mut slot) = pid_slot.lock() {
        *slot = Some(child_id);
    }

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    // Ogni riga finisce subito nella console della UI: se la codifica fallisce
    // l'utente vede il messaggio di FFmpeg, non solo un generico "error".
    let stderr_handle = std::thread::spawn(move || {
        let mut tail: Vec<String> = Vec::new();
        if let Some(stream) = stderr {
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                let text = line.trim_end().to_string();
                if text.trim().is_empty() {
                    continue;
                }
                crate::state::log(&text);
                tail.push(text);
                if tail.len() > 12 {
                    tail.remove(0);
                }
            }
        }
        tail.join(" | ")
    });

    let mut speed = 0.0f64;
    let mut fps = 0.0f64;
    let mut cancelled = false;

    if let Some(stream) = stdout {
        let reader = BufReader::new(stream);
        for line in reader.lines().map_while(Result::ok) {
            if cancel.load(Ordering::SeqCst) {
                cancelled = true;
                kill_pid(child_id);
                break;
            }
            if let Some(value) = line.strip_prefix("out_time_us=") {
                if let Ok(microseconds) = value.trim().parse::<i64>() {
                    let seconds = (microseconds as f64 / 1_000_000.0).max(0.0);
                    let progress = if duration > 0.0 {
                        (seconds / duration).clamp(0.0, 0.999)
                    } else {
                        0.0
                    };
                    let eta = if speed > 0.0 && duration > 0.0 {
                        Some(((duration - seconds).max(0.0)) / speed)
                    } else {
                        None
                    };
                    on_progress(Progress {
                        progress,
                        seconds,
                        speed,
                        fps,
                        eta,
                    });
                }
            } else if let Some(value) = line.strip_prefix("speed=") {
                let cleaned = value.trim().trim_end_matches('x');
                if let Ok(parsed) = cleaned.parse::<f64>() {
                    // "N/A" sulle prime righe non deve azzerare la stima.
                    if parsed > 0.0 {
                        speed = parsed;
                    }
                }
            } else if let Some(value) = line.strip_prefix("fps=") {
                if let Ok(parsed) = value.trim().parse::<f64>() {
                    if parsed > 0.0 {
                        fps = parsed;
                    }
                }
            }
        }
    }

    let status = child.wait().map_err(|error| error.to_string())?;
    if let Ok(mut slot) = pid_slot.lock() {
        *slot = None;
    }
    let details = stderr_handle.join().unwrap_or_default();

    if cancelled {
        crate::state::log("× cancelled by user");
        return Err("cancelled".to_string());
    }
    if !status.success() {
        crate::state::log(format!(
            "✖ ffmpeg exited with code {}",
            status
                .code()
                .map(|code| code.to_string())
                .unwrap_or_else(|| "?".to_string())
        ));
        return Err(if details.is_empty() {
            format!("FFmpeg exited with code {:?}", status.code())
        } else {
            details
        });
    }
    crate::state::log("✔ ffmpeg finished");
    Ok(())
}

fn without_hwaccel(args: &[String]) -> Vec<String> {
    let mut filtered = Vec::with_capacity(args.len());
    let mut index = 0;
    while index < args.len() {
        if args[index] == "-hwaccel" {
            index += 2;
            continue;
        }
        filtered.push(args[index].clone());
        index += 1;
    }
    filtered
}

/// Se la decodifica GPU non regge il file, si riprova in software invece di
/// far fallire l'intero elemento della coda.
pub fn run_with_fallback(
    ffmpeg: &Path,
    args: &[String],
    duration: f64,
    pid_slot: &Mutex<Option<u32>>,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<(), String> {
    match run_ffmpeg(ffmpeg, args, duration, pid_slot, cancel, on_progress) {
        Ok(()) => Ok(()),
        Err(error) => {
            if error == "cancelled" || !args.iter().any(|arg| arg == "-hwaccel") {
                return Err(error);
            }
            crate::state::log("! GPU decoding failed, retrying in software");
            let filtered = without_hwaccel(args);
            run_ffmpeg(ffmpeg, &filtered, duration, pid_slot, cancel, on_progress)
        }
    }
}

/* ---------------------------------------------------------------- hardware */

pub fn test_encoder(ffmpeg: &Path, encoder: &str) -> bool {
    let mut cmd = Command::new(ffmpeg);
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-f",
        "lavfi",
        "-i",
        "color=c=black:s=320x240:r=15",
        "-t",
        "0.3",
        "-c:v",
        encoder,
        "-f",
        "null",
        "-",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    hidden(&mut cmd);
    cmd.status().map(|status| status.success()).unwrap_or(false)
}

/// Encoder hardware in ordine di preferenza (AV1, HEVC, H.264).
pub fn detect_hardware(ffmpeg: &Path) -> Vec<String> {
    [
        "av1_nvenc",
        "av1_qsv",
        "av1_amf",
        "hevc_nvenc",
        "hevc_qsv",
        "hevc_amf",
        "h264_nvenc",
        "h264_qsv",
        "h264_amf",
    ]
    .into_iter()
    .filter(|encoder| test_encoder(ffmpeg, encoder))
    .map(|encoder| encoder.to_string())
    .collect()
}

/// Con "GPU al massimo" l'encoder hardware vince sempre: si prende quello
/// della stessa famiglia del codec scelto (HEVC→hevc_*, H.264→h264_*, AV1/VP9→av1_*).
pub fn pick_hardware(current: &str, hardware: &[String]) -> Option<String> {
    if hardware.is_empty() {
        return None;
    }
    if hardware.iter().any(|encoder| encoder == current) {
        return Some(current.to_string());
    }
    let wanted: &[&str] = if current.contains("265") || current.contains("hevc") {
        &["hevc_nvenc", "hevc_qsv", "hevc_amf"]
    } else if current.contains("264") || current.contains("h264") {
        &["h264_nvenc", "h264_qsv", "h264_amf"]
    } else if current.contains("av1") || current.contains("vp9") {
        &["av1_nvenc", "av1_qsv", "av1_amf"]
    } else {
        &["hevc_nvenc", "hevc_qsv", "hevc_amf", "h264_nvenc"]
    };
    for name in wanted {
        if let Some(found) = hardware.iter().find(|encoder| encoder == name) {
            return Some(found.clone());
        }
    }
    None
}

/// Stima del peso finale senza codificare.
///
/// Il bitrate di un CRF dipende da quanto è complesso il contenuto, quindi si
/// parte dal bitrate della sorgente (proxy della complessità), lo si scala per
/// la curva del CRF (-1 stop ogni 6 punti), per la riduzione di risoluzione e
/// per il tetto di fps, poi si aggiunge l'audio. È una stima: ±30% è normale.
pub fn estimate_bytes(
    preset: &Preset,
    width: u32,
    height: u32,
    fps: f64,
    duration: f64,
    source_bytes: u64,
) -> u64 {
    if duration <= 0.0 || width == 0 || height == 0 || source_bytes == 0 {
        return 0;
    }

    let target = target_height(&preset.resolution)
        .unwrap_or(height)
        .min(height)
        .max(2);
    let scale = target as f64 / height as f64;
    let out_width = ((width as f64 * scale).round() as u32).max(2);

    let source_fps = if fps > 0.0 { fps } else { 30.0 };
    let mut used_fps = source_fps;
    if let Ok(cap) = preset.fps.parse::<f64>() {
        if cap > 0.0 && cap < used_fps {
            used_fps = cap;
        }
    }

    let encoder = preset.video_encoder.as_str();
    let hardware = encoder.contains("nvenc") || encoder.contains("qsv") || encoder.contains("amf");
    let codec_factor = if encoder.contains("265") || encoder.contains("hevc") {
        1.0
    } else if encoder.contains("264") || encoder.contains("h264") {
        1.45
    } else if encoder.contains("av1") {
        0.88
    } else if encoder.contains("vp9") {
        0.95
    } else {
        1.0
    };

    // 0.45 = frazione di bitrate che sopravvive a un HEVC CRF 28, calibrata
    // misurando contenuto molto dettagliato (0.36) e contenuto semplice (0.63).
    let mut ratio = 0.45
        * 2f64.powf((28.0 - preset.quality as f64) / 6.0)
        * codec_factor
        * if hardware { 1.05 } else { 1.0 };
    ratio = ratio.clamp(0.03, 0.92);

    let source_bps = (source_bytes as f64 * 8.0) / duration;
    let source_video_bps = (source_bps - 128_000.0).max(150_000.0);
    let pixel_scale = ((out_width as f64 * target as f64) / (width as f64 * height as f64))
        * (used_fps / source_fps);
    let video_bps = source_video_bps * ratio * pixel_scale;

    let audio_bps = match preset.audio_codec.as_str() {
        "none" => 0.0,
        "copy" => 192_000.0,
        _ => preset.audio_bitrate as f64 * 1000.0,
    };

    (((video_bps + audio_bps) * duration) / 8.0).max(16_384.0) as u64
}

pub fn auto_encoder(preset: &Preset, hardware: &[String]) -> String {
    if preset.video_encoder == "auto-hardware" {
        hardware
            .first()
            .cloned()
            .unwrap_or_else(|| "libx265".to_string())
    } else {
        preset.video_encoder.to_string()
    }
}

/* ---------------------------------------------------------------- cli */

/// `molicompressor --estimate <input> [--preset id] [--gpu force]`
/// Stampa la stima del peso finale in JSON, utile per tarare il modello.
pub fn cli_estimate(args: &[String]) -> i32 {
    if args.len() < 3 {
        eprintln!("Usage: molicompressor --estimate <input> [--preset id] [--gpu force|cpu]");
        return 2;
    }
    let input = PathBuf::from(&args[2]);
    let mut preset_id = presets::DEFAULT_PRESET.to_string();
    let mut custom = presets::Custom::default();
    let mut gpu_mode = "cpu".to_string();

    let mut index = 3;
    while index < args.len() {
        match args[index].as_str() {
            "--preset" => {
                if let Some(value) = args.get(index + 1) {
                    preset_id = value.clone();
                }
                index += 2;
            }
            "--crf" => {
                if let Some(value) = args.get(index + 1) {
                    custom.quality = value.parse().unwrap_or(0);
                }
                index += 2;
            }
            "--gpu" => {
                if let Some(value) = args.get(index + 1) {
                    gpu_mode = value.clone();
                }
                index += 2;
            }
            _ => index += 1,
        }
    }

    let Some(ffprobe) = resolve_tool("ffprobe") else {
        eprintln!("ffprobe not found");
        return 1;
    };
    let media = match probe(&ffprobe, &input) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("{}", error);
            return 1;
        }
    };

    let mut preset = presets::resolve(&preset_id, &custom);
    if gpu_mode != "cpu" {
        if let Some(ffmpeg) = resolve_tool("ffmpeg") {
            let hardware = detect_hardware(&ffmpeg);
            if let Some(encoder) = pick_hardware(&preset.video_encoder, &hardware) {
                preset.video_encoder = encoder;
            }
        }
    }

    let source_bytes = std::fs::metadata(&input).map(|meta| meta.len()).unwrap_or(0);
    let bytes = estimate_bytes(
        &preset,
        media.width,
        media.height,
        media.fps,
        media.duration,
        source_bytes,
    );
    println!(
        "{{\"bytes\":{},\"duration\":{:.2},\"width\":{},\"height\":{},\"fps\":{:.2},\"encoder\":\"{}\"}}",
        bytes, media.duration, media.width, media.height, media.fps, preset.video_encoder
    );
    0
}

/// `molicompressor --compress <input> <output> [--preset id] [--threads n]`
/// più gli override in stile HandBrake (--crf, --container, --audio…).
/// Serve per la verifica da terminale e per script/automazioni.
pub fn cli_compress(args: &[String]) -> i32 {
    if args.len() < 4 {
        eprintln!(
            "Usage: molicompressor --compress <input> <output> [--preset id] [--threads n] \
             [--gpu force|cpu] [--crf n] [--container mp4|mkv|webm] [--encoder libx265|libx264] \
             [--speed slower] [--resolution 1080p] [--fps 30] \
             [--audio aac|opus|copy|none] [--audio-bitrate 128] [--params k=v:k=v]"
        );
        return 2;
    }
    let input = PathBuf::from(&args[2]);
    let output = PathBuf::from(&args[3]);
    let mut preset_id = presets::DEFAULT_PRESET.to_string();
    let mut threads = 0u32;
    let mut custom = presets::Custom::default();
    let mut gpu_mode = "cpu".to_string();

    let mut index = 4;
    while index < args.len() {
        match args[index].as_str() {
            "--preset" => {
                if let Some(value) = args.get(index + 1) {
                    preset_id = value.clone();
                }
                index += 2;
            }
            "--threads" => {
                if let Some(value) = args.get(index + 1) {
                    threads = value.parse().unwrap_or(0);
                }
                index += 2;
            }
            "--crf" => {
                if let Some(value) = args.get(index + 1) {
                    custom.quality = value.parse().unwrap_or(0);
                }
                index += 2;
            }
            "--container" => {
                if let Some(value) = args.get(index + 1) {
                    custom.container = value.clone();
                }
                index += 2;
            }
            "--encoder" => {
                if let Some(value) = args.get(index + 1) {
                    custom.video_encoder = value.clone();
                }
                index += 2;
            }
            "--speed" => {
                if let Some(value) = args.get(index + 1) {
                    custom.speed = value.clone();
                }
                index += 2;
            }
            "--resolution" => {
                if let Some(value) = args.get(index + 1) {
                    custom.resolution = value.clone();
                }
                index += 2;
            }
            "--fps" => {
                if let Some(value) = args.get(index + 1) {
                    custom.fps = value.clone();
                }
                index += 2;
            }
            "--audio" => {
                if let Some(value) = args.get(index + 1) {
                    custom.audio_codec = value.clone();
                }
                index += 2;
            }
            "--audio-bitrate" => {
                if let Some(value) = args.get(index + 1) {
                    custom.audio_bitrate = value.parse().unwrap_or(0);
                }
                index += 2;
            }
            "--params" => {
                if let Some(value) = args.get(index + 1) {
                    custom.params = value.clone();
                }
                index += 2;
            }
            "--audio-tracks" => {
                if let Some(value) = args.get(index + 1) {
                    custom.audio_tracks = value.clone();
                }
                index += 2;
            }
            "--audio-select" => {
                if let Some(value) = args.get(index + 1) {
                    custom.audio_selection = value.clone();
                }
                index += 2;
            }
            "--subtitles" => {
                if let Some(value) = args.get(index + 1) {
                    custom.subtitles = value.clone();
                }
                index += 2;
            }
            "--gpu" => {
                if let Some(value) = args.get(index + 1) {
                    gpu_mode = value.clone();
                }
                index += 2;
            }
            _ => index += 1,
        }
    }

    let Some(ffmpeg) = resolve_tool("ffmpeg") else {
        eprintln!("FFmpeg not found");
        return 1;
    };
    let mut preset = presets::resolve(&preset_id, &custom);
    if gpu_mode != "cpu" {
        let hardware = detect_hardware(&ffmpeg);
        if let Some(encoder) = pick_hardware(&preset.video_encoder, &hardware) {
            eprintln!("GPU: encoder hardware {}", encoder);
            preset.video_encoder = encoder;
        } else {
            eprintln!("GPU: nessun encoder hardware, resto su {}", preset.video_encoder);
        }
    }

    if let Some(parent) = output.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let pid_slot = Mutex::new(None);
    let cancel = AtomicBool::new(false);
    let started = std::time::Instant::now();
    let mut last_print = std::time::Instant::now();

    let result = if crate::scan::kind_of(&input) == Some("image") {
        let probe = resolve_tool("ffprobe")
            .and_then(|path| probe(&path, &input).ok())
            .unwrap_or_default();
        let args = image_args(&preset, &probe, &input, &output);
        run_ffmpeg(&ffmpeg, &args, 0.0, &pid_slot, &cancel, &mut |_| {})
    } else {
        let probe_path = match resolve_tool("ffprobe") {
            Some(path) => path,
            None => {
                eprintln!("ffprobe not found");
                return 1;
            }
        };
        let media = match probe(&probe_path, &input) {
            Ok(value) => value,
            Err(error) => {
                eprintln!("{}", error);
                return 1;
            }
        };
        if !media.has_video {
            eprintln!("The file has no video track");
            return 1;
        }
        let hardware = detect_hardware(&ffmpeg);
        let encoder = auto_encoder(&preset, &hardware);
        let args = build_video_args(&preset, &media, &encoder, &input, &output, threads);
        run_with_fallback(&ffmpeg, &args, media.duration, &pid_slot, &cancel, &mut |progress| {
            if last_print.elapsed().as_millis() >= 1000 {
                last_print = std::time::Instant::now();
                let eta = progress
                    .eta
                    .map(|value| format!("{:.0}s", value))
                    .unwrap_or_else(|| "?".to_string());
                eprintln!(
                    "{:>5.1}%  {:.2}x  ETA {}",
                    progress.progress * 100.0,
                    progress.speed,
                    eta
                );
            }
        })
    };

    match result {
        Ok(()) => {
            let source_size = std::fs::metadata(&input).map(|meta| meta.len()).unwrap_or(0);
            let output_size = std::fs::metadata(&output).map(|meta| meta.len()).unwrap_or(0);
            let saved = if source_size > 0 {
                (1.0 - output_size as f64 / source_size as f64) * 100.0
            } else {
                0.0
            };
            println!(
                "{{\"ok\":true,\"bytes\":{},\"sourceBytes\":{},\"savedPercent\":{:.1},\"seconds\":{:.1}}}",
                output_size,
                source_size,
                saved,
                started.elapsed().as_secs_f64()
            );
            0
        }
        Err(error) => {
            eprintln!("{}", error);
            1
        }
    }
}
