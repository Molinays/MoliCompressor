//! Personalizzazioni dell'app: aspetto, comportamento della coda e nomi dei
//! file prodotti.
//!
//! Ogni campo ha un valore predefinito e un file di impostazioni vecchio (o
//! modificato a mano) non deve mai rompere la UI: `normalized` riporta i valori
//! non riconosciuti a quelli predefiniti.

use serde::{Deserialize, Serialize};

use crate::presets::Preset;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Prefs {
    /// oled | graphite | midnight
    pub theme: String,
    /// blue | cyan | green | violet | amber | rose
    pub accent: String,
    /// comfortable | compact
    pub density: String,
    pub motion: bool,
    pub glow: bool,
    /// ask | auto | never — cosa fare all'avvio con la coda salvata.
    pub restore_mode: String,
    pub auto_open_output: bool,
    pub confirm_clear: bool,
    pub always_on_top: bool,
    /// Modello del nome di uscita: `{name}`, `{preset}`, `{crf}`, `{res}`,
    /// `{date}`.
    pub name_template: String,
    /// replace = sovrascrive, keep = tiene entrambi i file.
    pub overwrite: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: "oled".to_string(),
            accent: "blue".to_string(),
            density: "comfortable".to_string(),
            motion: true,
            glow: true,
            restore_mode: "ask".to_string(),
            auto_open_output: false,
            confirm_clear: true,
            always_on_top: false,
            name_template: "{name}".to_string(),
            overwrite: "replace".to_string(),
        }
    }
}

fn one_of(value: &str, allowed: &[&str], fallback: &str) -> String {
    if allowed.contains(&value) {
        value.to_string()
    } else {
        fallback.to_string()
    }
}

impl Prefs {
    pub fn normalized(mut self) -> Self {
        let base = Prefs::default();
        self.theme = one_of(&self.theme, &["oled", "graphite", "midnight"], &base.theme);
        self.accent = one_of(
            &self.accent,
            &["blue", "cyan", "green", "violet", "amber", "rose"],
            &base.accent,
        );
        self.density = one_of(&self.density, &["comfortable", "compact"], &base.density);
        self.restore_mode = one_of(&self.restore_mode, &["ask", "auto", "never"], &base.restore_mode);
        self.overwrite = one_of(&self.overwrite, &["replace", "keep"], &base.overwrite);
        if self.name_template.trim().is_empty() {
            self.name_template = base.name_template.clone();
        }
        if !self.name_template.contains("{name}") {
            // Senza {name} tutti i file finirebbero con lo stesso nome.
            self.name_template = format!("{{name}}-{}", self.name_template.trim());
        }
        self
    }
}

/// Data locale approssimata (UTC) in formato `AAAA-MM-GG` per `{date}`.
fn today() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    // Algoritmo civile di Howard Hinnant: giorni dall'epoca → data.
    let days = (seconds / 86_400) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{:04}-{:02}-{:02}", year, month, day)
}

/// Nome (senza estensione) del file compresso secondo il modello scelto.
/// I caratteri vietati da Windows vengono sostituiti: un preset o una data non
/// possono rompere il percorso di uscita.
pub fn output_stem(template: &str, stem: &str, preset: &Preset) -> String {
    let rendered = template
        .replace("{name}", stem)
        .replace("{preset}", &preset.id)
        .replace("{crf}", &preset.quality.to_string())
        .replace("{res}", &preset.resolution)
        .replace("{date}", &today());
    let cleaned: String = rendered
        .chars()
        .map(|character| match character {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            character if (character as u32) < 32 => '-',
            character => character,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').trim_end();
    if trimmed.is_empty() {
        stem.to_string()
    } else {
        trimmed.to_string()
    }
}

/// Percorso definitivo del file compresso a partire dal nome d'uscita.
pub fn output_path(directory: &std::path::Path, stem: &str, extension: &str) -> std::path::PathBuf {
    if extension.is_empty() {
        directory.join(stem)
    } else {
        directory.join(format!("{}.{}", stem, extension))
    }
}
