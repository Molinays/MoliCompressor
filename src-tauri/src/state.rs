use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::engine;

#[derive(Default, Clone)]
pub struct Tools {
    pub ffmpeg: Option<PathBuf>,
    pub ffprobe: Option<PathBuf>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Item {
    pub id: String,
    pub input: String,
    pub rel: String,
    pub output: String,
    pub kind: String,
    pub status: String,
    pub progress: f64,
    pub eta: Option<f64>,
    pub speed: f64,
    pub fps: f64,
    pub src_size: u64,
    pub out_size: u64,
    /// Stima del peso finale per il preset attuale.
    pub predicted: u64,
    pub width: u32,
    pub height: u32,
    pub saved: Option<f64>,
    pub duration: f64,
    pub error: String,
    pub note: String,
    pub started_at: f64,
    pub finished_at: f64,
    pub elapsed: f64,
}

#[derive(Default)]
pub struct QueueState {
    pub items: Vec<Item>,
    pub running: bool,
    pub last_emit_ms: u128,
    /// Cartella di destinazione e preset dell'ultima sessione: servono per
    /// riaprire la coda esattamente com'era dopo un riavvio.
    pub output_dir: String,
    pub preset_id: String,
    /// Id del file che FFmpeg sta scrivendo in questo momento (vuoto = nessuno).
    pub running_item: String,
    /// Modello del nome di uscita e politica di sovrascrittura in vigore per
    /// questa coda: il worker li usa per nominare e salvare i file.
    pub name_template: String,
    pub overwrite: String,
}

pub struct AppState {
    pub tools: Mutex<Tools>,
    pub queue: Mutex<QueueState>,
    /// Interrompe il file in corso (annullamento singolo o totale).
    pub cancel: AtomicBool,
    /// Vero quando l'utente ferma tutta la coda: il worker esce dal ciclo.
    pub stop_all: AtomicBool,
    pub pid: Mutex<Option<u32>>,
    pub hardware: Mutex<Vec<String>>,
    /// Sessione trovata su disco all'avvio: resta qui finché l'utente non
    /// sceglie se riprenderla o buttarla.
    pub pending: Mutex<Option<crate::session::Pending>>,
}

impl AppState {
    pub fn new(tools: Tools) -> Self {
        Self {
            tools: Mutex::new(tools),
            queue: Mutex::new(QueueState::default()),
            cancel: AtomicBool::new(false),
            stop_all: AtomicBool::new(false),
            pid: Mutex::new(None),
            hardware: Mutex::new(Vec::new()),
            pending: Mutex::new(None),
        }
    }

    pub fn ffmpeg(&self) -> Option<PathBuf> {
        self.tools
            .lock()
            .map(|tools| tools.ffmpeg.clone())
            .unwrap_or_default()
    }

    pub fn ffprobe(&self) -> Option<PathBuf> {
        self.tools
            .lock()
            .map(|tools| tools.ffprobe.clone())
            .unwrap_or_default()
    }

    /// Rilegge i percorsi degli eseguibili: serve dopo che Tauri ha reso nota
    /// la cartella delle risorse del pacchetto (AppImage, .deb, installer).
    pub fn refresh_tools(&self) {
        let mut tools = self
            .tools
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        tools.ffmpeg = engine::resolve_tool("ffmpeg");
        tools.ffprobe = engine::resolve_tool("ffprobe");
    }
}

/* ---------------------------------------------------------------- logs */

/// Log della sessione per la console della UI: l'ultimo pezzo di output di
/// FFmpeg resta consultabile anche dopo la fine del file.
const LOG_LIMIT: usize = 4000;

fn log_buffer() -> &'static Mutex<VecDeque<String>> {
    static BUFFER: OnceLock<Mutex<VecDeque<String>>> = OnceLock::new();
    BUFFER.get_or_init(|| Mutex::new(VecDeque::new()))
}

pub fn log(line: impl Into<String>) {
    let text = line.into();
    if let Ok(mut buffer) = log_buffer().lock() {
        buffer.push_back(text);
        while buffer.len() > LOG_LIMIT {
            buffer.pop_front();
        }
    }
}

pub fn logs() -> Vec<String> {
    log_buffer()
        .lock()
        .map(|buffer| buffer.iter().cloned().collect())
        .unwrap_or_default()
}

pub fn clear_logs() {
    if let Ok(mut buffer) = log_buffer().lock() {
        buffer.clear();
    }
}

