use serde::{Deserialize, Serialize};

/// Parametri x265 che tengono il dettaglio dove il CRF alto lo cancellerebbe.
/// Sono la differenza fra "max compression" e un video pieno di blocchi.
pub const X265_TUNING: &str = "aq-mode=3:aq-strength=1.05:psy-rd=2.0:psy-rdoq=1.0:rdoq-level=2:rc-lookahead=40:bframes=8:ref=5:limit-sao=1:strong-intra-smoothing=0:deblock=0,0";
pub const X264_TUNING: &str = "aq-mode=3:psy-rd=1.0:deblock=-1,-1";

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub badge: String,
    pub description: String,
    pub container: String,
    pub video_encoder: String,
    pub quality: u32,
    /// Preset di velocità dell'encoder (slow, slower, p5 per NVENC…).
    pub speed: String,
    pub resolution: String,
    pub fps: String,
    pub audio_codec: String,
    pub audio_bitrate: u32,
    pub audio_channels: String,
    pub audio_sample_rate: u32,
    /// "first" = solo la traccia principale, "all" = tutte, "merge" = mix in
    /// un'unica traccia, "custom" = solo gli ordinali in `audio_selection`.
    pub audio_tracks: String,
    /// Ordinali delle tracce audio (1 = prima traccia), es. "1,3".
    pub audio_selection: String,
    /// "auto" (MKV tiene, MP4 no), "keep", "none".
    pub subtitles: String,
    /// "keep" = conserva i metadati, "strip" = li rimuove.
    pub metadata: String,
    /// "on" = faststart per MP4, "off" = lascia l'ordine dei pacchetti.
    pub faststart: String,
    pub deinterlace: String,
    pub denoise: String,
    /// Intervallo keyframe in frame (0 = automatico).
    pub keyint: u32,
    /// Tetto di bitrate in kbps (0 = nessun tetto).
    pub maxrate: u32,
    pub custom: String,
    pub image_quality: u32,
    pub image_max_edge: u32,
}

/// Override dell'utente: ogni campo vuoto o 0 significa "usa il preset".
/// Così l'utente può cambiare solo ciò che gli interessa, come in HandBrake.
#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Custom {
    pub container: String,
    pub video_encoder: String,
    pub quality: u32,
    pub speed: String,
    pub resolution: String,
    pub fps: String,
    pub audio_codec: String,
    pub audio_bitrate: u32,
    pub audio_channels: String,
    pub audio_tracks: String,
    pub audio_selection: String,
    pub audio_sample_rate: u32,
    pub subtitles: String,
    pub metadata: String,
    pub faststart: String,
    pub deinterlace: String,
    pub denoise: String,
    pub keyint: u32,
    pub maxrate: u32,
    pub image_quality: u32,
    pub image_max_edge: u32,
    /// Parametri extra dell'encoder, accodati al tuning del preset.
    pub params: String,
}

fn preset(
    id: &str,
    name: &str,
    badge: &str,
    description: &str,
    container: &str,
    encoder: &str,
    quality: u32,
    speed: &str,
    resolution: &str,
    fps: &str,
    audio_codec: &str,
    audio_bitrate: u32,
    audio_channels: &str,
    audio_tracks: &str,
    custom: &str,
    image_quality: u32,
    image_max_edge: u32,
) -> Preset {
    Preset {
        id: id.to_string(),
        name: name.to_string(),
        badge: badge.to_string(),
        description: description.to_string(),
        container: container.to_string(),
        video_encoder: encoder.to_string(),
        quality,
        speed: speed.to_string(),
        resolution: resolution.to_string(),
        fps: fps.to_string(),
        audio_codec: audio_codec.to_string(),
        audio_bitrate,
        audio_channels: audio_channels.to_string(),
        audio_sample_rate: 48000,
        audio_tracks: audio_tracks.to_string(),
        audio_selection: String::new(),
        subtitles: "auto".to_string(),
        metadata: "keep".to_string(),
        faststart: "on".to_string(),
        deinterlace: "off".to_string(),
        denoise: "off".to_string(),
        keyint: 0,
        maxrate: 0,
        custom: custom.to_string(),
        image_quality,
        image_max_edge,
    }
}

