//! Settings kept between runs, in `%APPDATA%\AcrModsManager\config.json`.

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub game_dir: Option<PathBuf>,
    /// Stages (DT_Tracks row names) the user unchecked. New stages are enabled by default.
    pub disabled: BTreeSet<String>,
    /// Stages with the same rally and name the user chose to keep side by side (their keys joined by `|`).
    pub kept_duplicates: BTreeSet<String>,
    /// Fingerprint of the mods and choices the installed registry was built from.
    pub installed_fingerprint: Option<String>,
    pub dark_mode: bool,
    pub check_updates: bool,
    /// Release the user chose to ignore.
    pub skipped_version: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            game_dir: None,
            disabled: BTreeSet::new(),
            kept_duplicates: BTreeSet::new(),
            installed_fingerprint: None,
            dark_mode: true,
            check_updates: true,
            skipped_version: None,
        }
    }
}

fn path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("AcrModsManager").join("config.json"))
}

impl Config {
    pub fn load() -> Self {
        path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let Some(p) = path() else { anyhow::bail!("APPDATA is not set") };
        std::fs::create_dir_all(p.parent().unwrap())?;
        std::fs::write(p, serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }
}
