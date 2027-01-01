//! Finds the stage mods installed in the game's pak folders and what each one adds to the stage menu.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result};

use crate::game;
use crate::ue::iostore::{Container, StoreEntry, chunk_id_value, package_name_from_path};
use crate::ue::tables::TableKind;
use crate::ue::uprops::{DataTable, Name, Struct, Text, Value};
use crate::ue::zen::ZenPackage;

/// File-name prefix of the registry this app writes.
pub const REGISTRY_PREFIX: &str = "pakchunk99-zzzzAcrModsManager_";

/// A stock menu table, as shipped with the game.
pub struct StockTable {
    pub package: ZenPackage,
    pub table: DataTable,
    pub package_id: u64,
    pub store_entry: StoreEntry,
}

/// A non-stock container (`.utoc` + `.ucas` + `.pak`) found in the pak folders.
pub struct ModContainer {
    pub stem: String,
    pub dir: PathBuf,
    /// Mount priority: the game uses the menu tables of the container with the highest order.
    pub order: u32,
    pub files: Vec<PathBuf>,
    pub size: u64,
    /// Latest modification time of its files: when it was installed or last updated.
    pub modified: SystemTime,
    /// Lowercased package names (`/game/...`).
    pub packages: HashSet<String>,
    pub tables: Vec<TableKind>,
    /// Track rows this container's own `DT_Tracks` adds to the stock table.
    pub provided_tracks: Vec<Name>,
    /// Whether some stage's level lives in this container.
    pub hosts_levels: bool,
}

#[derive(Clone, Debug)]
pub struct Variant {
    pub name: String,
    pub length_km: f32,
}

#[derive(Clone, Debug)]
pub struct Stage {
    /// `DT_Tracks` row name; also the key used to remember the checkbox state.
    pub id: Name,
    pub name: String,
    pub location: Name,
    pub rally: String,
    pub country: String,
    pub variants: Vec<Variant>,
    pub level_package: Option<String>,
    /// Indices into [`Scan::mods`] of the containers holding the stage's level (never empty).
    pub containers: Vec<usize>,
    /// Index into [`Scan::mods`] of the container whose tables define the stage.
    pub source: usize,
    /// Picture shown for the stage: (index into [`Scan::mods`], texture package). Only the mod's own pictures
    /// are used, so a stage borrowing a stock backdrop shows its own track map instead.
    pub image: Option<(usize, String)>,
}

impl Stage {
    pub fn key(&self) -> String {
        self.id.display()
    }

    pub fn length_range(&self) -> Option<(f32, f32)> {
        let lens = self.variants.iter().map(|v| v.length_km);
        let min = lens.clone().fold(f32::INFINITY, f32::min);
        let max = lens.fold(0.0, f32::max);
        (min.is_finite()).then_some((min, max))
    }
}

/// A row a mod adds to a stock table, with the index of the container it comes from.
pub type AddedRow = (Name, Struct, usize);

pub struct Scan {
    pub game: PathBuf,
    pub stock: BTreeMap<TableKind, StockTable>,
    /// Foreign mod containers, highest mount order first.
    pub mods: Vec<ModContainer>,
    /// Files of the registry previously written by this app.
    pub registry_files: Vec<PathBuf>,
    pub added: BTreeMap<TableKind, Vec<AddedRow>>,
    /// Added tracks whose level is installed, grouped by rally (see [`Scan::rallies`]).
    pub stages: Vec<Stage>,
    pub warnings: Vec<String>,
}

/// Pak mount order derived from the file name: `_<n>_P` gives `(n + 1) * 100`, a plain `_P` counts as `n = 1`.
pub fn pak_order(stem: &str) -> u32 {
    let Some(base) = stem.strip_suffix("_P").or_else(|| stem.strip_suffix("_p")) else { return 0 };
    let n = base
        .rsplit_once('_')
        .and_then(|(_, n)| (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then(|| n.parse::<u32>().ok()))
        .flatten()
        .unwrap_or(1);
    n.saturating_add(1).saturating_mul(100)
}

fn is_stock(stem: &str) -> bool {
    let lower = stem.to_ascii_lowercase();
    if lower == "global" {
        return true;
    }
    let Some(rest) = lower.strip_prefix("pakchunk") else { return false };
    let Some(rest) = rest.strip_suffix("-windows") else { return false };
    let digits = rest.trim_end_matches("optional");
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

pub fn is_own_registry(stem: &str) -> bool {
    stem.starts_with(REGISTRY_PREFIX)
}

fn find_utocs(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir).with_context(|| format!("listing {}", dir.display()))? {
        let path = entry?.path();
        if path.is_dir() {
            find_utocs(&path, out)?;
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("utoc")) {
            out.push(path);
        }
    }
    Ok(())
}

fn container_files(utoc: &Path) -> Vec<PathBuf> {
    ["utoc", "ucas", "pak"].iter().map(|ext| utoc.with_extension(ext)).filter(|p| p.is_file()).collect()
}

/// Display text of a `Name` field holding localized text: the literal, else a readable row name.
fn text_or(text: Option<&Text>, fallback: &Name) -> String {
    text.and_then(Text::display).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| fallback.display())
}

