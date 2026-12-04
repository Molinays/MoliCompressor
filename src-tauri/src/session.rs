//! Persistenza della coda su disco.
//!
//! Se il PC si spegne o l'app viene uccisa mentre comprime, la coda salvata
//! torna disponibile al riavvio: l'app però **non** la applica da sola, la
//! propone (vedi `Pending` e `Prefs::restore_mode`) e l'utente decide se
//! riprenderla o buttarla. FFmpeg scrive sempre su un file temporaneo (vedi
//! `engine::partial_path`), quindi sul percorso finale non resta mai un video
//! a metà.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::engine;
use crate::state::{now_ms, AppState, Item};

const VERSION: u32 = 1;

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Saved {
    version: u32,
    output_dir: String,
    preset_id: String,
    saved_at: f64,
    /// Id del file che FFmpeg stava scrivendo. Se all'avvio è ancora qui, la
    /// sessione precedente è finita male.
    running_item: String,
    items: Vec<Item>,
}

/// Sessione letta dal disco ma non ancora applicata: finché l'utente non
/// sceglie, la coda dell'app resta vuota e il file di sessione non viene
/// toccato.
pub struct Pending {
    saved: Saved,
    done: usize,
    missing: usize,
    bytes: u64,
    interrupted: Option<String>,
}

/// Riepilogo mostrato nella richiesta di ripristino.
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingInfo {
    pub items: usize,
    pub done: usize,
    pub missing: usize,
    pub bytes: u64,
    pub saved_at: f64,
    /// Nome del file interrotto, che ripartirà dall'inizio.
    pub interrupted: Option<String>,
    /// Vero se l'app è stata chiusa mentre comprimeva (crash, spegnimento).
    pub crashed: bool,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recovery {
    pub items: usize,
    pub done: usize,
    pub skipped: usize,
    /// Nome del file interrotto, riaccodato dall'inizio.
    pub interrupted: Option<String>,
    pub auto_resume: bool,
}

fn file(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|directory| directory.join("session.json"))
}

fn source_exists(path: &str) -> bool {
    Path::new(path).is_file()
}

/// Il file prodotto esiste ed è leggibile? Un "done" senza file non è finito.
fn output_size(item: &Item) -> u64 {
    if item.output.is_empty() {
        return 0;
    }
    std::fs::metadata(Path::new(&item.output))
        .map(|meta| meta.len())
        .unwrap_or(0)
}

/// Salva la coda corrente. Scrittura atomica: un crash a metà scrittura non
/// deve rendere il file di sessione illeggibile.
pub fn save(app: &AppHandle) {
    let Some(path) = file(app) else {
        return;
    };
    let saved = {
        let state = app.state::<AppState>();
        // C'è una sessione in attesa di conferma: sovrascriverla con la coda
        // vuota dell'avvio cancellerebbe il lavoro di ieri.
        if state
            .pending
            .lock()
            .map(|slot| slot.is_some())
            .unwrap_or(false)
        {
            return;
        }
        let queue = state
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Saved {
            version: VERSION,
            output_dir: queue.output_dir.clone(),
            preset_id: queue.preset_id.clone(),
            saved_at: now_ms(),
            running_item: queue.running_item.clone(),
            items: queue.items.clone(),
        }
    };
    let Some(parent) = path.parent() else {
        return;
    };
    let _ = std::fs::create_dir_all(parent);
    let Ok(text) = serde_json::to_string(&saved) else {
        return;
    };
    let temporary = path.with_extension("json.tmp");
    if std::fs::write(&temporary, text).is_ok() {
        let _ = std::fs::rename(&temporary, &path);
    }
}

/// Legge la coda salvata senza toccare né il disco né lo stato dell'app.
pub fn read_pending(app: &AppHandle) -> Option<Pending> {
    let path = file(app)?;
    let text = std::fs::read_to_string(&path).ok()?;
    let saved: Saved = serde_json::from_str(crate::state::strip_bom(&text)).ok()?;
    if saved.items.is_empty() {
        // Sessione vuota: niente da proporre, si evita di riproporla per sempre.
        let _ = std::fs::remove_file(&path);
        return None;
    }

    let mut done = 0usize;
    let mut missing = 0usize;
    let mut bytes = 0u64;
    let mut interrupted: Option<String> = None;
    for item in &saved.items {
        bytes += item.src_size;
        if item.status == "running" || item.id == saved.running_item {
            interrupted = Some(item.rel.clone());
        }
        if item.status == "done" && output_size(item) > 0 {
            done += 1;
        } else if !source_exists(&item.input) {
            missing += 1;
        }
    }

    Some(Pending {
        saved,
        done,
        missing,
        bytes,
        interrupted,
    })
}

