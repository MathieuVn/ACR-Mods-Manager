//! End-to-end checks against the local ACR install. The registry is written to a temp folder, never to the game.

use std::path::PathBuf;

use acr_mods_manager::merge::merge_tables;
use acr_mods_manager::scan::{Scan, scan};
use acr_mods_manager::ue::iostore::{Container, NewPackage, pak_stub, write_container};
use acr_mods_manager::ue::tables::TableKind;
use acr_mods_manager::ue::uprops::{DataTable, Name};
use acr_mods_manager::ue::zen::ZenPackage;

fn game() -> Option<PathBuf> {
    let p = PathBuf::from(r"C:/Program Files (x86)/Steam/steamapps/common/Assetto Corsa Rally");
    p.join("acr/Content/Paks").is_dir().then_some(p)
}

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("acrmm-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn merged_rows(scan: &Scan, enabled: &dyn Fn(&str) -> bool, kind: TableKind) -> Vec<Name> {
    let merged = merge_tables(scan, enabled).unwrap();
    let m = merged.iter().find(|m| m.kind == kind).expect("table merged");
    let pkg = ZenPackage::parse(&m.data).unwrap();
    DataTable::decode(&pkg, kind.schema()).unwrap().rows.into_iter().map(|(n, _)| n).collect()
}

#[test]
fn pak_stub_matches_the_engine_written_one() {
    let Some(game) = game() else { return };
    let real = std::fs::read(game.join("acr/Content/Paks/tossasantfeliu_P.pak")).unwrap();
    assert_eq!(pak_stub(), real);
}

#[test]
fn merged_registry_lists_every_installed_stage() {
    let Some(game) = game() else { return };
    let scan = scan(&game).unwrap();
    let keys: Vec<String> = scan.stages.iter().map(|s| s.key()).collect();
    for expected in ["LrsCelle", "LrsShakedownVilliers", "WrcgTossa"] {
        assert!(keys.iter().any(|k| k == expected), "{expected} missing from {keys:?}");
    }
    let all = |_: &str| true;
    let tracks = merged_rows(&scan, &all, TableKind::Tracks);
    let stock = scan.stock[&TableKind::Tracks].table.rows.len();
    assert_eq!(tracks.len(), stock + scan.stages.len());
    let locations = merged_rows(&scan, &all, TableKind::TracksLocations);
    for loc in ["CoeurDeFrance", "WrcgCostaBravaRally"] {
        assert!(locations.iter().any(|n| n.text == loc), "{loc} missing");
    }
    let variants = merged_rows(&scan, &all, TableKind::TracksVariants);
    assert!(variants.iter().any(|n| n.text == "WrcgTossaPujada"));
    assert!(variants.iter().any(|n| n.text == "LrsCelleFullForward"));
}

#[test]
fn unchecked_stage_and_its_empty_rally_are_left_out() {
    let Some(game) = game() else { return };
    let scan = scan(&game).unwrap();
    let no_tossa = |k: &str| k != "WrcgTossa";
    let tracks = merged_rows(&scan, &no_tossa, TableKind::Tracks);
    assert!(!tracks.iter().any(|n| n.text == "WrcgTossa"));
    assert!(tracks.iter().any(|n| n.text == "LrsCelle"));
    let variants = merged_rows(&scan, &no_tossa, TableKind::TracksVariants);
    assert!(!variants.iter().any(|n| n.text.starts_with("WrcgTossa")));
    let locations = merged_rows(&scan, &no_tossa, TableKind::TracksLocations);
    assert!(!locations.iter().any(|n| n.text == "WrcgCostaBravaRally"));
    assert!(locations.iter().any(|n| n.text == "CoeurDeFrance"));
    let levels = merged_rows(&scan, &no_tossa, TableKind::Levels);
    assert!(!levels.iter().any(|n| n.text == "WrcgTossa"));
    let calendars = merged_rows(&scan, &no_tossa, TableKind::RallyWeekendCalendarPreset);
    assert!(!calendars.iter().any(|n| n.text.starts_with("CostaBrava")));
    assert!(calendars.iter().any(|n| n.text == "SemetinWeekendShort"));
}

#[test]
fn weekend_calendars_of_installed_stages_are_kept() {
    let Some(game) = game() else { return };
    let scan = scan(&game).unwrap();
    let calendars = merged_rows(&scan, &|_| true, TableKind::RallyWeekendCalendarPreset);
    for expected in ["CostaBravaWeekendShort", "CostaBravaWeekendWinter", "CostaBravaWeekendMedium", "CostaBravaWeekendLong", "SemetinWeekendShort", "AlsaceWeekendShort"] {
        assert!(calendars.iter().any(|n| n.text == expected), "{expected} missing");
    }
    // Biskupice is listed by tramosmenu but its level is not installed.
    assert!(!calendars.iter().any(|n| n.text == "BiskupiceWeekendShort"));
}

#[test]
fn stages_without_level_files_are_not_listed() {
    let Some(game) = game() else { return };
    let scan = scan(&game).unwrap();
    assert!(!scan.stages.iter().any(|s| s.key() == "Biskupice"));
    assert!(scan.stages.iter().all(|s| !s.containers.is_empty()));
    let tracks = merged_rows(&scan, &|_| true, TableKind::Tracks);
    assert!(!tracks.iter().any(|n| n.text == "Biskupice"));
}

