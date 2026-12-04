use std::path::{Path, PathBuf};

pub const VIDEO_EXT: &[&str] = &[
    "mp4", "mkv", "mov", "webm", "avi", "m4v", "mpeg", "mpg", "ts", "mts", "m2ts", "flv", "wmv",
    "3gp", "ogv", "divx",
];

pub const IMAGE_EXT: &[&str] = &["jpg", "jpeg", "png", "webp", "bmp", "tif", "tiff"];

const IGNORED_DIRS: &[&str] = &[
    "node_modules",
    "$recycle.bin",
    "system volume information",
    "windows",
    "program files",
    "program files (x86)",
    "appdata",
];

const MAX_DEPTH: usize = 32;

pub fn kind_of(path: &Path) -> Option<&'static str> {
    // I file temporanei della compressione (.moli-part-…) e quelli di sistema
    // iniziano con un punto: non vanno mai reimportati.
    if path
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| name.starts_with('.'))
        .unwrap_or(false)
    {
        return None;
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if VIDEO_EXT.contains(&ext.as_str()) {
        Some("video")
    } else if IMAGE_EXT.contains(&ext.as_str()) {
        Some("image")
    } else {
        None
    }
}

#[derive(Clone, Debug)]
pub struct Found {
    pub source: PathBuf,
    pub rel: PathBuf,
}

/// Esplora file e cartelle. Per una cartella il percorso relativo parte dal suo
/// nome, così l'albero di output rispecchia quello di input (Video/Cam1/...).
pub fn scan(paths: &[String], output_dir: &Path) -> Vec<Found> {
    scan_with(paths, output_dir, &mut |_| {})
}

/// Come `scan`, ma avvisa mentre conta i file: importare centinaia di file non
/// deve sembrare un blocco dell'app.
pub fn scan_with(
    paths: &[String],
    output_dir: &Path,
    on_found: &mut dyn FnMut(usize),
) -> Vec<Found> {
    let mut found = Vec::new();
    for raw in paths {
        let path = PathBuf::from(raw);
        if path.is_dir() {
            let label = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "folder".to_string());
            walk(&path, Path::new(&label), output_dir, 0, &mut found, on_found);
        } else if path.is_file() && kind_of(&path).is_some() {
            if let Some(name) = path.file_name() {
                found.push(Found {
                    source: path.clone(),
                    rel: PathBuf::from(name),
                });
                on_found(found.len());
            }
        }
    }
    found.sort_by(|a, b| a.rel.cmp(&b.rel));
    found
}

fn walk(
    root: &Path,
    rel: &Path,
    output_dir: &Path,
    depth: usize,
    found: &mut Vec<Found>,
    on_found: &mut dyn FnMut(usize),
) {
    if depth > MAX_DEPTH {
        return;
    }
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    let mut list: Vec<_> = entries.flatten().collect();
    list.sort_by_key(|entry| entry.file_name().to_string_lossy().to_ascii_lowercase());

    for entry in list {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        if file_type.is_dir() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if name.starts_with('.') || IGNORED_DIRS.contains(&name.as_str()) {
                continue;
            }
            // Mai ricomprimere la cartella di destinazione se sta nell'albero.
            if path.as_path() == output_dir {
                continue;
            }
            walk(
                &path,
                &rel.join(entry.file_name()),
                output_dir,
                depth + 1,
                found,
                on_found,
            );
        } else if file_type.is_file() && kind_of(&path).is_some() {
            found.push(Found {
                source: path,
                rel: rel.join(entry.file_name()),
            });
            if found.len() % 24 == 0 {
                on_found(found.len());
            }
        }
    }
}

/// `molicompressor --scan <cartella> [--output <cartella>]`
pub fn cli_scan(args: &[String]) -> i32 {
    let folder = args.get(2).cloned().unwrap_or_default();
    if folder.is_empty() {
        eprintln!("Usage: molicompressor --scan <folder> [--output <folder>]");
        return 2;
    }
    let output = args
        .iter()
        .position(|arg| arg == "--output")
        .and_then(|index| args.get(index + 1))
        .cloned()
        .unwrap_or_else(|| "out".to_string());
    let output = std::path::PathBuf::from(output);
    let found = scan(&[folder], &output);
    for entry in &found {
        let kind = kind_of(&entry.source).unwrap_or("?");
        println!("{}\t{}\t{}", kind, entry.rel.display(), entry.source.display());
    }
    println!("{} files found", found.len());
    0
}
