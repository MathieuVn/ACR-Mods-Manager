//! Builds one set of menu tables holding the stock rows plus the rows of every enabled stage.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::scan::{AddedRow, REGISTRY_PREFIX, Scan, collect_refs};
use crate::ue::iostore::{NewPackage, write_container};
use crate::ue::tables::TableKind;
use crate::ue::uprops::{DataTable, Name, Struct, Value, db_ref_value};

pub struct MergedTable {
    pub kind: TableKind,
    pub data: Vec<u8>,
    pub rows: usize,
}

fn contains(names: &[Name], n: &Name) -> bool {
    names.iter().any(|x| x.matches(n))
}

/// Merged menu tables for the stages accepted by `enabled`. Only tables that some mod overrides are produced:
/// the others are not contested and the game keeps reading its own (or the single mod's) copy.
pub fn merge_tables(scan: &Scan, enabled: &dyn Fn(&str) -> bool) -> Result<Vec<MergedTable>> {
    let contested: HashSet<TableKind> = scan.mods.iter().flat_map(|m| m.tables.iter().copied()).collect();
    let added = |k: TableKind| -> &[AddedRow] { scan.added.get(&k).map_or(&[], Vec::as_slice) };
    let stock_rows = |k: TableKind| scan.stock[&k].table.rows.clone();

    let kept_tracks: Vec<Name> = scan.stages.iter().filter(|s| enabled(&s.key())).map(|s| s.id.clone()).collect();
    // Added tracks that are unchecked, or whose level is not installed (they have no stage).
    let dropped_tracks: Vec<Name> =
        added(TableKind::Tracks).iter().map(|(n, _, _)| n.clone()).filter(|id| !contains(&kept_tracks, id)).collect();

    let mut tracks = stock_rows(TableKind::Tracks);
    tracks.extend(added(TableKind::Tracks).iter().filter(|(n, _, _)| contains(&kept_tracks, n)).map(|(n, r, _)| (n.clone(), r.clone())));
    let all_tracks: Vec<Name> = tracks.iter().map(|(n, _)| n.clone()).collect();

    let mut variants = stock_rows(TableKind::TracksVariants);
    variants.extend(
        added(TableKind::TracksVariants)
            .iter()
            .filter(|(_, r, _)| r.db_ref("Track").is_some_and(|t| contains(&all_tracks, t)))
            .map(|(n, r, _)| (n.clone(), r.clone())),
    );

    let level_of = |rows: &[(Name, Struct)], keep: &dyn Fn(&Name) -> bool| -> Vec<Name> {
        rows.iter().filter(|(n, _)| keep(n)).filter_map(|(_, r)| r.db_ref("Asset").cloned()).collect()
    };
    let kept_levels = level_of(&tracks, &|_| true);
    let added_track_rows: Vec<(Name, Struct)> =
        added(TableKind::Tracks).iter().map(|(n, r, _)| (n.clone(), r.clone())).collect();
    let dropped_levels: Vec<Name> = level_of(&added_track_rows, &|n| contains(&dropped_tracks, n))
        .into_iter()
        .filter(|l| !contains(&kept_levels, l))
        .collect();
    let mut levels = stock_rows(TableKind::Levels);
    levels.extend(added(TableKind::Levels).iter().filter(|(n, _, _)| !contains(&dropped_levels, n)).map(|(n, r, _)| (n.clone(), r.clone())));

    let locations = merge_locations(scan, &tracks, &variants);

    // A weekend's days point at variants (`Track` is a DT_TracksVariants row): keep it while its rally and
    // every variant it drives are listed.
    let variant_names: Vec<Name> = variants.iter().map(|(n, _)| n.clone()).collect();
    let location_names: Vec<Name> = locations.iter().map(|(n, _)| n.clone()).collect();
    let mut calendars = stock_rows(TableKind::RallyWeekendCalendarPreset);
    calendars.extend(
        added(TableKind::RallyWeekendCalendarPreset)
            .iter()
            .filter(|(_, r, _)| {
                let mut refs = Vec::new();
                collect_refs(&Value::Struct(r.clone()), "Track", &mut refs);
                r.db_ref("Location").is_none_or(|l| contains(&location_names, l))
                    && refs.iter().all(|v| contains(&variant_names, v))
            })
            .map(|(n, r, _)| (n.clone(), r.clone())),
    );

    let mut tables: BTreeMap<TableKind, Vec<(Name, Struct)>> = BTreeMap::new();
    tables.insert(TableKind::Tracks, tracks);
    tables.insert(TableKind::TracksVariants, variants);
    tables.insert(TableKind::Levels, levels);
    tables.insert(TableKind::TracksLocations, locations);
    tables.insert(TableKind::RallyWeekendCalendarPreset, calendars);
    for kind in [
        TableKind::TracksTextures,
        TableKind::TracksLocationsLogos,
        TableKind::TracksLocationsBackgrounds,
        TableKind::LoadingScreen,
    ] {
        let mut rows = stock_rows(kind);
        rows.extend(added(kind).iter().map(|(n, r, _)| (n.clone(), r.clone())));
        tables.insert(kind, rows);
    }

    let mut out = Vec::new();
    for (kind, rows) in tables {
        if !contested.contains(&kind) {
            continue;
        }
        let stock = &scan.stock[&kind];
        let mut package = stock.package.clone();
        let mut table: DataTable = stock.table.clone();
        let count = rows.len();
        table.rows = rows;
        table.encode_into(&mut package);
        let data = package.serialize().with_context(|| format!("writing {}", kind.file_name()))?;
        out.push(MergedTable { kind, data, rows: count });
    }
    Ok(out)
}

