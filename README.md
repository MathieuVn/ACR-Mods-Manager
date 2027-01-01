![ACR Mods Manager](assets/banner.png)

# ACR Mods Manager

Lets several custom stage mods for Assetto Corsa Rally (0.7, UE 5.6) show up in the game at the same time.

## Why

The stage menu comes from a few game DataTables (`DT_Tracks`, `DT_TracksVariants`, `DT_TracksLocations`,
`DT_Levels`, ...). A mod can only add its stages by shipping a full copy of those tables, and when several mods do,
the game reads only the copy with the highest pak order (`_<n>_P` gives `(n + 1) * 100`, plain `_P` gives 200).
Every other mod's stages disappear from the menu.

The app reads every mod's copy, keeps the rows each one adds, and writes one merged registry
(`~mods/pakchunk99-zzzzAcrModsManager_<n>_P`) whose order is above all of them. Other mods' files are never modified.

## Install

Download `ACR-Mods-Manager-<version>-setup.exe` (installer) or the portable zip from the
[Releases](../../releases) page. The exe is not code-signed, so Windows SmartScreen may ask for confirmation
("More info" → "Run anyway").

The app checks GitHub for a newer release at startup (⚙ menu: turn it off, or check now). An installed copy can
download and run the new installer in one click; the portable version links to the release page.

## Use

- The game folder is found through Steam; use **Change…** otherwise.
- Every stage found in `Paks` and `Paks/~mods` (including subfolders) is listed under its rally, with its picture,
  variants, length and country. Click a rally to show or hide its stages. The picture is the rally plate, or the
  stage's own backdrop or map when the mod ships no plate; hover it to see it larger. A stage whose level files are
  not installed (deleted, or never shipped) is not listed and is left out of the menu.
- Uncheck a stage to leave it out of the menu, or a rally's box for all its stages. Its files stay on disk.
- A stage installed twice under the same rally and stage name is reported: **Replace** deletes the older copy,
  **Keep both** keeps them side by side and is not asked again.
- Rally weekend calendars a mod adds stay in the menu as long as every stage they drive is installed and checked.
- **Delete** removes a stage's files. Stages packed in the same container go with it (the dialog lists them), as does
  another tool's registry once none of its stages is left.
- Drop `.zip` files on the window (or **Install from zip…**) to install the mods they contain, at any depth. A
  mod already installed is replaced where it is.
- **Install / rebuild registry** writes the merged registry. Run it again after adding or removing mods, after
  changing checkboxes, and after a game update.
- The sun / moon button switches between dark and light mode.

Close the game first: its pak files are locked while it runs.

## Build

```
cargo build --release
cargo test --release
```

Tests in `tests/` read the local game install (when present) but only write to temporary folders.

The installer is built with [Inno Setup](https://jrsoftware.org/isinfo.php):
`ISCC.exe /DAppVersion=<version> installer\acr-mods-manager.iss` (output in `dist/`).

## Release

Bump `version` in `Cargo.toml`, commit, then push a matching tag (`git tag v1.2.3 && git push origin v1.2.3`).
The `Release` workflow tests, builds, and publishes the installer (alone, and zipped with `installer/README.txt`
and its French version `installer/LISEZMOI.txt`) and the portable zip as a GitHub release.

## Limits

- The row layouts are those of ACR 0.7. If a game update changes them, the app stops with a "table layout changed"
  error instead of writing a broken registry.
- Rows a mod changes in the stock tables (as opposed to rows it adds) are not carried over.