impl Pending {
    pub fn info(&self) -> PendingInfo {
        PendingInfo {
            items: self.saved.items.len(),
            done: self.done,
            missing: self.missing,
            bytes: self.bytes,
            saved_at: self.saved.saved_at,
            interrupted: self.interrupted.clone(),
            crashed: !self.saved.running_item.is_empty(),
        }
    }
}

/// Applica la sessione proposta: pulisce i file temporanei rimasti, rimette i
/// file in attesa in coda e, se serve, riparte dal file interrotto.
pub fn restore(app: &AppHandle, pending: Pending) -> Recovery {
    let Saved {
        items: saved_items,
        output_dir,
        preset_id,
        running_item,
        ..
    } = pending.saved;

    let mut items = saved_items;
    let mut interrupted: Option<String> = None;
    let mut done = 0usize;
    let mut skipped = 0usize;

    for item in items.iter_mut() {
        // Un file "in corso" è per definizione incompleto: si riparte
        // dall'inizio del video, non da metà, così l'output è sempre valido.
        if item.status == "running" || item.id == running_item {
            interrupted = Some(item.rel.clone());
            item.status = "queued".to_string();
        }

        if item.status == "done" {
            let size = output_size(item);
            if size > 0 {
                done += 1;
                item.out_size = size;
                item.saved = if item.src_size > 0 {
                    Some((1.0 - size as f64 / item.src_size as f64).max(0.0))
                } else {
                    None
                };
                item.progress = 1.0;
                item.error.clear();
            } else {
                // Il file è sparito o è vuoto: va rifatto.
                item.status = "queued".to_string();
            }
        }

        if item.status == "queued" && !source_exists(&item.input) {
            // La sorgente non c'è più (spostata o cancellata): meglio dirlo
            // subito che far fallire il worker a metà coda.
            item.status = "error".to_string();
            item.error = "Source file is missing".to_string();
            skipped += 1;
        }

        if item.status != "done" {
            item.progress = 0.0;
            item.eta = None;
            item.speed = 0.0;
            item.started_at = 0.0;
            item.finished_at = 0.0;
            item.elapsed = 0.0;
        }

        // Eventuale codifica interrotta: si cancella, si rifà da capo.
        engine::remove_partial(Path::new(&item.output));
    }

    let total = items.len();
    let recovery = Recovery {
        items: total,
        done,
        skipped,
        interrupted: interrupted.clone(),
        auto_resume: !running_item.is_empty(),
    };

    {
        let state = app.state::<AppState>();
        let mut queue = state
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        queue.items = items;
        queue.running = false;
        queue.last_emit_ms = 0;
        queue.running_item.clear();
        if !output_dir.is_empty() {
            queue.output_dir = output_dir;
        }
        if !preset_id.is_empty() {
            queue.preset_id = preset_id;
        }
    }
    if let Ok(mut slot) = app.state::<AppState>().pid.lock() {
        *slot = None;
    }

    crate::state::log(format!(
        "⟲ session restored: {} files, {} done{}{}",
        total,
        done,
        if skipped > 0 {
            format!(", {} missing", skipped)
        } else {
            String::new()
        },
        interrupted
            .as_ref()
            .map(|name| format!(", {} restarts from the beginning", name))
            .unwrap_or_default()
    ));

    // Il file di sessione ora riflette la coda ripulita (nessuna sessione in
    // attesa: `save` può scrivere).
    save(app);
    recovery
}

/// L'utente non vuole la coda di ieri: via i file temporanei e il salvataggio.
pub fn discard(app: &AppHandle, pending: Pending) {
    for item in &pending.saved.items {
        engine::remove_partial(Path::new(&item.output));
    }
    if let Some(path) = file(app) {
        let _ = std::fs::remove_file(path);
    }
    crate::state::log("⟲ previous session discarded");
    let state = app.state::<AppState>();
    let mut queue = state
        .queue
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    queue.running_item.clear();
}
