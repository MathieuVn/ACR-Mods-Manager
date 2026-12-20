//! Installing mods from zip archives.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::game;
use crate::ue::iostore::pak_stub;

#[derive(Default)]
struct Triplet {
    utoc: Option<usize>,
    ucas: Option<usize>,
    pak: Option<usize>,
}

pub struct ImportReport {
    pub installed: Vec<String>,
    pub skipped: Vec<String>,
}

fn is_game_file(stem: &str) -> bool {
    let s = stem.to_ascii_lowercase();
    s == "global" || (s.starts_with("pakchunk") && s.ends_with("-windows"))
}

/// Where an existing container with this stem lives, so an update replaces it instead of duplicating it.
fn existing_dir(paks: &Path, stem: &str) -> Option<PathBuf> {
    let mut stack = vec![paks.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).ok()?.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("utoc"))
                && p.file_stem().is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(stem))
            {
                return Some(dir);
            }
        }
    }
    None
}

/// Extracts every `.utoc`/`.ucas`/`.pak` mod found in the archive (at any depth) into the pak folders.
/// `progress(done, total)` is called with byte counts while copying.
pub fn import_zip(zip_path: &Path, game_dir: &Path, progress: &dyn Fn(u64, u64)) -> Result<ImportReport> {
    let file = File::open(zip_path).with_context(|| format!("opening {}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file).with_context(|| format!("{} is not a valid zip", zip_path.display()))?;

    let mut triplets: BTreeMap<String, Triplet> = BTreeMap::new();
    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let Some(path) = entry.enclosed_name() else { continue };
        let (Some(stem), Some(ext)) = (path.file_stem(), path.extension()) else { continue };
        let ext = ext.to_string_lossy().to_ascii_lowercase();
        if !matches!(ext.as_str(), "utoc" | "ucas" | "pak") {
            continue;
        }
        let t = triplets.entry(stem.to_string_lossy().into_owned()).or_default();
        match ext.as_str() {
            "utoc" => t.utoc = Some(i),
            "ucas" => t.ucas = Some(i),
            _ => t.pak = Some(i),
        }
    }

    let mut report = ImportReport { installed: Vec::new(), skipped: Vec::new() };
    let mut jobs = Vec::new();
    for (stem, t) in triplets {
        match (t.utoc, t.ucas) {
            _ if is_game_file(&stem) => report.skipped.push(format!("{stem} (game file name)")),
            (Some(utoc), Some(ucas)) => jobs.push((stem, utoc, ucas, t.pak)),
            _ => report.skipped.push(format!("{stem} (needs both .utoc and .ucas)")),
        }
    }
    if jobs.is_empty() {
        bail!("no .utoc/.ucas mod found in {}", zip_path.display());
    }

    let paks = game::paks_dir(game_dir);
    let mods = game::mods_dir(game_dir);
    let mut total = 0u64;
    for (_, utoc, ucas, pak) in &jobs {
        for i in [Some(*utoc), Some(*ucas), *pak].into_iter().flatten() {
            total += archive.by_index(i)?.size();
        }
    }
    let mut done = 0u64;
    let mut buf = vec![0u8; 1 << 20];
    for (stem, utoc, ucas, pak) in jobs {
        let dir = existing_dir(&paks, &stem).unwrap_or_else(|| mods.clone());
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        let mut written = Vec::new();
        for (ext, index) in [("utoc", Some(utoc)), ("ucas", Some(ucas)), ("pak", pak)] {
            let tmp = dir.join(format!("{stem}.{ext}.tmp"));
            let mut out = File::create(&tmp).with_context(|| format!("creating {}", tmp.display()))?;
            match index {
                Some(i) => {
                    let mut entry = archive.by_index(i)?;
                    loop {
                        let n = entry.read(&mut buf).with_context(|| format!("extracting {stem}.{ext}"))?;
                        if n == 0 {
                            break;
                        }
                        out.write_all(&buf[..n])?;
                        done += n as u64;
                        progress(done, total);
                    }
                }
                None => out.write_all(&pak_stub())?,
            }
            out.sync_all()?;
            written.push((tmp, dir.join(format!("{stem}.{ext}"))));
        }
        for (tmp, dest) in written {
            std::fs::rename(&tmp, &dest).with_context(|| format!("replacing {}", dest.display()))?;
        }
        report.installed.push(stem);
    }
    Ok(report)
}