pub fn scan(game_dir: &Path) -> Result<Scan> {
    let paks = game::paks_dir(game_dir);
    let mut utocs = Vec::new();
    find_utocs(&paks, &mut utocs)?;
    utocs.sort();

    let mut warnings = Vec::new();
    let mut stock_containers = Vec::new();
    let mut opened = Vec::new();
    let mut registry_files = Vec::new();
    for utoc in utocs {
        let stem = utoc.file_stem().unwrap().to_string_lossy().into_owned();
        if is_own_registry(&stem) {
            registry_files.extend(container_files(&utoc));
            continue;
        }
        let in_root = utoc.parent() == Some(paks.as_path());
        match Container::open(&utoc) {
            Ok(c) if in_root && is_stock(&stem) => stock_containers.push(c),
            Ok(c) => opened.push((stem, utoc, c)),
            Err(e) => warnings.push(format!("Skipped {stem}: {e:#}")),
        }
    }

    let stock = load_stock_tables(&stock_containers)?;

    let mut mods = Vec::new();
    let mut handles = Vec::new();
    for (stem, utoc, c) in opened {
        let files = container_files(&utoc);
        let meta: Vec<std::fs::Metadata> = files.iter().filter_map(|f| f.metadata().ok()).collect();
        let size = meta.iter().map(|m| m.len()).sum();
        let modified = meta.iter().filter_map(|m| m.modified().ok()).max().unwrap_or(SystemTime::UNIX_EPOCH);
        let packages = c.files.iter().filter_map(|(p, _)| package_name_from_path(p)).map(|p| p.to_lowercase()).collect();
        let tables = c.files.iter().filter_map(|(p, _)| TableKind::from_rel_path(p)).collect();
        mods.push(ModContainer {
            order: pak_order(&stem),
            stem,
            dir: utoc.parent().unwrap().to_path_buf(),
            files,
            size,
            modified,
            packages,
            tables,
            provided_tracks: Vec::new(),
            hosts_levels: false,
        });
        handles.push(c);
    }
    // Highest order first: that is the copy of a row the game would show.
    let mut idx: Vec<usize> = (0..mods.len()).collect();
    idx.sort_by(|&a, &b| mods[b].order.cmp(&mods[a].order).then(mods[a].stem.cmp(&mods[b].stem)));
    let mut slots: Vec<Option<(ModContainer, Container)>> = mods.into_iter().zip(handles).map(Some).collect();
    let (mut mods, handles): (Vec<_>, Vec<_>) = idx.into_iter().map(|i| slots[i].take().unwrap()).unzip();

    let mut added: BTreeMap<TableKind, Vec<AddedRow>> = BTreeMap::new();
    for (mi, m) in mods.iter_mut().enumerate() {
        for &kind in &m.tables {
            let Some(base) = stock.get(&kind) else { continue };
            let table = match read_table(&handles[mi], kind) {
                Ok(t) => t,
                Err(e) => {
                    warnings.push(format!("Cannot read {} from {}: {e:#}", kind.file_name(), m.stem));
                    continue;
                }
            };
            let rows = added.entry(kind).or_default();
            for (name, row) in table.rows {
                if base.table.has_row(&name) {
                    continue;
                }
                if kind == TableKind::Tracks {
                    m.provided_tracks.push(name.clone());
                }
                if !rows.iter().any(|(n, _, _)| n.matches(&name)) {
                    rows.push((name, row, mi));
                }
            }
        }
    }

    let stages = build_stages(&stock, &added, &mut mods);
    Ok(Scan { game: game_dir.to_path_buf(), stock, mods, registry_files, added, stages, warnings })
}

fn read_table(c: &Container, kind: TableKind) -> Result<DataTable> {
    let entry = c.find_file(kind.rel_path()).context("table not found")?;
    let package = ZenPackage::parse(&c.read_chunk(entry)?)?;
    DataTable::decode(&package, kind.schema())
}

