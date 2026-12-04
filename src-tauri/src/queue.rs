use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::MutexGuard;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::engine;
use crate::presets::{self, Preset};
use crate::prefs::Prefs;
use crate::scan;
use crate::session;
use crate::state::{now_ms, snapshot, AppState, Item, QueueState, Snapshot};

fn lock_queue(state: &AppState) -> MutexGuard<'_, QueueState> {
    state
        .queue
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn push_state(app: &AppHandle, force: bool) {
    let state = app.state::<AppState>();
    let payload = {
        let mut queue = lock_queue(&state);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis())
            .unwrap_or(0);
        if !force && now.saturating_sub(queue.last_emit_ms) < 120 {
            return;
        }
        queue.last_emit_ms = now;
        snapshot(&queue)
    };
    let _ = app.emit("queue:update", payload);
}

pub fn current_snapshot(app: &AppHandle) -> Snapshot {
    let state = app.state::<AppState>();
    let queue = lock_queue(&state);
    snapshot(&queue)
}

/// Avanzamento dell'importazione: la UI lo usa per l'animazione, così un
/// trascinamento da centinaia di file non sembra un blocco dell'app.
pub fn emit_import(app: &AppHandle, phase: &str, found: usize, total: usize, done: usize) {
    let _ = app.emit(
        "import:progress",
        serde_json::json!({
            "phase": phase,
            "found": found,
            "total": total,
            "done": done,
        }),
    );
}

/* ---------------------------------------------------------------- add */