pub fn all() -> Vec<Preset> {
    vec![
        preset(
            "max",
            "Max Compression",
            "HEVC · CRF 28",
            "Aggressive reduction (up to -80%): HEVC 1080p with psychovisual tuning and full stereo audio. Built for the web and small drives.",
            "mp4",
            "libx265",
            28,
            "slower",
            "1080p",
            "source",
            "aac",
            128,
            "stereo",
            "first",
            X265_TUNING,
            4,
            2560,
        ),
        preset(
            "extreme",
            "Extreme",
            "HEVC · CRF 32",
            "For upload archives: tiny files, 900p at 30 fps, optimized 96k audio.",
            "mp4",
            "libx265",
            32,
            "slower",
            "900p",
            "30",
            "aac",
            96,
            "stereo",
            "first",
            X265_TUNING,
            7,
            1920,
        ),
        preset(
            "tiny",
            "Tiny 480p",
            "HEVC · CRF 30",
            "Smallest usable copy: 480p, mono 64k audio. For previews, sharing and long archives.",
            "mp4",
            "libx265",
            30,
            "slower",
            "480p",
            "30",
            "aac",
            64,
            "mono",
            "first",
            X265_TUNING,
            8,
            1280,
        ),
        preset(
            "web720",
            "Web 720p",
            "HEVC · CRF 26",
            "Light files that still look sharp in a browser: 720p, 96k stereo audio.",
            "mp4",
            "libx265",
            26,
            "slow",
            "720p",
            "source",
            "aac",
            96,
            "stereo",
            "first",
            X265_TUNING,
            5,
            1920,
        ),
        preset(
            "balanced",
            "Balanced",
            "HEVC · CRF 24",
            "Best trade-off: files roughly halved with near-original quality.",
            "mp4",
            "libx265",
            24,
            "slow",
            "source",
            "source",
            "aac",
            160,
            "source",
            "all",
            X265_TUNING,
            3,
            3840,
        ),
        preset(
            "quality",
            "High Quality",
            "HEVC · CRF 20",
            "Near-transparent masters: keeps every audio track and the subtitles in MKV.",
            "mkv",
            "libx265",
            20,
            "slow",
            "source",
            "source",
            "aac",
            192,
            "source",
            "all",
            X265_TUNING,
            2,
            3840,
        ),
        preset(
            "master4k",
            "Master 4K",
            "HEVC · CRF 16",
            "Archive master: full resolution, all audio tracks and subtitles, MKV container.",
            "mkv",
            "libx265",
            16,
            "slower",
            "source",
            "source",
            "aac",
            256,
            "source",
            "all",
            X265_TUNING,
            1,
            7680,
        ),
        preset(
            "social",
            "Social 1080p",
            "H.264 · CRF 23",
            "Maximum compatibility (WhatsApp, Instagram, TVs): H.264 1080p, AAC 128k audio.",
            "mp4",
            "libx264",
            23,
            "slow",
            "1080p",
            "30",
            "aac",
            128,
            "stereo",
            "first",
            X264_TUNING,
            4,
            1920,
        ),
        preset(
            "chat",
            "Chat & Discord",
            "H.264 · CRF 28",
            "Plays anywhere and stays small: H.264 720p at 30 fps, mono audio.",
            "mp4",
            "libx264",
            28,
            "slow",
            "720p",
            "30",
            "aac",
            64,
            "mono",
            "first",
            X264_TUNING,
            7,
            1280,
        ),
        preset(
            "gaming",
            "Gaming 60",
            "HEVC · CRF 25",
            "High motion at 60 fps: smooth playback without huge files.",
            "mp4",
            "libx265",
            25,
            "slow",
            "1080p",
            "60",
            "aac",
            160,
            "stereo",
            "first",
            X265_TUNING,
            4,
            2560,
        ),
        preset(
            "gpu",
            "Fast GPU",
            "NVENC / QSV / AMF",
            "Fastest option on the GPU: larger files than Max, but done in seconds.",
            "mp4",
            "auto-hardware",
            26,
            "p5",
            "1080p",
            "source",
            "aac",
            128,
            "stereo",
            "first",
            "",
            4,
            2560,
        ),
    ]
}

pub const DEFAULT_PRESET: &str = "max";