/// Stock locations gain the added tracks that point at them; added locations keep only their kept tracks and
/// are dropped when none is left. A default variant that is no longer listed falls back to the first one.
fn merge_locations(scan: &Scan, tracks: &[(Name, Struct)], variants: &[(Name, Struct)]) -> Vec<(Name, Struct)> {
    let variant_names: Vec<Name> = variants.iter().map(|(n, _)| n.clone()).collect();
    let mut rows = scan.stock[&TableKind::TracksLocations].table.rows.clone();
    let stock_count = rows.len();
    rows.extend(
        scan.added
            .get(&TableKind::TracksLocations)
            .into_iter()
            .flatten()
            .map(|(n, r, _)| (n.clone(), r.clone())),
    );
    let mut out = Vec::with_capacity(rows.len());
    for (i, (name, mut row)) in rows.into_iter().enumerate() {
        let pointing: Vec<Name> = tracks
            .iter()
            .filter(|(_, t)| t.db_ref("Location").is_some_and(|l| l.matches(&name)))
            .map(|(n, _)| n.clone())
            .collect();
        let listed: Vec<Value> = match row.get("Tracks") {
            Some(Value::Set(items)) => items.clone(),
            _ => Vec::new(),
        };
        let element_row = |v: &Value| match v {
            Value::Struct(s) => s.ref_row().cloned(),
            _ => None,
        };
        let is_stock = i < stock_count;
        let mut elements: Vec<Value> = listed
            .iter()
            .filter(|v| is_stock || element_row(v).is_some_and(|t| contains(&pointing, &t)))
            .cloned()
            .collect();
        let mut set: Vec<Name> = elements.iter().filter_map(element_row).collect();
        for t in pointing {
            if !contains(&set, &t) {
                elements.push(db_ref_value("Tracks", &t));
                set.push(t);
            }
        }
        if !is_stock && set.is_empty() {
            continue;
        }
        if elements != listed {
            row.set("Tracks", Value::Set(elements));
        }

        let default_ok = row.db_ref("DefaultVariant").is_some_and(|v| contains(&variant_names, v));
        if !default_ok {
            let first = set.iter().find_map(|t| {
                let track = tracks.iter().find(|(n, _)| n.matches(t)).map(|(_, r)| r)?;
                track.ref_set("Variants").into_iter().find(|v| contains(&variant_names, v))
            });
            if let Some(v) = first {
                row.set("DefaultVariant", db_ref_value("TracksVariants", &v));
            }
        }
        out.push((name, row));
    }
    out
}

/// Pak number for the registry: above every other mod so its tables win.
pub fn registry_number(scan: &Scan) -> u32 {
    let highest = scan.mods.iter().map(|m| m.order / 100).max().unwrap_or(0);
    highest.max(9)
}

pub fn registry_stem(n: u32) -> String {
    format!("{REGISTRY_PREFIX}{n}_P")
}

pub struct InstallReport {
    pub stem: Option<String>,
    pub tables: Vec<(TableKind, usize)>,
}

/// Writes the merged registry into `~mods` and removes any older one. With no contested table there is
/// nothing to merge, and an existing registry is just removed.
pub fn install(scan: &Scan, enabled: &dyn Fn(&str) -> bool) -> Result<InstallReport> {
    let merged = merge_tables(scan, enabled)?;
    let mods_dir = crate::game::mods_dir(&scan.game);
    let stem = (!merged.is_empty()).then(|| registry_stem(registry_number(scan)));
    if let Some(stem) = &stem {
        std::fs::create_dir_all(&mods_dir).with_context(|| format!("creating {}", mods_dir.display()))?;
        let packages: Vec<NewPackage> = merged
            .iter()
            .map(|m| {
                let stock = &scan.stock[&m.kind];
                NewPackage {
                    rel_path: m.kind.rel_path().to_string(),
                    package_id: stock.package_id,
                    data: m.data.clone(),
                    store_entry: &stock.store_entry,
                }
            })
            .collect();
        write_container(&mods_dir, stem, &packages)?;
    }
    let keep: Vec<PathBuf> = stem.iter().flat_map(|s| ["utoc", "ucas", "pak"].map(|e| mods_dir.join(format!("{s}.{e}")))).collect();
    remove_files(scan.registry_files.iter().filter(|f| !keep.contains(f)))?;
    Ok(InstallReport { stem, tables: merged.iter().map(|m| (m.kind, m.rows)).collect() })
}

pub fn remove_files<'a>(files: impl Iterator<Item = &'a PathBuf>) -> Result<()> {
    for f in files {
        if Path::new(f).exists() {
            std::fs::remove_file(f).with_context(|| format!("deleting {}", f.display()))?;
        }
    }
    Ok(())
}