fn make_item(
    found: &scan::Found,
    preset: &Preset,
    output_root: &Path,
    counter: &mut u64,
    prefs: &Prefs,
) -> Item {
    let kind = scan::kind_of(&found.source).unwrap_or("video");
    let directory = found.rel.parent().map(|parent| parent.to_path_buf()).unwrap_or_default();
    let stem = found
        .rel
        .file_stem()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let original_ext = found
        .rel
        .extension()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_default();
    let extension = if kind == "video" {
        presets::container_extension(&preset.container).to_string()
    } else {
        original_ext
    };

    // Il nome del file segue le preferenze (es. `{name}-{crf}`): cambiare
    // modello prima di aggiungere i file non richiede di svuotare la coda.
    let name = crate::prefs::output_stem(&prefs.name_template, &stem, preset);
    let mut target = output_root.join(&directory).join(format!("{}.{}", name, extension));
    if target.as_path() == found.source.as_path() {
        target = output_root
            .join(&directory)
            .join(format!("{}-compressed.{}", name, extension));
    }

    *counter += 1;
    Item {
        id: format!("{}-{}", now_ms() as u64, *counter),
        input: found.source.to_string_lossy().into_owned(),
        rel: found.rel.to_string_lossy().into_owned(),
        output: target.to_string_lossy().into_owned(),
        kind: kind.to_string(),
        status: "queued".to_string(),
        src_size: std::fs::metadata(&found.source)
            .map(|meta| meta.len())
            .unwrap_or(0),
        ..Default::default()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddResult {
    pub added: usize,
    pub skipped: usize,
    pub total: usize,
}

pub fn add(
    app: &AppHandle,
    sources: Vec<String>,
    output_dir: String,
    preset_id: String,
    custom: presets::Custom,
    prefs: Prefs,
) -> Result<AddResult, String> {
    let preset = presets::resolve(&preset_id, &custom);
    let output_root = PathBuf::from(&output_dir);
    std::fs::create_dir_all(&output_root)
        .map_err(|error| format!("Cannot create output folder: {}", error))?;

    emit_import(app, "scan", 0, 0, 0);
    let found = scan::scan_with(&sources, &output_root, &mut |count| {
        emit_import(app, "scan", count, 0, 0);
    });
    let total_found = found.len();
    emit_import(app, "scan", total_found, 0, 0);

    // Le letture di ffprobe servono per la stima del peso finale e avvengono
    // fuori dal lock: importare cento file non deve congelare la coda.
    let ffprobe = {
        let state = app.state::<AppState>();
        state.ffprobe().or_else(|| engine::resolve_tool("ffprobe"))
    };
    // Ogni file avvisa la UI: l'animazione avanza invece di sembrare ferma.
    let mut probed = 0usize;
    let mut last_emit = std::time::Instant::now();
    let prepared: Vec<(scan::Found, Option<engine::Probe>)> = found
        .into_iter()
        .map(|entry| {
            let probe = if scan::kind_of(&entry.source) == Some("video") {
                ffprobe
                    .as_ref()
                    .and_then(|path| engine::probe(path, &entry.source).ok())
            } else {
                None
            };
            probed += 1;
            if last_emit.elapsed().as_millis() >= 80 || probed == total_found {
                last_emit = std::time::Instant::now();
                emit_import(app, "probe", total_found, total_found, probed);
            }
            (entry, probe)
        })
        .collect();

    let state = app.state::<AppState>();
    let mut queue = lock_queue(&state);
    queue.output_dir = output_dir.clone();
    queue.preset_id = preset_id.clone();
    queue.name_template = prefs.name_template.clone();
    queue.overwrite = prefs.overwrite.clone();

    let known: Vec<PathBuf> = queue
        .items
        .iter()
        .map(|item| PathBuf::from(&item.input))
        .collect();

    let mut counter = queue.items.len() as u64;
    let mut added = 0usize;
    let mut skipped = 0usize;
    for (entry, probe) in prepared {
        if known.iter().any(|path| path == &entry.source) {
            skipped += 1;
            continue;
        }
        let mut item = make_item(&entry, &preset, &output_root, &mut counter, &prefs);
        if let Some(media) = &probe {
            item.width = media.width;
            item.height = media.height;
            item.fps = media.fps;
            if media.duration > 0.0 {
                item.duration = media.duration;
            }
            item.predicted = engine::estimate_bytes(
                &preset,
                media.width,
                media.height,
                media.fps,
                media.duration,
                item.src_size,
            );
        } else if item.kind == "image" {
            item.predicted = image_estimate(&preset, item.src_size);
        }
        queue.items.push(item);
        added += 1;
    }
    let total = queue.items.len();
    drop(queue);
    push_state(app, true);
    session::save(app);
    Ok(AddResult {
        added,
        skipped,
        total,
    })
}

/// Le foto non hanno una curva CRF: si stima dal peso originale e dalla
/// qualità scelta (1 = quasi originale, 12 = molto compressa).
fn image_estimate(preset: &Preset, src_size: u64) -> u64 {
    if src_size == 0 {
        return 0;
    }
    let factor = (0.22 + preset.image_quality as f64 * 0.05).clamp(0.1, 0.95);
    (src_size as f64 * factor) as u64
}

/// Ricalcola la stima su tutta la coda quando cambiano preset o override.
pub fn estimate_plan(app: &AppHandle, preset_id: String, custom: presets::Custom) {
    let preset = presets::resolve(&preset_id, &custom);
    {
        let state = app.state::<AppState>();
        let mut queue = lock_queue(&state);
        for item in queue.items.iter_mut() {
            // Sui file avviati item.fps è già quello dell'encoder, non della
            // sorgente: la stima resterebbe sbagliata.
            if item.status == "done" || item.status == "running" {
                continue;
            }
            if item.kind == "image" {
                item.predicted = image_estimate(&preset, item.src_size);
            } else if item.duration > 0.0 && item.height > 0 {
                item.predicted = engine::estimate_bytes(
                    &preset,
                    item.width,
                    item.height,
                    item.fps,
                    item.duration,
                    item.src_size,
                );
            }
        }
    }
    push_state(app, true);
}

/* ---------------------------------------------------------------- inspect */

pub fn remove(app: &AppHandle, id: &str) -> bool {
    let state = app.state::<AppState>();
    let mut queue = lock_queue(&state);
    if queue.running {
        return false;
    }
    let before = queue.items.len();
    queue.items.retain(|item| item.id != id);
    let removed = queue.items.len() != before;
    drop(queue);
    if removed {
        push_state(app, true);
        session::save(app);
    }
    removed
}

pub fn clear(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    let mut queue = lock_queue(&state);
    if queue.running {
        return false;
    }
    queue.items.clear();
    drop(queue);
    push_state(app, true);
    session::save(app);
    true
}

pub fn clear_finished(app: &AppHandle) {
    let state = app.state::<AppState>();
    {
        let mut queue = lock_queue(&state);
        if queue.running {
            return;
        }
        queue
            .items
            .retain(|item| item.status == "queued" || item.status == "running");
    }
    push_state(app, true);
    session::save(app);
}

pub fn retry(app: &AppHandle, id: &str) -> bool {
    let state = app.state::<AppState>();
    {
        let mut queue = lock_queue(&state);
        let Some(item) = queue.items.iter_mut().find(|item| item.id == id) else {
            return false;
        };
        if item.status == "running" {
            return false;
        }
        item.status = "queued".to_string();
        item.progress = 0.0;
        item.error.clear();
        item.out_size = 0;
        item.saved = None;
        item.eta = None;
        item.speed = 0.0;
        item.started_at = 0.0;
        item.finished_at = 0.0;
    }
    push_state(app, true);
    session::save(app);
    true
}

pub fn retry_failed(app: &AppHandle) -> usize {
    let state = app.state::<AppState>();
    let mut count = 0usize;
    {
        let mut queue = lock_queue(&state);
        for item in queue.items.iter_mut() {
            if item.status != "error" && item.status != "canceled" {
                continue;
            }
            item.status = "queued".to_string();
            item.progress = 0.0;
            item.error.clear();
            item.out_size = 0;
            item.saved = None;
            item.eta = None;
            item.speed = 0.0;
            count += 1;
        }
    }
    if count > 0 {
        push_state(app, true);
        session::save(app);
    }
    count
}

/* ---------------------------------------------------------------- run */

pub fn threads_for(cpu_mode: &str) -> u32 {
    let cores = std::thread::available_parallelism()
        .map(|value| value.get())
        .unwrap_or(4) as u32;
    match cpu_mode {
        "max" => 0,
        _ => cores.saturating_sub(2).max(2),
    }
}

pub fn start(
    app: AppHandle,
    preset_id: String,
    output_dir: String,
    cpu_mode: String,
    gpu_mode: String,
    custom: presets::Custom,
    prefs: Prefs,
) -> Result<(), String> {
    // Preset + override scelti ora: le impostazioni si applicano all'avvio,
    // come in HandBrake, anche ai file già in coda.
    let mut preset = presets::resolve(&preset_id, &custom);
    {
        let state = app.state::<AppState>();
        // GPU al massimo: l'encoder hardware ha la precedenza su quello del
        // preset, della stessa famiglia (HEVC resta HEVC, H.264 resta H.264).
        if gpu_mode != "cpu" {
            let mut hardware = state
                .hardware
                .lock()
                .map(|list| list.clone())
                .unwrap_or_default();
            // Se la scansione hardware non è ancora finita (o è stata saltata),
            // la facciamo ora: la GPU resta prioritaria anche al primo avvio.
            if hardware.is_empty() {
                if let Some(ffmpeg) = state.ffmpeg() {
                    hardware = engine::detect_hardware(&ffmpeg);
                    if let Ok(mut slot) = state.hardware.lock() {
                        *slot = hardware.clone();
                    }
                }
            }
            if let Some(encoder) = engine::pick_hardware(&preset.video_encoder, &hardware) {
                preset.video_encoder = encoder;
            }
        }
        let mut queue = lock_queue(&state);
        if queue.running {
            return Err("A compression is already running".to_string());
        }
        if !queue.items.iter().any(|item| item.status == "queued") {
            return Err("No files in the queue".to_string());
        }
        let extension = presets::container_extension(&preset.container);
        queue.name_template = prefs.name_template.clone();
        queue.overwrite = prefs.overwrite.clone();
        for item in queue.items.iter_mut() {
            if item.status != "queued" {
                continue;
            }
            // La cartella resta quella dell'importazione (sottocartelle
            // comprese), cambia solo il nome secondo il modello scelto: così
            // cambiare modello vale anche per i file già in coda.
            let directory = Path::new(&item.output)
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .map(|parent| parent.to_path_buf())
                .unwrap_or_else(|| PathBuf::from(&output_dir));
            let stem = Path::new(&item.input)
                .file_stem()
                .map(|value| value.to_string_lossy().into_owned())
                .unwrap_or_else(|| "file".to_string());
            let name = crate::prefs::output_stem(&prefs.name_template, &stem, &preset);
            let item_extension = if item.kind == "video" {
                extension.to_string()
            } else {
                Path::new(&item.output)
                    .extension()
                    .map(|value| value.to_string_lossy().into_owned())
                    .unwrap_or_default()
            };
            let mut target = crate::prefs::output_path(&directory, &name, &item_extension);
            if target.as_path() == Path::new(&item.input) {
                target = crate::prefs::output_path(&directory, &format!("{}-compressed", name), &item_extension);
            }
            item.output = target.to_string_lossy().into_owned();
        }
        queue.running = true;
        queue.output_dir = output_dir.clone();
        queue.preset_id = preset_id.clone();
    }
    let _ = std::fs::create_dir_all(&output_dir);
    {
        let state = app.state::<AppState>();
        state.cancel.store(false, Ordering::SeqCst);
        state.stop_all.store(false, Ordering::SeqCst);
    }
    let threads = threads_for(&cpu_mode);
    push_state(&app, true);

    session::save(&app);
    let handle = app.clone();
    std::thread::spawn(move || run_worker(handle, preset, threads));
    Ok(())
}

/// Ferma tutta la coda: il file in corso viene ucciso e il worker esce.
pub fn cancel(app: &AppHandle) {
    let state = app.state::<AppState>();
    state.stop_all.store(true, Ordering::SeqCst);
    state.cancel.store(true, Ordering::SeqCst);
    let pid = state.pid.lock().ok().and_then(|slot| *slot);
    if let Some(pid) = pid {
        engine::kill_pid(pid);
    }
    push_state(app, true);
    session::save(app);
}

/// Annulla un singolo file: se è in corso lo interrompe e la coda passa al
/// successivo, se è in attesa lo marca come annullato.
pub fn cancel_item(app: &AppHandle, id: &str) -> bool {
    let state = app.state::<AppState>();
    let status = {
        let queue = lock_queue(&state);
        match queue.items.iter().find(|item| item.id == id) {
            Some(item) => item.status.clone(),
            None => return false,
        }
    };

    match status.as_str() {
        "running" => {
            state.cancel.store(true, Ordering::SeqCst);
            let pid = state.pid.lock().ok().and_then(|slot| *slot);
            if let Some(pid) = pid {
                engine::kill_pid(pid);
            }
            push_state(app, true);
            true
        }
        "queued" => {
            {
                let mut queue = lock_queue(&state);
                if let Some(item) = queue.items.iter_mut().find(|item| item.id == id) {
                    item.status = "canceled".to_string();
                    item.progress = 0.0;
                    item.eta = None;
                }
            }
            push_state(app, true);
            session::save(app);
            true
        }
        _ => false,
    }
}

fn run_worker(app: AppHandle, preset: Preset, threads: u32) {
    loop {
        let next_id = {
            let state = app.state::<AppState>();
            let mut queue = lock_queue(&state);
            match queue.items.iter().position(|item| item.status == "queued") {
                Some(index) => {
                    let item = &mut queue.items[index];
                    item.status = "running".to_string();
                    item.started_at = now_ms();
                    item.progress = 0.0;
                    item.eta = None;
                    item.speed = 0.0;
                    item.error.clear();
                    let id = item.id.clone();
                    queue.running_item = id.clone();
                    Some(id)
                }
                None => None,
            }
        };
        let Some(id) = next_id else {
            break;
        };
        {
            // L'eventuale "annulla singolo" del file precedente non deve
            // fermare anche questo.
            let state = app.state::<AppState>();
            state.cancel.store(false, Ordering::SeqCst);
        }
        push_state(&app, true);
        // Il file in corso è scritto anche su disco: se il PC si spegne qui,
        // al prossimo avvio si sa esattamente da quale video ripartire.
        session::save(&app);

        let result = process_item(&app, &id, &preset, threads);
        let cancelled = app
            .state::<AppState>()
            .cancel
            .load(Ordering::SeqCst);
        let stop_all = app
            .state::<AppState>()
            .stop_all
            .load(Ordering::SeqCst);

        {
            let state = app.state::<AppState>();
            let mut queue = lock_queue(&state);
            if let Some(item) = queue.items.iter_mut().find(|item| item.id == id) {
                item.finished_at = now_ms();
                item.speed = 0.0;
                match result {
                    Ok(()) => {
                        item.status = "done".to_string();
                        item.progress = 1.0;
                        item.eta = Some(0.0);
                    }
                    Err(error) => {
                        if cancelled || error == "cancelled" {
                            item.status = "canceled".to_string();
                            item.progress = 0.0;
                        } else {
                            item.status = "error".to_string();
                            item.error = error;
                        }
                        item.eta = None;
                    }
                }
            }
            queue.running_item.clear();
        }
        push_state(&app, true);
        session::save(&app);

        // Solo "Cancel all" chiude il ciclo: annullare un file passa al next.
        if stop_all {
            break;
        }
    }

    {
        let state = app.state::<AppState>();
        state.cancel.store(false, Ordering::SeqCst);
        state.stop_all.store(false, Ordering::SeqCst);
        let mut queue = lock_queue(&state);
        queue.running = false;
        queue.running_item.clear();
    }
    push_state(&app, true);
    session::save(&app);
}

fn update_progress(app: &AppHandle, id: &str, progress: engine::Progress) {
    {
        let state = app.state::<AppState>();
        let mut queue = lock_queue(&state);
        if let Some(item) = queue.items.iter_mut().find(|item| item.id == id) {
            item.progress = item.progress.max(progress.progress);
            item.eta = progress.eta;
            item.speed = progress.speed;
            item.fps = progress.fps;
            let now = now_ms();
            item.elapsed = ((now - item.started_at) / 1000.0).max(0.0);
        }
    }
    push_state(app, false);
}

fn process_item(
    app: &AppHandle,
    id: &str,
    preset: &Preset,
    threads: u32,
) -> Result<(), String> {
    let state = app.state::<AppState>();
    let (input, output, kind, overwrite) = {
        let queue = lock_queue(&state);
        let item = queue
            .items
            .iter()
            .find(|item| item.id == id)
            .ok_or_else(|| "File not found in the queue".to_string())?;
        (
            PathBuf::from(&item.input),
            PathBuf::from(&item.output),
            item.kind.clone(),
            queue.overwrite.clone(),
        )
    };

    let ffmpeg = state
        .ffmpeg()
        .or_else(|| engine::resolve_tool("ffmpeg"))
        .ok_or_else(|| "FFmpeg not found: install it from Info → Dependencies".to_string())?;

    crate::state::log(format!("── {} ──", input.file_name().and_then(|name| name.to_str()).unwrap_or("?")));

    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }

    // FFmpeg scrive su un file temporaneo nella stessa cartella: se il PC si
    // spegne a metà, sul percorso finale non c'è mai un video corrotto.
    let temporary = engine::partial_path(&output);
    let _ = std::fs::remove_file(&temporary);

    let encoded = if kind == "image" {
        let probe = state
            .ffprobe()
            .and_then(|path| engine::probe(&path, &input).ok())
            .unwrap_or_default();
        let args = engine::image_args(preset, &probe, &input, &temporary);
        let mut on_progress = |progress: engine::Progress| update_progress(app, id, progress);
        engine::run_ffmpeg(
            &ffmpeg,
            &args,
            0.0,
            &state.pid,
            &state.cancel,
            &mut on_progress,
        )
    } else {
        let ffprobe = state
            .ffprobe()
            .or_else(|| engine::resolve_tool("ffprobe"))
            .ok_or_else(|| "ffprobe not found: install it from Info → Dependencies".to_string())?;
        let media = engine::probe(&ffprobe, &input)?;
        if !media.has_video {
            return Err("The file has no video track".to_string());
        }
        {
            let mut queue = lock_queue(&state);
            if let Some(item) = queue.items.iter_mut().find(|item| item.id == id) {
                item.duration = media.duration;
            }
        }

        let encoder = engine::auto_encoder(preset, &state.hardware_list());
        let args = engine::build_video_args(
            preset,
            &media,
            &encoder,
            &input,
            &temporary,
            threads,
        );
        let mut on_progress = |progress: engine::Progress| update_progress(app, id, progress);
        engine::run_with_fallback(
            &ffmpeg,
            &args,
            media.duration,
            &state.pid,
            &state.cancel,
            &mut on_progress,
        )
    };

    if let Err(error) = encoded {
        // Nessun file a metà deve restare sul disco.
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }

    let (final_output, size) = match finish_output(&temporary, &output, &overwrite) {
        Ok(result) => result,
        Err(error) => {
            let _ = std::fs::remove_file(&temporary);
            return Err(error);
        }
    };
    crate::state::log(format!(
        "→ {} ({})",
        final_output
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("?"),
        size
    ));
    {
        let mut queue = lock_queue(&state);
        if let Some(item) = queue.items.iter_mut().find(|item| item.id == id) {
            item.output = final_output.to_string_lossy().into_owned();
            item.out_size = size;
            item.saved = if item.src_size > 0 {
                Some((1.0 - size as f64 / item.src_size as f64).max(0.0))
            } else {
                None
            };
        }
    }
    Ok(())
}

impl AppState {
    fn hardware_list(&self) -> Vec<String> {
        self.hardware
            .lock()
            .map(|list| list.clone())
            .unwrap_or_default()
    }
}

/// Sposta il file temporaneo sul nome definitivo solo a codifica conclusa:
/// il percorso finale contiene sempre un file completo e leggibile.
/// Con la preferenza "keep" un file già presente non viene mai distrutto: si
/// produce `nome (2).ext`.
fn finish_output(temporary: &Path, output: &Path, overwrite: &str) -> Result<(PathBuf, u64), String> {
    let size = std::fs::metadata(temporary)
        .map(|meta| meta.len())
        .map_err(|error| format!("Compressed file not found: {}", error))?;
    if size == 0 {
        return Err("FFmpeg produced an empty file".to_string());
    }
    let mut target = output.to_path_buf();
    if target.exists() {
        if overwrite == "keep" {
            target = unique_path(output);
        } else {
            // Su Windows il rename non sovrascrive: il file vecchio va tolto prima.
            let _ = std::fs::remove_file(&target);
        }
    }
    std::fs::rename(temporary, &target).map_err(|error| {
        format!(
            "Cannot move the compressed file to {}: {}",
            target.display(),
            error
        )
    })?;
    Ok((target, size))
}

/// Primo nome libero nella stessa cartella: `clip (2).mkv`, `clip (3).mkv`…
fn unique_path(output: &Path) -> PathBuf {
    let stem = output
        .file_stem()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let extension = output
        .extension()
        .map(|value| value.to_string_lossy().into_owned());
    let directory = output.parent().map(|parent| parent.to_path_buf()).unwrap_or_default();
    for index in 2..10_000u32 {
        let name = match &extension {
            Some(extension) => format!("{} ({}).{}", stem, index, extension),
            None => format!("{} ({})", stem, index),
        };
        let candidate = directory.join(name);
        if !candidate.exists() {
            return candidate;
        }
    }
    output.to_path_buf()
}
