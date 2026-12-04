#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod deps;
mod engine;
mod presets;
mod prefs;
mod queue;
mod scan;
mod session;
mod state;

use std::path::PathBuf;
use std::process::Command;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use presets::Preset;
use state::{AppState, Snapshot, Tools};

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
struct Settings {
    output_dir: String,
    preset_id: String,
    cpu_mode: String,
    gpu_mode: String,
    custom: presets::Custom,
    prefs: prefs::Prefs,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InitPayload {
    version: String,
    presets: Vec<Preset>,
    default_preset: String,
    output_dir: String,
    preset_id: String,
    cpu_mode: String,
    gpu_mode: String,
    custom: presets::Custom,
    ffmpeg: Option<String>,
    ffprobe: Option<String>,
    cores: usize,
    hardware: Vec<String>,
    prefs: prefs::Prefs,
    queue: Snapshot,
    /// Coda salvata trovata su disco: la UI chiede all'utente se riprenderla.
    /// `null` quando non c'è niente da ripristinare.
    pending: Option<session::PendingInfo>,
}

fn settings_file(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|directory| directory.join("settings.json"))
}

fn load_settings(app: &AppHandle) -> Settings {
    settings_file(app)
        .and_then(|file| std::fs::read_to_string(file).ok())
        .and_then(|text| serde_json::from_str::<Settings>(state::strip_bom(&text)).ok())
        .unwrap_or_default()
}

fn save_settings(app: &AppHandle, settings: &Settings) {
    let Some(file) = settings_file(app) else {
        return;
    };
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(settings) {
        let _ = std::fs::write(file, text);
    }
}

fn default_output_dir(app: &AppHandle) -> String {
    let base = app
        .path()
        .video_dir()
        .or_else(|_| app.path().home_dir())
        .unwrap_or_else(|_| PathBuf::from("."));
    base.join("MoliCompressor").to_string_lossy().into_owned()
}

/* ---------------------------------------------------------------- comandi */

#[tauri::command]
fn init_app(app: AppHandle, state: State<'_, AppState>) -> InitPayload {
    let saved = load_settings(&app);
    // Sessione in attesa di conferma: la UI la propone all'utente.
    let pending = state
        .pending
        .lock()
        .ok()
        .and_then(|slot| slot.as_ref().map(|entry| entry.info()));
    let (session_output, session_preset) = {
        let queue = state
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (queue.output_dir.clone(), queue.preset_id.clone())
    };
    let output_dir = if !saved.output_dir.is_empty() {
        saved.output_dir.clone()
    } else if !session_output.is_empty() {
        session_output
    } else {
        default_output_dir(&app)
    };
    let preset_id = if !saved.preset_id.is_empty() {
        saved.preset_id.clone()
    } else if !session_preset.is_empty() {
        session_preset
    } else {
        presets::DEFAULT_PRESET.to_string()
    };

    let cpu_mode = if saved.cpu_mode.is_empty() {
        "balanced".to_string()
    } else {
        saved.cpu_mode.clone()
    };
    let gpu_mode = if saved.gpu_mode.is_empty() {
        "force".to_string()
    } else {
        saved.gpu_mode.clone()
    };

    InitPayload {
        version: env!("CARGO_PKG_VERSION").to_string(),
        presets: presets::all(),
        default_preset: presets::DEFAULT_PRESET.to_string(),
        output_dir,
        preset_id,
        cpu_mode,
        gpu_mode,
        custom: saved.custom.clone(),
        ffmpeg: state
            .ffmpeg()
            .map(|path| path.to_string_lossy().into_owned()),
        ffprobe: state
            .ffprobe()
            .map(|path| path.to_string_lossy().into_owned()),
        cores: std::thread::available_parallelism()
            .map(|value| value.get())
            .unwrap_or(1),
        hardware: state
            .hardware
            .lock()
            .map(|list| list.clone())
            .unwrap_or_default(),
        prefs: saved.prefs.normalized(),
        queue: queue::current_snapshot(&app),
        pending,
    }
}

