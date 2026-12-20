use std::io::Write;
use std::path::{Path, PathBuf};

use acr_mods_manager::import::import_zip;

fn temp_game(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("acrmm-import-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("acr/Content/Paks")).unwrap();
    d
}

fn make_zip(path: &Path, files: &[(&str, &[u8])]) {
    let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, data) in files {
        z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(data).unwrap();
    }
    z.finish().unwrap();
}

#[test]
fn mods_in_subfolders_are_extracted_flat_into_mods() {
    let game = temp_game("nested");
    let zip = game.join("stage.zip");
    make_zip(
        &zip,
        &[
            ("My Stage v1/readme.txt", b"hi"),
            ("My Stage v1/Paks/~mods/zzMyStage_P.utoc", b"toc"),
            ("My Stage v1/Paks/~mods/zzMyStage_P.ucas", b"cas"),
            ("My Stage v1/Paks/~mods/zzMyStage_P.pak", b"pak"),
            ("Other/zzOnlyToc_P.utoc", b"x"),
            ("Bad/pakchunk1-Windows.utoc", b"x"),
            ("Bad/pakchunk1-Windows.ucas", b"x"),
        ],
    );
    let report = import_zip(&zip, &game, &|_, _| {}).unwrap();
    assert_eq!(report.installed, vec!["zzMyStage_P".to_string()]);
    assert_eq!(report.skipped.len(), 2);
    let mods = game.join("acr/Content/Paks/~mods");
    assert_eq!(std::fs::read(mods.join("zzMyStage_P.utoc")).unwrap(), b"toc");
    assert_eq!(std::fs::read(mods.join("zzMyStage_P.ucas")).unwrap(), b"cas");
    assert!(!game.join("acr/Content/Paks/pakchunk1-Windows.utoc").exists());
    std::fs::remove_dir_all(game).unwrap();
}

#[test]
fn update_replaces_the_existing_copy_where_it_lives() {
    let game = temp_game("update");
    let paks = game.join("acr/Content/Paks");
    std::fs::write(paks.join("tossa_P.utoc"), b"old").unwrap();
    let zip = game.join("tossa.zip");
    make_zip(&zip, &[("tossa_P.utoc", b"new"), ("tossa_P.ucas", b"cas")]);
    import_zip(&zip, &game, &|_, _| {}).unwrap();
    assert_eq!(std::fs::read(paks.join("tossa_P.utoc")).unwrap(), b"new");
    assert!(paks.join("tossa_P.pak").exists(), "missing .pak is generated");
    assert!(!paks.join("~mods/tossa_P.utoc").exists());
    std::fs::remove_dir_all(game).unwrap();
}

#[test]
fn archive_without_mods_is_rejected() {
    let game = temp_game("empty");
    let zip = game.join("empty.zip");
    make_zip(&zip, &[("readme.txt", b"hi")]);
    assert!(import_zip(&zip, &game, &|_, _| {}).is_err());
    std::fs::remove_dir_all(game).unwrap();
}