/// Un JSON riscritto con Notepad su Windows inizia con un BOM: senza toglierlo
/// la coda non verrebbe ripresa e le impostazioni tornerebbero ai valori di
/// default, senza nessun errore visibile.
pub fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

pub fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as f64)
        .unwrap_or(0.0)
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub total: usize,
    pub queued: usize,
    pub running: usize,
    pub done: usize,
    pub error: usize,
    pub canceled: usize,
    pub src_bytes: u64,
    pub out_bytes: u64,
    pub done_src_bytes: u64,
    pub done_out_bytes: u64,
    pub predicted_bytes: u64,
    pub saved_bytes: u64,
    pub saved_percent: f64,
    pub progress: f64,
    pub eta_seconds: Option<f64>,
    pub elapsed_seconds: f64,
    pub finished: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub running: bool,
    pub items: Vec<Item>,
    pub summary: Summary,
}

/// Tempo rimanente della coda: quello reale del file in corso più la stima dei
/// file in attesa, proporzionale al loro peso rispetto a quello in corso.
fn estimate_eta(items: &[Item]) -> Option<f64> {
    let active = items.iter().find(|item| item.status == "running");
    let mut total = 0.0f64;
    let mut active_wall = 0.0f64;

    if let Some(active_item) = active {
        let remaining = active_item.eta.unwrap_or(0.0).max(0.0);
        active_wall = active_item.elapsed + remaining;
        total += remaining;
    }

    if active.is_some() && active_wall > 0.0 {
        for item in items.iter().filter(|item| item.status == "queued") {
            let active_size = active.map(|entry| entry.src_size).unwrap_or(0);
            if active_size > 0 {
                total += active_wall * (item.src_size as f64 / active_size as f64);
            }
        }
    }

    if total > 0.0 {
        Some(total)
    } else {
        None
    }
}

pub fn snapshot(queue: &QueueState) -> Snapshot {
    let now = now_ms();
    let mut items = queue.items.clone();
    for item in items.iter_mut() {
        item.elapsed = if item.started_at > 0.0 {
            let end = if item.finished_at > 0.0 {
                item.finished_at
            } else {
                now
            };
            ((end - item.started_at) / 1000.0).max(0.0)
        } else {
            0.0
        };
    }

    let mut summary = Summary {
        total: items.len(),
        queued: 0,
        running: 0,
        done: 0,
        error: 0,
        canceled: 0,
        src_bytes: 0,
        out_bytes: 0,
        done_src_bytes: 0,
        done_out_bytes: 0,
        predicted_bytes: 0,
        saved_bytes: 0,
        saved_percent: 0.0,
        progress: 0.0,
        eta_seconds: None,
        elapsed_seconds: 0.0,
        finished: false,
    };

    let mut weighted = 0.0f64;
    let mut weight = 0.0f64;

    for item in &items {
        summary.src_bytes += item.src_size;
        match item.status.as_str() {
            "done" => {
                summary.done += 1;
                summary.done_src_bytes += item.src_size;
                summary.done_out_bytes += item.out_size;
                summary.elapsed_seconds += item.elapsed;
            }
            "running" => {
                summary.running += 1;
                summary.elapsed_seconds += item.elapsed;
                summary.predicted_bytes += item.predicted;
            }
            "error" => summary.error += 1,
            "canceled" => summary.canceled += 1,
            _ => {
                summary.queued += 1;
                summary.predicted_bytes += item.predicted;
            }
        }
        let item_weight = if item.src_size > 0 {
            item.src_size as f64
        } else {
            1.0
        };
        weight += item_weight;
        weighted += item_weight
            * if item.status == "done" {
                1.0
            } else {
                item.progress.clamp(0.0, 1.0)
            };
    }

    summary.saved_bytes = summary
        .done_src_bytes
        .saturating_sub(summary.done_out_bytes);
    summary.saved_percent = if summary.done_src_bytes > 0 {
        summary.saved_bytes as f64 / summary.done_src_bytes as f64
    } else {
        0.0
    };
    summary.progress = if weight > 0.0 {
        (weighted / weight).clamp(0.0, 1.0)
    } else {
        0.0
    };
    summary.eta_seconds = estimate_eta(&items);
    summary.finished =
        !queue.running && summary.queued == 0 && summary.running == 0;
    summary.out_bytes = summary.done_out_bytes;

    Snapshot {
        running: queue.running,
        items,
        summary,
    }
}