pub fn by_id(id: &str) -> Preset {
    let list = all();
    if let Some(found) = list.iter().find(|preset| preset.id == id) {
        return found.clone();
    }
    list.into_iter().next().expect("preset catalog is never empty")
}

fn encoder_family(encoder: &str) -> &'static str {
    if encoder.contains("265") || encoder.contains("hevc") {
        "x265"
    } else if encoder.contains("264") || encoder.contains("h264") {
        "x264"
    } else if encoder.contains("vp9") {
        "vp9"
    } else if encoder.contains("av1") {
        "av1"
    } else {
        "auto"
    }
}

/// Preset + override dell'utente = impostazioni effettive di codifica.
pub fn resolve(id: &str, custom: &Custom) -> Preset {
    let base = by_id(id);
    let mut chosen = base.clone();

    if !custom.container.is_empty() {
        chosen.container = custom.container.clone();
    }
    if !custom.video_encoder.is_empty() {
        // Cambiando famiglia di encoder il tuning del preset non è più valido
        // (i parametri x265 non esistono in x264 e FFmpeg rifiuterebbe il file).
        if encoder_family(&custom.video_encoder) != encoder_family(&base.video_encoder) {
            chosen.custom = match encoder_family(&custom.video_encoder) {
                "x265" => X265_TUNING.to_string(),
                "x264" => X264_TUNING.to_string(),
                _ => String::new(),
            };
        }
        chosen.video_encoder = custom.video_encoder.clone();
    }
    if custom.quality > 0 {
        chosen.quality = custom.quality;
    }
    if !custom.speed.is_empty() {
        chosen.speed = custom.speed.clone();
    }
    if !custom.resolution.is_empty() {
        chosen.resolution = custom.resolution.clone();
    }
    if !custom.fps.is_empty() {
        chosen.fps = custom.fps.clone();
    }
    if !custom.audio_codec.is_empty() {
        chosen.audio_codec = custom.audio_codec.clone();
    }
    if custom.audio_bitrate > 0 {
        chosen.audio_bitrate = custom.audio_bitrate;
    }
    if !custom.audio_channels.is_empty() {
        chosen.audio_channels = custom.audio_channels.clone();
    }
    if !custom.audio_tracks.is_empty() {
        chosen.audio_tracks = custom.audio_tracks.clone();
    }
    if !custom.audio_selection.trim().is_empty() {
        chosen.audio_selection = custom.audio_selection.trim().to_string();
    }
    if custom.audio_sample_rate > 0 {
        chosen.audio_sample_rate = custom.audio_sample_rate;
    }
    if !custom.subtitles.is_empty() {
        chosen.subtitles = custom.subtitles.clone();
    }
    if !custom.metadata.is_empty() {
        chosen.metadata = custom.metadata.clone();
    }
    if !custom.faststart.is_empty() {
        chosen.faststart = custom.faststart.clone();
    }
    if !custom.deinterlace.is_empty() {
        chosen.deinterlace = custom.deinterlace.clone();
    }
    if !custom.denoise.is_empty() {
        chosen.denoise = custom.denoise.clone();
    }
    if custom.keyint > 0 {
        chosen.keyint = custom.keyint;
    }
    if custom.maxrate > 0 {
        chosen.maxrate = custom.maxrate;
    }
    if custom.image_quality > 0 {
        chosen.image_quality = custom.image_quality;
    }
    if custom.image_max_edge > 0 {
        chosen.image_max_edge = custom.image_max_edge;
    }

    let extra = custom.params.trim();
    if !extra.is_empty() {
        if chosen.custom.is_empty() {
            chosen.custom = extra.to_string();
        } else {
            chosen.custom = format!("{}:{}", chosen.custom, extra);
        }
    }

    // WebM senza VP9/AV1 non esiste: se l'utente sceglie WebM con un encoder
    // software H.26x, si passa a VP9 per non produrre un file illeggibile.
    if chosen.container == "webm" && (chosen.video_encoder == "libx265" || chosen.video_encoder == "libx264")
    {
        chosen.video_encoder = "libvpx-vp9".to_string();
    }

    chosen
}

pub fn container_extension(container: &str) -> &'static str {
    match container {
        "mkv" => "mkv",
        "webm" => "webm",
        "mov" => "mov",
        _ => "mp4",
    }
}