#[tauri::command]
fn save_settings_cmd(
    app: AppHandle,
    output_dir: String,
    preset_id: String,
    cpu_mode: String,
    gpu_mode: String,
    custom: presets::Custom,
    prefs: prefs::Prefs,
) {
    let prefs = prefs.normalized();
    // "Always on top" è una proprietà della finestra: si applica subito, senza
    // aspettare il prossimo avvio.
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_always_on_top(prefs.always_on_top);
    }
    save_settings(
        &app,
        &Settings {
            output_dir,
            preset_id,
            cpu_mode,
            gpu_mode,
            custom,
            prefs,
        },
    );
}

/// Riprende la coda della sessione precedente, che l'utente ha appena
/// confermato. Con `resume` la compressione riparte subito.
#[tauri::command]
async fn restore_session(app: AppHandle, resume: bool) -> Result<session::Recovery, String> {
    let pending = app
        .state::<AppState>()
        .pending
        .lock()
        .ok()
        .and_then(|mut slot| slot.take());
    let Some(pending) = pending else {
        return Err("No saved session to restore".to_string());
    };
    let recovery = session::restore(&app, pending);
    queue::push_state(&app, true);
    if !resume {
        return Ok(recovery);
    }

    let saved = load_settings(&app);
    let preset_id = if saved.preset_id.is_empty() {
        presets::DEFAULT_PRESET.to_string()
    } else {
        saved.preset_id.clone()
    };
    let output_dir = if saved.output_dir.is_empty() {
        default_output_dir(&app)
    } else {
        saved.output_dir.clone()
    };
    let cpu_mode = if saved.cpu_mode.is_empty() {
        "balanced".to_string()
    } else {
        saved.cpu_mode.clone()
    };
    let gpu_mode = if saved.gpu_mode.is_empty() {
        "force".to_string()
    } else {
        saved.gpu_mode.clone()
    };
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        queue::start(
            handle,
            preset_id,
            output_dir,
            cpu_mode,
            gpu_mode,
            saved.custom,
            saved.prefs,
        )
    })
    .await
    .map_err(|error| error.to_string())??;
    Ok(recovery)
}

/// L'utente non vuole la coda di ieri: si eliminano i temporanei e il file di
/// sessione.
#[tauri::command]
fn discard_session(app: AppHandle) {
    let pending = app
        .state::<AppState>()
        .pending
        .lock()
        .ok()
        .and_then(|mut slot| slot.take());
    if let Some(pending) = pending {
        session::discard(&app, pending);
    }
    queue::push_state(&app, true);
}

