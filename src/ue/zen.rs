//! Cooked UE 5.6 Zen packages holding a single export (the menu DataTables): name map access and rebuild.

use std::collections::HashMap;

use anyhow::{Context, Result, ensure};

use super::bin::{Reader, WriteExt};
use super::cityhash::name_hash;

const PACKAGE_FILE_TAG: u32 = 0x9E2A_83C1;
const NAME_HASH_VERSION: u64 = 0xC164_0000;
const SUMMARY_WORDS: usize = 15;
const NAME_MAP_OFFSET: usize = SUMMARY_WORDS * 4;
const EXPORT_MAP_ENTRY_SIZE: usize = 72;

#[derive(Clone)]
struct Name {
    text: String,
    wide: bool,
    hash: u64,
}

#[derive(Clone)]
pub struct ZenPackage {
    summary: [u32; SUMMARY_WORDS],
    names: Vec<Name>,
    original_name_count: usize,
    lookup: HashMap<String, u32>,
    bulk_data_map: Vec<u8>,
    /// Header bytes from the imported public export hashes up to the export data (import/export maps, bundles...).
    header_tail: Vec<u8>,
    /// Serialized data of the single export.
    pub export_data: Vec<u8>,
}

/// `FBulkDataMapEntry`: where a bulk payload lives (inline in the export, or in a separate chunk).
#[derive(Clone, Copy, Debug)]
pub struct BulkData {
    pub offset: u64,
    pub size: u64,
    pub flags: u32,
}

impl ZenPackage {
    pub fn parse(data: &[u8]) -> Result<Self> {
        ensure!(data.len() >= NAME_MAP_OFFSET + 4, "package too small");
        let tag = u32::from_le_bytes(data[data.len() - 4..].try_into().unwrap());
        ensure!(tag == PACKAGE_FILE_TAG, "missing package file tag");
        let mut r = Reader::new(data);
        let mut summary = [0u32; SUMMARY_WORDS];
        for w in &mut summary {
            *w = r.u32()?;
        }
        ensure!(summary[0] == 0, "packages with versioning info are not supported");
        let header_size = summary[1] as usize;
        let imports_hashes_offset = summary[6] as usize;
        let export_map_offset = summary[8] as usize;
        let export_bundles_offset = summary[9] as usize;
        ensure!(
            imports_hashes_offset <= export_map_offset
                && export_map_offset + EXPORT_MAP_ENTRY_SIZE == export_bundles_offset
                && export_bundles_offset <= header_size
                && header_size <= data.len() - 4,
            "expected a package with exactly one export"
        );

        let count = r.u32()? as usize;
        let _string_bytes = r.u32()?;
        if count > 0 {
            ensure!(r.u64()? == NAME_HASH_VERSION, "unexpected name hash version");
        }
        let hashes: Vec<u64> = (0..count).map(|_| r.u64()).collect::<Result<_>>()?;
        let headers: Vec<u16> = (0..count).map(|_| r.take(2).map(|b| u16::from_be_bytes([b[0], b[1]]))).collect::<Result<_>>()?;
        let mut names = Vec::with_capacity(count);
        for (h, hash) in headers.into_iter().zip(hashes) {
            let wide = h & 0x8000 != 0;
            let len = (h & 0x7fff) as usize;
            let text = if wide {
                let units: Vec<u16> = r.take(len * 2)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                String::from_utf16_lossy(&units)
            } else {
                r.take(len)?.iter().map(|&b| b as char).collect()
            };
            names.push(Name { text, wide, hash });
        }
        let pad = r.u64()? as usize;
        r.take(pad)?;
        let bulk_size = r.u64()? as usize;
        let bulk_data_map = r.take(bulk_size)?.to_vec();
        ensure!(r.pos == imports_hashes_offset, "unexpected bytes between the name map and the import hashes");

        let export_data = data[header_size..data.len() - 4].to_vec();
        let serial_size = u64::from_le_bytes(data[export_map_offset + 8..export_map_offset + 16].try_into().unwrap());
        ensure!(serial_size as usize == export_data.len(), "export size does not match the export map");

        let lookup = names.iter().enumerate().map(|(i, n)| (n.text.clone(), i as u32)).rev().collect();
        Ok(Self {
            summary,
            original_name_count: names.len(),
            names,
            lookup,
            bulk_data_map,
            header_tail: data[imports_hashes_offset..header_size].to_vec(),
            export_data,
        })
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.names.iter().map(|n| n.text.as_str())
    }