fn load_stock_tables(containers: &[Container]) -> Result<BTreeMap<TableKind, StockTable>> {
    let mut headers = HashMap::new();
    let mut out = BTreeMap::new();
    for kind in TableKind::ALL {
        let Some((ci, entry)) = containers.iter().enumerate().find_map(|(i, c)| c.find_file(kind.rel_path()).map(|e| (i, e)))
        else {
            anyhow::bail!("the game's {} was not found: is this an ACR install?", kind.file_name());
        };
        let c = &containers[ci];
        let package = ZenPackage::parse(&c.read_chunk(entry)?).with_context(|| format!("reading stock {}", kind.file_name()))?;
        let table = DataTable::decode(&package, kind.schema()).with_context(|| {
            format!("reading stock {} (unsupported game version?)", kind.file_name())
        })?;
        let package_id = chunk_id_value(&c.chunk_ids[entry]);
        let header = match headers.entry(ci) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => e.insert(c.read_container_header()?),
        };
        let store_entry = header.packages.get(&package_id).cloned().unwrap_or_default();
        out.insert(kind, StockTable { package, table, package_id, store_entry });
    }
    Ok(out)
}

fn find_row<'a>(
    stock: &'a BTreeMap<TableKind, StockTable>,
    added: &'a BTreeMap<TableKind, Vec<AddedRow>>,
    kind: TableKind,
    name: &Name,
) -> Option<&'a Struct> {
    added
        .get(&kind)
        .and_then(|rows| rows.iter().find(|(n, _, _)| n.matches(name)).map(|(_, r, _)| r))
        .or_else(|| stock.get(&kind).and_then(|t| t.table.row(name)))
}