// Importare centinaia di file legge ogni sorgente con ffprobe: il lavoro gira
// fuori dal thread della finestra, così la UI resta fluida e mostra
// l'animazione di importazione invece di bloccarsi con la finestra bianca.
#[tauri::command]
async fn add_sources(
    app: AppHandle,
    sources: Vec<String>,
    output_dir: String,
    preset_id: String,
    custom: presets::Custom,
    prefs: prefs::Prefs,
) -> Result<queue::AddResult, String> {
    let prefs = prefs.normalized();
    tauri::async_runtime::spawn_blocking(move || {
        queue::add(&app, sources, output_dir, preset_id, custom, prefs)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn start_queue(
    app: AppHandle,
    preset_id: String,
    output_dir: String,
    cpu_mode: String,
    gpu_mode: String,
    custom: presets::Custom,
    prefs: prefs::Prefs,
) -> Result<(), String> {
    let prefs = prefs.normalized();
    // Anche l'avvio tocca il disco e puo' lanciare i test degli encoder
    // hardware: niente lavoro pesante sul thread della finestra.
    tauri::async_runtime::spawn_blocking(move || {
        queue::start(app, preset_id, output_dir, cpu_mode, gpu_mode, custom, prefs)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
fn estimate_plan(app: AppHandle, preset_id: String, custom: presets::Custom) {
    queue::estimate_plan(&app, preset_id, custom);
}

#[tauri::command]
fn cancel_queue(app: AppHandle) {
    queue::cancel(&app);
}

#[tauri::command]
fn cancel_item(app: AppHandle, id: String) -> bool {
    queue::cancel_item(&app, &id)
}

#[tauri::command]
fn remove_item(app: AppHandle, id: String) -> bool {
    queue::remove(&app, &id)
}

#[tauri::command]
fn clear_queue(app: AppHandle) -> bool {
    queue::clear(&app)
}

#[tauri::command]
fn clear_finished(app: AppHandle) {
    queue::clear_finished(&app)
}

#[tauri::command]
fn retry_item(app: AppHandle, id: String) -> bool {
    queue::retry(&app, &id)
}

#[tauri::command]
fn retry_failed(app: AppHandle) -> usize {
    queue::retry_failed(&app)
}

#[tauri::command]
fn queue_state(app: AppHandle) -> Snapshot {
    queue::current_snapshot(&app)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateInfo {
    version: String,
    current_version: String,
    notes: String,
}

// L'updater vive nel backend: la UI chiama questi due comandi e riceve gli
// eventi di download. Su Windows l'installer NSIS chiude e riapre l'app.
#[tauri::command]
async fn check_update(app: AppHandle) -> Result<Option<UpdateInfo>, String> {
    use tauri_plugin_updater::UpdaterExt;
    let updater = app.updater().map_err(|error| error.to_string())?;
    let result = updater.check().await;
    match &result {
        Ok(Some(update)) => state::log(format!("↑ update available: v{}", update.version)),
        Ok(None) => state::log("↑ update check: up to date"),
        Err(error) => state::log(format!("↑ update check failed: {}", error)),
    }
    let update = result.map_err(|error| error.to_string())?;
    Ok(update.map(|update| UpdateInfo {
        version: update.version.clone(),
        current_version: update.current_version.clone(),
        notes: update.body.clone().unwrap_or_default(),
    }))
}

#[tauri::command]
async fn install_update(app: AppHandle) -> Result<(), String> {
    use tauri_plugin_updater::UpdaterExt;
    let updater = app.updater().map_err(|error| error.to_string())?;
    let update = updater
        .check()
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "No update available".to_string())?;
    state::log(format!("↑ downloading v{}", update.version));
    let handle = app.clone();
    update
        .download_and_install(
            move |chunk, total| {
                let _ = handle.emit(
                    "update:progress",
                    serde_json::json!({ "chunk": chunk, "total": total }),
                );
            },
            || {},
        )
        .await
        .map_err(|error| error.to_string())?;
    Ok(())
}

#[tauri::command]
fn get_logs() -> Vec<String> {
    state::logs()
}

#[tauri::command]
fn clear_logs() {
    state::clear_logs();
}

// Le query a PowerShell costano qualche centinaio di ms: girano fuori dal
// thread della UI, così la finestra non si blocca aprendo la scheda Info.
#[tauri::command]
async fn system_info(app: AppHandle) -> Option<deps::SystemInfo> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        deps::system_info(&app, state.inner())
    })
    .await
    .ok()
}

#[tauri::command]
async fn check_dependencies(app: AppHandle) -> Vec<deps::Dependency> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        deps::check(&app, state.inner())
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
fn install_component(app: AppHandle, id: String) -> Result<(), String> {
    deps::install(app, id)
}

#[tauri::command]
async fn scan_hardware(app: AppHandle) -> Vec<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let Some(ffmpeg) = state.ffmpeg() else {
            return Vec::new();
        };
        let list = engine::detect_hardware(&ffmpeg);
        if let Ok(mut slot) = state.hardware.lock() {
            *slot = list.clone();
        }
        list
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
async fn pick_files() -> Vec<String> {
    tauri::async_runtime::spawn_blocking(|| {
        let mut extensions: Vec<&str> = scan::VIDEO_EXT.to_vec();
        extensions.extend_from_slice(scan::IMAGE_EXT);
        rfd::FileDialog::new()
            .add_filter("Video e foto", &extensions)
            .pick_files()
            .map(|paths| {
                paths
                    .into_iter()
                    .map(|path| path.to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
async fn pick_folder() -> Option<String> {
    tauri::async_runtime::spawn_blocking(|| {
        rfd::FileDialog::new()
            .pick_folder()
            .map(|path| path.to_string_lossy().into_owned())
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
async fn pick_output(current: Option<String>) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = rfd::FileDialog::new();
        if let Some(directory) = current {
            if !directory.is_empty() {
                dialog = dialog.set_directory(directory);
            }
        }
        dialog
            .pick_folder()
            .map(|path| path.to_string_lossy().into_owned())
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
fn reveal(target: String) -> bool {
    let path = PathBuf::from(&target);
    if !path.exists() {
        return false;
    }
    #[cfg(windows)]
    {
        if path.is_dir() {
            return Command::new("explorer").arg(&path).spawn().is_ok();
        }
        let argument = format!("/select,{}", path.display());
        return Command::new("explorer").arg(argument).spawn().is_ok();
    }
    #[cfg(not(windows))]
    {
        let directory = if path.is_dir() {
            path.as_path()
        } else if let Some(parent) = path.parent() {
            parent
        } else {
            return false;
        };
        Command::new("xdg-open").arg(directory).spawn().is_ok()
    }
}

/* ---------------------------------------------------------------- avvio */

fn run_app() {
    let tools = Tools {
        ffmpeg: engine::resolve_tool("ffmpeg"),
        ffprobe: engine::resolve_tool("ffprobe"),
    };
    let state = AppState::new(tools);

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(state)
        .setup(|app| {
            let handle = app.handle().clone();
            // La resource_dir del pacchetto è dove finiscono FFmpeg e FFprobe in
            // AppImage, .deb e installer NSIS: è la prima cartella da guardare.
            if let Ok(resources) = handle.path().resource_dir() {
                engine::add_tool_dir(resources);
            }
            {
                let state = handle.state::<AppState>();
                state.refresh_tools();
            }
            // La coda salvata non viene applicata da sola: resta in attesa e
            // la UI chiede se riprenderla (o la applica subito, se l'utente ha
            // scelto "auto" nelle preferenze).
            let pending = session::read_pending(&handle);
            {
                let state = handle.state::<AppState>();
                let mut slot = state
                    .pending
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                *slot = pending;
            }
            // Una finestra che deve restare in primo piano parte già così.
            if load_settings(&handle).prefs.always_on_top {
                if let Some(window) = handle.get_webview_window("main") {
                    let _ = window.set_always_on_top(true);
                }
            }
            // La scansione hardware avvia brevi test su FFmpeg: meglio farla
            // dopo l'apertura della finestra.
            std::thread::spawn(move || {
                let state = handle.state::<AppState>();
                let Some(ffmpeg) = state.ffmpeg() else {
                    return;
                };
                let list = engine::detect_hardware(&ffmpeg);
                if let Ok(mut slot) = state.hardware.lock() {
                    *slot = list.clone();
                }
                let _ = handle.emit("hardware:ready", list);
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            init_app,
            save_settings_cmd,
            restore_session,
            discard_session,
            add_sources,
            estimate_plan,
            start_queue,
            cancel_queue,
            cancel_item,
            remove_item,
            clear_queue,
            clear_finished,
            retry_item,
            retry_failed,
            queue_state,
            check_update,
            install_update,
            get_logs,
            clear_logs,
            scan_hardware,
            system_info,
            check_dependencies,
            install_component,
            pick_files,
            pick_folder,
            pick_output,
            reveal
        ])
        .build(tauri::generate_context!())
        .expect("MoliCompressor failed to start");

    app.run(|handle, event| {
        if matches!(
            event,
            tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit
        ) {
            queue::cancel(handle);
            // Uscita voluta: nessun file resta "in corso", così al prossimo
            // avvio la coda è ferma e riparte con un click.
            {
                let state = handle.state::<AppState>();
                let mut queue = state
                    .queue
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                queue.running_item.clear();
                if let Some(item) = queue
                    .items
                    .iter_mut()
                    .find(|item| item.status == "running")
                {
                    item.status = "queued".to_string();
                    item.progress = 0.0;
                    item.eta = None;
                }
            }
            session::save(handle);
        }
    });
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 1 {
        match args[1].as_str() {
            "--compress" => std::process::exit(engine::cli_compress(&args)),
            "--estimate" => std::process::exit(engine::cli_estimate(&args)),
            "--presets" => {
                println!("{}", serde_json::to_string(&presets::all()).unwrap_or_default());
                return;
            }
            "--scan" => std::process::exit(scan::cli_scan(&args)),
            "--version" => {
                println!("MoliCompressor {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            _ => {}
        }
    }
    run_app();
}
