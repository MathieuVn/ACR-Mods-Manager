//! Checks against the local ACR install (skipped when the game is not installed).

use std::path::{Path, PathBuf};

use acr_mods_manager::ue::iostore::Container;
use acr_mods_manager::ue::tables::TableKind;
use acr_mods_manager::ue::uprops::DataTable;
use acr_mods_manager::ue::zen::ZenPackage;

fn paks() -> Option<PathBuf> {
    let p = PathBuf::from(r"C:/Program Files (x86)/Steam/steamapps/common/Assetto Corsa Rally/acr/Content/Paks");
    p.is_dir().then_some(p)
}

fn utocs(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            utocs(&p, out);
        } else if p.extension().is_some_and(|x| x == "utoc") {
            out.push(p);
        }
    }
}

#[test]
fn menu_tables_round_trip_byte_for_byte() {
    let Some(paks) = paks() else { return };
    let mut files = Vec::new();
    utocs(&paks, &mut files);
    let mut checked = 0;
    for utoc in files {
        let c = Container::open(&utoc).unwrap();
        for kind in TableKind::ALL {
            let Some(entry) = c.find_file(kind.rel_path()) else { continue };
            let data = c.read_chunk(entry).unwrap();
            let pkg = ZenPackage::parse(&data).unwrap();
            assert_eq!(pkg.serialize().unwrap(), data, "{} {:?} package", utoc.display(), kind);
            let table = DataTable::decode(&pkg, kind.schema())
                .unwrap_or_else(|e| panic!("{} {:?}: {e:#}", utoc.display(), kind));
            let mut copy = pkg.clone();
            table.encode_into(&mut copy);
            assert!(copy.export_data == pkg.export_data, "{} {:?} rows", utoc.display(), kind);
            checked += 1;
        }
    }
    assert!(checked >= 9 + 6, "only {checked} tables found");
}
