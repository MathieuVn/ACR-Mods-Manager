//! Locating the ACR install and its pak folders.

use std::path::{Path, PathBuf};

const GAME_FOLDER: &str = "Assetto Corsa Rally";

pub fn paks_dir(game: &Path) -> PathBuf {
    game.join("acr").join("Content").join("Paks")
}

pub fn mods_dir(game: &Path) -> PathBuf {
    paks_dir(game).join("~mods")
}

pub fn is_game_dir(game: &Path) -> bool {
    paks_dir(game).is_dir()
}

/// Looks for the game in every Steam library listed by the default Steam install.
pub fn detect() -> Option<PathBuf> {
    let steam_roots = [PathBuf::from(r"C:\Program Files (x86)\Steam"), PathBuf::from(r"C:\Program Files\Steam")];
    let mut libraries = steam_roots.to_vec();
    for root in &steam_roots {
        let Ok(vdf) = std::fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")) else { continue };
        for line in vdf.lines() {
            let mut parts = line.split('"').filter(|s| !s.trim().is_empty());
            if parts.next() == Some("path") {
                if let Some(p) = parts.next() {
                    libraries.push(PathBuf::from(p.replace("\\\\", "\\")));
                }
            }
        }
    }
    libraries
        .into_iter()
        .map(|lib| lib.join("steamapps").join("common").join(GAME_FOLDER))
        .find(|g| is_game_dir(g))
}

/// Whether `acr.exe` is running (its pak files are locked while it is).
pub fn is_running() -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("tasklist")
            .args(["/FI", "IMAGENAME eq acr.exe", "/NH", "/FO", "CSV"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_ascii_lowercase().contains("\"acr.exe\""))
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        false
    }
}