fn build_stages(
    stock: &BTreeMap<TableKind, StockTable>,
    added: &BTreeMap<TableKind, Vec<AddedRow>>,
    mods: &mut [ModContainer],
) -> Vec<Stage> {
    let mut stages = Vec::new();
    let Some(tracks) = added.get(&TableKind::Tracks) else { return stages };
    for (id, track, source) in tracks {
        let location = track.db_ref("Location").cloned().unwrap_or_else(|| Name::new("?"));
        let loc_row = find_row(stock, added, TableKind::TracksLocations, &location);
        let rally = text_or(loc_row.and_then(|l| l.text("Name")), &location);
        let country = loc_row.and_then(|l| l.db_ref("Country")).map(Name::display).unwrap_or_default();

        let mut variant_names = track.ref_set("Variants");
        if variant_names.is_empty() {
            variant_names = added
                .get(&TableKind::TracksVariants)
                .into_iter()
                .flatten()
                .filter(|(_, v, _)| v.db_ref("Track").is_some_and(|t| t.matches(id)))
                .map(|(n, _, _)| n.clone())
                .collect();
        }
        let variants = variant_names
            .iter()
            .filter_map(|n| find_row(stock, added, TableKind::TracksVariants, n).map(|v| (n, v)))
            .map(|(n, v)| Variant { name: text_or(v.text("Name"), n), length_km: v.f32("Length").unwrap_or(0.0) })
            .collect();

        let level_package = track
            .db_ref("Asset")
            .and_then(|l| find_row(stock, added, TableKind::Levels, l))
            .and_then(|l| l.soft_package("Asset"))
            .map(|p| p.text.clone());
        let containers: Vec<usize> = match &level_package {
            Some(p) => {
                let key = p.to_lowercase();
                (0..mods.len()).filter(|&i| mods[i].packages.contains(&key)).collect()
            }
            None => Vec::new(),
        };
        // Listed by some menu table but its level is not installed (deleted, or never shipped): not a stage.
        if containers.is_empty() {
            continue;
        }
        for &i in &containers {
            mods[i].hosts_levels = true;
        }
        let in_mods = |package: &Name| {
            let key = package.text.to_lowercase();
            let container = (0..mods.len()).find(|&i| mods[i].packages.contains(&key))?;
            Some((container, package.text.clone()))
        };
        // The rally plate (location logo) first, then the stage's own backdrop or map.
        let plate = loc_row
            .and_then(|l| l.db_ref("Logo"))
            .and_then(|row| find_row(stock, added, TableKind::TracksLocationsLogos, row))
            .and_then(|r| r.soft_package("Asset"))
            .and_then(in_mods);
        let image = plate.or_else(|| {
            ["TrackImage", "Map"].iter().find_map(|field| {
                let row = track.db_ref(field)?;
                in_mods(find_row(stock, added, TableKind::TracksTextures, row)?.soft_package("Asset")?)
            })
        });
        stages.push(Stage {
            id: id.clone(),
            name: text_or(track.text("Name"), id),
            location,
            rally,
            country,
            variants,
            level_package,
            containers,
            source: *source,
            image,
        });
    }
    stages.sort_by(|a, b| {
        a.rally
            .to_lowercase()
            .cmp(&b.rally.to_lowercase())
            .then_with(|| a.location.text.to_lowercase().cmp(&b.location.text.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    stages
}

impl Scan {
    /// Stages grouped by rally (location row), as ranges into [`Scan::stages`], in display order.
    pub fn rallies(&self) -> Vec<std::ops::Range<usize>> {
        let mut out: Vec<std::ops::Range<usize>> = Vec::new();
        for (i, s) in self.stages.iter().enumerate() {
            match out.last_mut() {
                Some(r) if self.stages[r.start].location.matches(&s.location) => r.end = i + 1,
                _ => out.push(i..i + 1),
            }
        }
        out
    }

    /// When the files of a stage were last written.
    pub fn stage_modified(&self, stage: &Stage) -> SystemTime {
        stage.containers.iter().map(|&i| self.mods[i].modified).max().unwrap_or(SystemTime::UNIX_EPOCH)
    }

    /// Stages installed more than once under the same rally and stage name (indices into [`Scan::stages`]),
    /// most recently installed first.
    pub fn duplicates(&self) -> Vec<Vec<usize>> {
        let key = |s: &Stage| (s.rally.trim().to_lowercase(), s.name.trim().to_lowercase());
        let mut groups: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
        for (i, s) in self.stages.iter().enumerate() {
            groups.entry(key(s)).or_default().push(i);
        }
        groups
            .into_values()
            .filter(|g| g.len() > 1)
            .map(|mut g| {
                g.sort_by_key(|&i| std::cmp::Reverse(self.stage_modified(&self.stages[i])));
                g
            })
            .collect()
    }
}

/// Every `{Table, Row}` reference named `field` inside `value`, at any depth.
pub fn collect_refs(value: &Value, field: &str, out: &mut Vec<Name>) {
    match value {
        Value::Struct(s) => {
            for (i, v) in &s.fields {
                if s.schema[*i].name == field {
                    if let Value::Struct(r) = v {
                        if let Some(n) = r.ref_row() {
                            out.push(n.clone());
                        }
                    }
                }
                collect_refs(v, field, out);
            }
        }
        Value::Array(items) | Value::Set(items) => items.iter().for_each(|v| collect_refs(v, field, out)),
        Value::Map(entries) => entries.iter().for_each(|(k, v)| {
            collect_refs(k, field, out);
            collect_refs(v, field, out);
        }),
        Value::Optional(Some(v)) => collect_refs(v, field, out),
        _ => {}
    }
}

/// Files to delete to remove `stage_keys` from disk, and every stage that goes with them.
pub struct DeletePlan {
    pub files: Vec<PathBuf>,
    pub stages: Vec<String>,
}

pub fn plan_delete(scan: &Scan, stage_keys: &[String]) -> DeletePlan {
    let level_containers: HashSet<usize> = scan
        .stages
        .iter()
        .filter(|s| stage_keys.contains(&s.key()))
        .flat_map(|s| s.containers.iter().copied())
        .collect();
    let gone = |s: &Stage| stage_keys.contains(&s.key()) || s.containers.iter().all(|c| level_containers.contains(c));
    let removed: Vec<&Stage> = scan.stages.iter().filter(|s| gone(s)).collect();
    let mut doomed = level_containers.clone();
    // Table-only containers (registries of other tools) whose stages are all gone are removed with them.
    for (i, m) in scan.mods.iter().enumerate() {
        if doomed.contains(&i) || m.hosts_levels || m.provided_tracks.is_empty() {
            continue;
        }
        let still_used = scan
            .stages
            .iter()
            .filter(|s| m.provided_tracks.iter().any(|t| t.matches(&s.id)))
            .any(|s| !gone(s));
        if !still_used {
            doomed.insert(i);
        }
    }
    let mut files: Vec<PathBuf> = doomed.iter().flat_map(|&i| scan.mods[i].files.clone()).collect();
    files.sort();
    DeletePlan { files, stages: removed.iter().map(|s| format!("{} — {}", s.rally, s.name)).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pak_order_follows_the_patch_suffix() {
        assert_eq!(pak_order("pakchunk99-zzLrsRegistry_2_P"), 300);
        assert_eq!(pak_order("tossasantfeliu_P"), 200);
        assert_eq!(pak_order("zz_acrxs_thierache_registry_9_P"), 1000);
        assert_eq!(pak_order("pakchunk1-Windows"), 0);
    }

    #[test]
    fn stock_containers_are_recognised() {
        assert!(is_stock("pakchunk13optional-Windows"));
        assert!(is_stock("pakchunk0-Windows"));
        assert!(is_stock("global"));
        assert!(!is_stock("pakchunk99-zzLrsCelle_P"));
        assert!(!is_stock("tossasantfeliu_P"));
    }
}