    pub fn name(&self, index: u32) -> Result<&str> {
        self.names.get(index as usize).map(|n| n.text.as_str()).with_context(|| format!("name index {index} out of range"))
    }

    /// Entries of the bulk data map: (offset, size, flags) of each bulk payload referenced by the export.
    pub fn bulk_data(&self) -> Vec<BulkData> {
        self.bulk_data_map
            .chunks_exact(32)
            .map(|e| BulkData {
                offset: u64::from_le_bytes(e[0..8].try_into().unwrap()),
                size: u64::from_le_bytes(e[16..24].try_into().unwrap()),
                flags: u32::from_le_bytes(e[24..28].try_into().unwrap()),
            })
            .collect()
    }

    /// Index of `text` in the name map, appending it when missing. Matching is exact: name maps can hold
    /// entries that differ only by case, and each must keep its own index.
    pub fn intern(&mut self, text: &str) -> u32 {
        if let Some(&i) = self.lookup.get(text) {
            return i;
        }
        let i = self.names.len() as u32;
        self.names.push(Name { text: text.to_string(), wide: !text.is_ascii(), hash: name_hash(text) });
        self.lookup.insert(text.to_string(), i);
        i
    }

    pub fn serialize(&self) -> Result<Vec<u8>> {
        let mut name_map = Vec::new();
        let mut strings = Vec::new();
        let mut headers = Vec::new();
        for n in &self.names {
            let len = if n.wide {
                let units: Vec<u16> = n.text.encode_utf16().collect();
                units.iter().for_each(|&u| strings.u16(u));
                units.len()
            } else {
                strings.extend(n.text.chars().map(|c| c as u8));
                n.text.chars().count()
            };
            ensure!(len <= 1024, "name too long: {}", n.text);
            headers.extend_from_slice(&((len as u16) | if n.wide { 0x8000 } else { 0 }).to_be_bytes());
        }
        name_map.u32(self.names.len() as u32);
        name_map.u32(strings.len() as u32);
        if !self.names.is_empty() {
            name_map.u64(NAME_HASH_VERSION);
            for n in &self.names {
                name_map.u64(n.hash);
            }
        }
        name_map.extend_from_slice(&headers);
        name_map.extend_from_slice(&strings);

        let after_pad_field = NAME_MAP_OFFSET + name_map.len() + 8;
        let pad = (8 - after_pad_field % 8) % 8;
        let new_imports_offset = after_pad_field + pad + 8 + self.bulk_data_map.len();
        let delta = new_imports_offset as i64 - self.summary[6] as i64;

        // CookedHeaderSize describes the equivalent legacy package; each added name adds one FNameEntrySerialized.
        let added_legacy_bytes: usize = self.names[self.original_name_count..]
            .iter()
            .map(|n| if n.wide { n.text.encode_utf16().count() * 2 + 10 } else { n.text.chars().count() + 9 })
            .sum();

        let mut summary = self.summary;
        summary[1] = (summary[1] as i64 + delta) as u32;
        summary[5] += added_legacy_bytes as u32;
        for w in &mut summary[6..] {
            *w = (*w as i64 + delta) as u32;
        }

        let mut tail = self.header_tail.clone();
        let export_map = (self.summary[8] - self.summary[6]) as usize;
        tail[export_map + 8..export_map + 16].copy_from_slice(&(self.export_data.len() as u64).to_le_bytes());

        let mut out = Vec::with_capacity(new_imports_offset + tail.len() + self.export_data.len() + 4);
        summary.iter().for_each(|&w| out.u32(w));
        out.extend_from_slice(&name_map);
        out.u64(pad as u64);
        out.resize(out.len() + pad, 0);
        out.u64(self.bulk_data_map.len() as u64);
        out.extend_from_slice(&self.bulk_data_map);
        debug_assert_eq!(out.len(), new_imports_offset);
        out.extend_from_slice(&tail);
        out.extend_from_slice(&self.export_data);
        out.u32(PACKAGE_FILE_TAG);
        Ok(out)
    }
}