#[test]
fn stages_sharing_rally_and_name_are_reported_newest_first() {
    let Some(game) = game() else { return };
    let scan = scan(&game).unwrap();
    let key = |i: usize| (scan.stages[i].rally.trim().to_lowercase(), scan.stages[i].name.trim().to_lowercase());
    let dupes = scan.duplicates();
    for group in &dupes {
        assert!(group.len() > 1);
        assert!(group.iter().all(|&i| key(i) == key(group[0])));
        let times: Vec<_> = group.iter().map(|&i| scan.stage_modified(&scan.stages[i])).collect();
        assert!(times.windows(2).all(|w| w[0] >= w[1]), "not newest first");
    }
    for a in 0..scan.stages.len() {
        for b in a + 1..scan.stages.len() {
            if key(a) == key(b) {
                assert!(dupes.iter().any(|g| g.contains(&a) && g.contains(&b)), "{a} and {b} not grouped");
            }
        }
    }
}

#[test]
fn each_rally_is_one_group() {
    let Some(game) = game() else { return };
    let scan = scan(&game).unwrap();
    let firsts: Vec<String> = scan.rallies().iter().map(|r| scan.stages[r.start].location.display()).collect();
    let mut unique = firsts.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(firsts.len(), unique.len(), "a rally is split: {firsts:?}");
    let coeur = scan.rallies().into_iter().find(|r| scan.stages[r.start].location.text == "CoeurDeFrance").unwrap();
    assert_eq!(coeur.len(), 5);
}

#[test]
fn written_registry_reads_back() {
    let Some(game) = game() else { return };
    let scan = scan(&game).unwrap();
    let merged = merge_tables(&scan, &|_| true).unwrap();
    let packages: Vec<NewPackage> = merged
        .iter()
        .map(|m| NewPackage {
            rel_path: m.kind.rel_path().to_string(),
            package_id: scan.stock[&m.kind].package_id,
            data: m.data.clone(),
            store_entry: &scan.stock[&m.kind].store_entry,
        })
        .collect();
    let dir = temp_dir("registry");
    write_container(&dir, "pakchunk99-zzzzAcrModsManager_9_P", &packages).unwrap();
    let c = Container::open(&dir.join("pakchunk99-zzzzAcrModsManager_9_P.utoc")).unwrap();
    for m in &merged {
        let entry = c.find_file(m.kind.rel_path()).expect("file in directory index");
        assert_eq!(c.read_chunk(entry).unwrap(), m.data);
        let id = acr_mods_manager::ue::iostore::chunk_id_value(&c.chunk_ids[entry]);
        assert_eq!(id, scan.stock[&m.kind].package_id);
    }
    let header = c.read_container_header().unwrap();
    let ucas = std::fs::metadata(dir.join("pakchunk99-zzzzAcrModsManager_9_P.ucas")).unwrap().len();
    assert_eq!(ucas % 16, 0, "the game reads blocks rounded up to 16 bytes");
    for m in &merged {
        let stock = &scan.stock[&m.kind];
        assert_eq!(header.packages[&stock.package_id].imported_packages, stock.store_entry.imported_packages);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn deleting_a_stage_removes_only_its_files_until_its_registry_is_unused() {
    let Some(game) = game() else { return };
    let scan = scan(&game).unwrap();
    let names = |plan: &acr_mods_manager::scan::DeletePlan| -> Vec<String> {
        plan.files.iter().map(|f| f.file_name().unwrap().to_string_lossy().into_owned()).collect()
    };
    let celle = acr_mods_manager::scan::plan_delete(&scan, &["LrsCelle".to_string()]);
    assert_eq!(names(&celle), ["pakchunk99-zzLrsCelle_P.pak", "pakchunk99-zzLrsCelle_P.ucas", "pakchunk99-zzLrsCelle_P.utoc"]);

    let lrs: Vec<String> = scan.stages.iter().filter(|s| s.key().starts_with("Lrs")).map(|s| s.key()).collect();
    let all_lrs = acr_mods_manager::scan::plan_delete(&scan, &lrs);
    assert!(names(&all_lrs).contains(&"pakchunk99-zzLrsRegistry_2_P.utoc".to_string()));
    assert!(!names(&all_lrs).iter().any(|n| n.starts_with("tossa")));
}

#[test]
fn every_stage_picture_decodes() {
    let Some(game) = game() else { return };
    let scan = scan(&game).unwrap();
    for stage in scan.stages.iter().filter(|s| s.image.is_some()) {
        let (i, package) = stage.image.as_ref().unwrap();
        let m = &scan.mods[*i];
        let img = acr_mods_manager::thumbs::load(&m.dir.join(format!("{}.utoc", m.stem)), package).unwrap();
        assert!(img.width.max(img.height) <= acr_mods_manager::thumbs::MAX_SIDE && img.width > 0);
        assert_eq!(img.rgba.len(), img.width * img.height * 4);
        let first = &img.rgba[..4];
        assert!(img.rgba.chunks(4).any(|p| p != first), "{package} decoded to a flat image");
    }
}
