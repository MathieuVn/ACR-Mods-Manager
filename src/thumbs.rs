//! Stage pictures, read from the mods' own texture packages.

use std::path::Path;

use anyhow::{Context, Result};

use crate::ue::iostore::{Container, chunk_id, chunk_id_value};
use crate::ue::texture::{self, Image};
use crate::ue::zen::ZenPackage;

/// Longest side of the decoded pictures.
pub const MAX_SIDE: usize = 384;

/// Decodes the texture `package` (`/Game/...`) stored in the container `utoc`.
pub fn load(utoc: &Path, package: &str) -> Result<Image> {
    let container = Container::open(utoc)?;
    let rel = format!("acr/Content/{}.uasset", package.trim_start_matches("/Game/"));
    let entry = container.find_file(&rel).with_context(|| format!("{rel} not found in {}", utoc.display()))?;
    let package_id = chunk_id_value(&container.chunk_ids[entry]);
    let pkg = ZenPackage::parse(&container.read_chunk(entry)?)?;
    texture::decode(&pkg, MAX_SIDE, &|kind| {
        let id = chunk_id(package_id, kind as u8);
        let entry = container.find_chunk(&id).with_context(|| format!("{kind:?} payload of {package} not found"))?;
        container.read_chunk(entry)
    })
    .with_context(|| format!("decoding {package}"))
}
