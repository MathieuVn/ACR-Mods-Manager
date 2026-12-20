//! Reading and writing UE 5.6 IoStore containers (`.utoc` + `.ucas`) and the empty `.pak` stub next to them.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use sha1::{Digest, Sha1};

use super::bin::{Reader, UString, WriteExt};

const TOC_MAGIC: &[u8; 16] = b"-==--==--==--==-";
const TOC_VERSION: u8 = 8;
const TOC_HEADER_SIZE: usize = 144;
const BLOCK_SIZE: u64 = 0x10000;

const FLAG_ENCRYPTED: u8 = 2;
const FLAG_SIGNED: u8 = 4;
const FLAG_INDEXED: u8 = 8;

pub const CHUNK_EXPORT_BUNDLE_DATA: u8 = 1;
pub const CHUNK_CONTAINER_HEADER: u8 = 6;

const CONTAINER_HEADER_MAGIC: u32 = 0x496f_436e; // "IoCn"
const CONTAINER_HEADER_VERSION: u32 = 5;

pub type ChunkId = [u8; 12];

pub fn chunk_id(id: u64, kind: u8) -> ChunkId {
    let mut c = [0u8; 12];
    c[..8].copy_from_slice(&id.to_le_bytes());
    c[11] = kind;
    c
}

pub fn chunk_id_value(c: &ChunkId) -> u64 {
    u64::from_le_bytes(c[..8].try_into().unwrap())
}

#[derive(Clone, Copy)]
struct Block {
    offset: u64,
    compressed: u32,
    uncompressed: u32,
    method: u8,
}

/// An opened container. Only the `.utoc` is read up front; chunk data is read from the `.ucas` on demand.
pub struct Container {
    pub ucas_path: PathBuf,
    pub container_id: u64,
    pub chunk_ids: Vec<ChunkId>,
    offsets: Vec<(u64, u64)>,
    block_size: u64,
    blocks: Vec<Block>,
    methods: Vec<String>,
    /// File paths from the directory index, relative to the game root (`acr/Content/...`), with their TOC entry.
    pub files: Vec<(String, usize)>,
}

impl Container {
    pub fn open(utoc_path: &Path) -> Result<Self> {
        let data = std::fs::read(utoc_path).with_context(|| format!("reading {}", utoc_path.display()))?;
        Self::parse(&data, utoc_path.with_extension("ucas")).with_context(|| format!("parsing {}", utoc_path.display()))
    }

    fn parse(data: &[u8], ucas_path: PathBuf) -> Result<Self> {
        ensure!(data.len() >= TOC_HEADER_SIZE && &data[..16] == TOC_MAGIC, "not a .utoc file");
        let mut r = Reader::at(data, 16);
        let version = r.u8()?;
        ensure!(version == TOC_VERSION, "unsupported .utoc version {version}");
        r.take(3)?;
        let header_size = r.u32()? as usize;
        let entry_count = r.u32()? as usize;
        let block_count = r.u32()? as usize;
        let block_entry_size = r.u32()?;
        let method_count = r.u32()? as usize;
        let method_len = r.u32()? as usize;
        let block_size = r.u32()? as u64;
        let dir_index_size = r.u32()? as usize;
        let partition_count = r.u32()?;
        let container_id = r.u64()?;
        r.take(16)?;
        let flags = r.u8()?;
        r.take(3)?;
        let seeds = r.u32()? as usize;
        let _partition_size = r.u64()?;
        let no_perfect_hash = r.u32()? as usize;
        ensure!(header_size == TOC_HEADER_SIZE && block_entry_size == 12, "unexpected .utoc header layout");
        ensure!(flags & FLAG_ENCRYPTED == 0, "encrypted containers are not supported");
        ensure!(flags & FLAG_SIGNED == 0, "signed containers are not supported");
        ensure!(partition_count <= 1, "multi-partition containers are not supported");
        ensure!(block_size > 0, "invalid compression block size");

        let mut r = Reader::at(data, TOC_HEADER_SIZE);
        let mut chunk_ids = Vec::with_capacity(entry_count);
        for _ in 0..entry_count {
            chunk_ids.push(r.take(12)?.try_into().unwrap());
        }
        let mut offsets = Vec::with_capacity(entry_count);
        for _ in 0..entry_count {
            let e = r.take(10)?;
            let be = |b: &[u8]| b.iter().fold(0u64, |acc, &x| (acc << 8) | x as u64);
            offsets.push((be(&e[..5]), be(&e[5..])));
        }
        r.take((seeds + no_perfect_hash) * 4)?;
        let mut blocks = Vec::with_capacity(block_count);
        for _ in 0..block_count {
            let e = r.take(12)?;
            let le = |b: &[u8]| b.iter().rev().fold(0u64, |acc, &x| (acc << 8) | x as u64);
            blocks.push(Block {
                offset: le(&e[..5]),
                compressed: le(&e[5..8]) as u32,
                uncompressed: le(&e[8..11]) as u32,
                method: e[11],
            });
        }
        let mut methods = vec!["None".to_string()];
        for _ in 0..method_count {
            let raw = r.take(method_len)?;
            let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
            methods.push(String::from_utf8_lossy(&raw[..end]).into_owned());
        }
        let mut files = Vec::new();
        if flags & FLAG_INDEXED != 0 && dir_index_size > 0 {
            files = parse_directory_index(r.take(dir_index_size)?, entry_count)?;
        }
        Ok(Self { ucas_path, container_id, chunk_ids, offsets, block_size, blocks, methods, files })
    }

    pub fn find_chunk(&self, id: &ChunkId) -> Option<usize> {
        self.chunk_ids.iter().position(|c| c == id)
    }

    pub fn find_file(&self, rel_path: &str) -> Option<usize> {
        self.files.iter().find(|(p, _)| p.eq_ignore_ascii_case(rel_path)).map(|&(_, i)| i)
    }

    pub fn read_chunk(&self, entry: usize) -> Result<Vec<u8>> {
        let (offset, len) = self.offsets[entry];
        if len == 0 {
            return Ok(Vec::new());
        }
        let first = (offset / self.block_size) as usize;
        let last = ((offset + len - 1) / self.block_size) as usize;
        ensure!(last < self.blocks.len(), "chunk {entry} points past the compression blocks");
        let mut ucas = File::open(&self.ucas_path).with_context(|| format!("opening {}", self.ucas_path.display()))?;
        let mut out = Vec::with_capacity((last - first + 1) * self.block_size as usize);
        let mut raw = Vec::new();
        let mut extractor = None;
        for b in &self.blocks[first..=last] {
            raw.resize(b.compressed as usize, 0);
            ucas.seek(SeekFrom::Start(b.offset))?;
            ucas.read_exact(&mut raw)?;
            let start = out.len();
            out.resize(start + b.uncompressed as usize, 0);
            match self.methods.get(b.method as usize).map(String::as_str) {
                Some("None") => {
                    ensure!(b.compressed == b.uncompressed, "stored block with mismatched sizes");
                    out[start..].copy_from_slice(&raw);
                }
                Some(m) if m.eq_ignore_ascii_case("oodle") => {
                    let ex = extractor.get_or_insert_with(oozextract::Extractor::new);
                    let n = ex
                        .read_from_slice(&raw, &mut out[start..])
                        .map_err(|e| anyhow::anyhow!("Oodle decompression failed: {e:?}"))?;
                    ensure!(n == b.uncompressed as usize, "Oodle block decompressed to {n} bytes");
                }
                Some(m) => bail!("unsupported compression method {m}"),
                None => bail!("invalid compression method index {}", b.method),
            }
        }
        let skip = (offset - first as u64 * self.block_size) as usize;
        out.drain(..skip);
        out.truncate(len as usize);
        Ok(out)
    }

    pub fn read_container_header(&self) -> Result<ContainerHeader> {
        let entry = self
            .chunk_ids
            .iter()
            .position(|c| c[11] == CHUNK_CONTAINER_HEADER)
            .context("container has no container header chunk")?;
        ContainerHeader::parse(&self.read_chunk(entry)?)
    }
}

fn parse_directory_index(data: &[u8], entry_count: usize) -> Result<Vec<(String, usize)>> {
    const NONE: u32 = u32::MAX;
    let mut r = Reader::new(data);
    let mount = r.fstring()?.map(|s| s.text).unwrap_or_default();
    let n = r.count(16)?;
    let mut dirs = Vec::with_capacity(n);
    for _ in 0..n {
        dirs.push([r.u32()?, r.u32()?, r.u32()?, r.u32()?]);
    }
    let n = r.count(12)?;
    let mut file_entries = Vec::with_capacity(n);
    for _ in 0..n {
        file_entries.push([r.u32()?, r.u32()?, r.u32()?]);
    }
    let n = r.count(4)?;
    let mut strings = Vec::with_capacity(n);
    for _ in 0..n {
        strings.push(r.fstring()?.map(|s| s.text).unwrap_or_default());
    }
    let name = |i: u32| strings.get(i as usize).cloned().context("directory index string out of range");

    let mut files = Vec::new();
    let mut stack = vec![(0u32, String::new())];
    let mut visited = 0usize;
    while let Some((d, prefix)) = stack.pop() {
        visited += 1;
        ensure!(visited <= dirs.len(), "directory index has a cycle");
        let [dname, child, sibling, first_file] = *dirs.get(d as usize).context("directory index out of range")?;
        let path = if dname == NONE { prefix.clone() } else { format!("{prefix}{}/", name(dname)?) };
        let mut f = first_file;
        let mut guard = 0;
        while f != NONE {
            let [fname, next, user] = *file_entries.get(f as usize).context("file index out of range")?;
            ensure!((user as usize) < entry_count, "file entry points past the TOC");
            files.push((normalize_path(&format!("{mount}{path}{}", name(fname)?)), user as usize));
            f = next;
            guard += 1;
            ensure!(guard <= file_entries.len(), "file list has a cycle");
        }
        if sibling != NONE {
            stack.push((sibling, prefix));
        }
        if child != NONE {
            stack.push((child, path));
        }
    }
    Ok(files)
}

/// `../../../acr/Content/X` -> `acr/Content/X`.
fn normalize_path(p: &str) -> String {
    let mut s = p.replace('\\', "/");
    while let Some(rest) = s.strip_prefix("../") {
        s = rest.to_string();
    }
    s.trim_start_matches('/').to_string()
}

/// `acr/Content/X/Y.umap` -> `/Game/X/Y` (None for files outside `acr/Content`).
pub fn package_name_from_path(rel: &str) -> Option<String> {
    let rest = rel.get(..12).filter(|p| p.eq_ignore_ascii_case("acr/Content/")).map(|_| &rel[12..])?;
    let stem = rest.rsplit_once('.').map_or(rest, |(s, _)| s);
    Some(format!("/Game/{stem}"))
}

/// Per-package entry of the container header (UE 5.6, version `NoExportInfo` or later).
#[derive(Clone, Debug, Default)]
pub struct StoreEntry {
    pub imported_packages: Vec<u64>,
    pub shader_map_hashes: Vec<[u8; 20]>,
}

pub struct ContainerHeader {
    pub packages: HashMap<u64, StoreEntry>,
}

impl ContainerHeader {
    fn parse(data: &[u8]) -> Result<Self> {
        let mut r = Reader::new(data);
        ensure!(r.u32()? == CONTAINER_HEADER_MAGIC, "bad container header magic");
        let version = r.u32()?;
        ensure!(version == CONTAINER_HEADER_VERSION, "unsupported container header version {version}");
        r.u64()?;
        let n = r.count(8)?;
        let mut ids = Vec::with_capacity(n);
        for _ in 0..n {
            ids.push(r.u64()?);
        }
        let len = r.count(1)?;
        let entries = r.take(len)?;
        ensure!(entries.len() >= n * 16, "store entries too short");
        let view = |pos: usize, elem: usize| -> Result<&[u8]> {
            let mut vr = Reader::at(entries, pos);
            let count = vr.u32()? as usize;
            let offset = vr.u32()? as usize;
            if count == 0 {
                return Ok(&[]);
            }
            let start = pos + offset;
            entries.get(start..start + count * elem).context("store entry array out of range")
        };
        let mut packages = HashMap::with_capacity(n);
        for (i, id) in ids.into_iter().enumerate() {
            let imported = view(i * 16, 8)?.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect();
            let shaders = view(i * 16 + 8, 20)?.chunks_exact(20).map(|c| c.try_into().unwrap()).collect();
            packages.insert(id, StoreEntry { imported_packages: imported, shader_map_hashes: shaders });
        }
        Ok(Self { packages })
    }
}

fn write_container_header(container_id: u64, packages: &[(u64, &StoreEntry)]) -> Vec<u8> {
    let mut sorted: Vec<_> = packages.to_vec();
    sorted.sort_by_key(|(id, _)| *id);
    let n = sorted.len();
    let mut entries = vec![0u8; n * 16];
    for (i, (_, e)) in sorted.iter().enumerate() {
        let mut put_view = |field: usize, count: usize, bytes: Vec<u8>| {
            let pos = i * 16 + field;
            if count > 0 {
                let offset = entries.len() - pos;
                entries[pos..pos + 4].copy_from_slice(&(count as u32).to_le_bytes());
                entries[pos + 4..pos + 8].copy_from_slice(&(offset as u32).to_le_bytes());
                entries.extend_from_slice(&bytes);
            }
        };
        put_view(0, e.imported_packages.len(), e.imported_packages.iter().flat_map(|p| p.to_le_bytes()).collect());
        put_view(8, e.shader_map_hashes.len(), e.shader_map_hashes.concat());
    }
    let mut out = Vec::new();
    out.u32(CONTAINER_HEADER_MAGIC);
    out.u32(CONTAINER_HEADER_VERSION);
    out.u64(container_id);
    out.i32(n as i32);
    for (id, _) in &sorted {
        out.u64(*id);
    }
    out.i32(entries.len() as i32);
    out.extend_from_slice(&entries);
    out.i32(0); // optional segment package ids
    out.i32(0); // optional segment store entries
    out.u32(0); // redirects name map
    out.i32(0); // localized packages
    out.i32(0); // package redirects
    // Soft package references: serial info (offset, size) followed by an empty block.
    let offset = out.len() as i64 + 16;
    out.i64(offset);
    out.i64(4);
    out.u32(0);
    out
}

/// A package to store in a new container.
pub struct NewPackage<'a> {
    /// Path relative to the game root, e.g. `acr/Content/Data/.../DT_Tracks.uasset`.
    pub rel_path: String,
    pub package_id: u64,
    pub data: Vec<u8>,
    pub store_entry: &'a StoreEntry,
}

#[derive(Default)]
struct DirIndexBuilder {
    dirs: Vec<[u32; 4]>,
    files: Vec<[u32; 3]>,
    strings: Vec<String>,
}

impl DirIndexBuilder {
    const NONE: u32 = u32::MAX;

    fn new() -> Self {
        Self { dirs: vec![[Self::NONE; 4]], ..Default::default() }
    }

    fn string(&mut self, s: &str) -> u32 {
        match self.strings.iter().position(|x| x == s) {
            Some(i) => i as u32,
            None => {
                self.strings.push(s.to_string());
                (self.strings.len() - 1) as u32
            }
        }
    }

    fn add(&mut self, rel_path: &str, toc_entry: u32) {
        let mut parts: Vec<&str> = rel_path.split('/').collect();
        let file = parts.pop().unwrap();
        let mut dir = 0usize;
        for part in parts {
            let name = self.string(part);
            let mut child = self.dirs[dir][1];
            let mut last = Self::NONE;
            while child != Self::NONE && self.dirs[child as usize][0] != name {
                last = child;
                child = self.dirs[child as usize][2];
            }
            if child == Self::NONE {
                child = self.dirs.len() as u32;
                self.dirs.push([name, Self::NONE, Self::NONE, Self::NONE]);
                if last == Self::NONE {
                    self.dirs[dir][1] = child;
                } else {
                    self.dirs[last as usize][2] = child;
                }
            }
            dir = child as usize;
        }
        let name = self.string(file);
        let idx = self.files.len() as u32;
        self.files.push([name, Self::NONE, toc_entry]);
        let mut f = self.dirs[dir][3];
        if f == Self::NONE {
            self.dirs[dir][3] = idx;
        } else {
            while self.files[f as usize][1] != Self::NONE {
                f = self.files[f as usize][1];
            }
            self.files[f as usize][1] = idx;
        }
    }

    fn serialize(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.fstring(Some(&UString::new("../../../")));
        out.i32(self.dirs.len() as i32);
        for d in &self.dirs {
            d.iter().for_each(|&v| out.u32(v));
        }
        out.i32(self.files.len() as i32);
        for f in &self.files {
            f.iter().for_each(|&v| out.u32(v));
        }
        out.i32(self.strings.len() as i32);
        for s in &self.strings {
            out.fstring(Some(&UString::new(s)));
        }
        out
    }
}

/// Writes `<dir>/<stem>.{utoc,ucas,pak}`: an uncompressed, indexed container holding `packages`.
/// Files are written under temporary names first and renamed once all three are complete.
pub fn write_container(dir: &Path, stem: &str, packages: &[NewPackage]) -> Result<()> {
    let container_id = super::cityhash::ue_id(stem);
    let header_pairs: Vec<(u64, &StoreEntry)> = packages.iter().map(|p| (p.package_id, p.store_entry)).collect();
    let header_chunk = write_container_header(container_id, &header_pairs);

    let mut chunks: Vec<(ChunkId, &[u8])> =
        packages.iter().map(|p| (chunk_id(p.package_id, CHUNK_EXPORT_BUNDLE_DATA), p.data.as_slice())).collect();
    chunks.push((chunk_id(container_id, CHUNK_CONTAINER_HEADER), &header_chunk));

    let mut dir_index = DirIndexBuilder::new();
    for (i, p) in packages.iter().enumerate() {
        dir_index.add(&p.rel_path, i as u32);
    }
    let dir_index = dir_index.serialize();

    let mut ucas = Vec::new();
    let mut offsets = Vec::new();
    let mut blocks = Vec::new();
    for (_, data) in &chunks {
        offsets.push(((blocks.len() as u64) * BLOCK_SIZE, data.len() as u64));
        for piece in data.chunks(BLOCK_SIZE as usize) {
            blocks.push((ucas.len() as u64, piece.len() as u32));
            ucas.extend_from_slice(piece);
            // The engine reads every block rounded up to 16 bytes (the AES block size), even when unencrypted:
            // a short final block makes it read past the end of the file and drop the whole container.
            ucas.resize(ucas.len().next_multiple_of(16), 0);
        }
    }

    let mut toc = Vec::new();
    toc.extend_from_slice(TOC_MAGIC);
    toc.extend_from_slice(&[TOC_VERSION, 0, 0, 0]);
    toc.u32(TOC_HEADER_SIZE as u32);
    toc.u32(chunks.len() as u32);
    toc.u32(blocks.len() as u32);
    toc.u32(12);
    toc.u32(0); // compression method names
    toc.u32(32);
    toc.u32(BLOCK_SIZE as u32);
    toc.u32(dir_index.len() as u32);
    toc.u32(1); // partitions
    toc.u64(container_id);
    toc.extend_from_slice(&[0; 16]); // encryption key guid
    toc.extend_from_slice(&[FLAG_INDEXED, 0, 0, 0]);
    toc.u32(0); // perfect hash seeds
    toc.u64(u64::MAX); // partition size
    toc.u32(0); // chunks without perfect hash
    toc.u32(0);
    toc.extend_from_slice(&[0; 40]);
    debug_assert_eq!(toc.len(), TOC_HEADER_SIZE);
    for (id, _) in &chunks {
        toc.extend_from_slice(id);
    }
    for &(offset, len) in &offsets {
        toc.extend_from_slice(&offset.to_be_bytes()[3..]);
        toc.extend_from_slice(&len.to_be_bytes()[3..]);
    }
    for &(offset, size) in &blocks {
        toc.extend_from_slice(&offset.to_le_bytes()[..5]);
        toc.extend_from_slice(&size.to_le_bytes()[..3]);
        toc.extend_from_slice(&size.to_le_bytes()[..3]);
        toc.u8(0);
    }
    toc.extend_from_slice(&dir_index);
    for (_, data) in &chunks {
        toc.extend_from_slice(&blake3::hash(data).as_bytes()[..20]);
        toc.extend_from_slice(&[0; 4]); // flags + padding
    }

    let outputs = [("utoc", toc), ("ucas", ucas), ("pak", pak_stub())];
    let tmp = |ext: &str| dir.join(format!("{stem}.{ext}.tmp"));
    for (ext, bytes) in &outputs {
        let mut f = File::create(tmp(ext)).with_context(|| format!("creating {}", tmp(ext).display()))?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    for (ext, _) in &outputs {
        let dest = dir.join(format!("{stem}.{ext}"));
        std::fs::rename(tmp(ext), &dest).with_context(|| format!("replacing {}", dest.display()))?;
    }
    Ok(())
}

/// The `.pak` that sits next to an IoStore container: an empty pak (version 11) with mount point `../../../`.
pub fn pak_stub() -> Vec<u8> {
    const PATH_HASH_INDEX: [u8; 8] = [0; 8];
    const FULL_DIR_INDEX: [u8; 4] = [0; 4];
    const INDEX_SIZE: u64 = 0x72;

    let mut index = Vec::new();
    index.fstring(Some(&UString::new("../../../")));
    index.u32(0); // entries
    index.u64(0); // path hash seed
    index.u32(1);
    index.u64(INDEX_SIZE);
    index.u64(PATH_HASH_INDEX.len() as u64);
    index.extend_from_slice(&Sha1::digest(PATH_HASH_INDEX));
    index.u32(1);
    index.u64(INDEX_SIZE + PATH_HASH_INDEX.len() as u64);
    index.u64(FULL_DIR_INDEX.len() as u64);
    index.extend_from_slice(&Sha1::digest(FULL_DIR_INDEX));
    index.u32(0); // encoded entries size
    index.u32(0); // unencoded entries
    debug_assert_eq!(index.len() as u64, INDEX_SIZE);

    let mut out = index.clone();
    out.extend_from_slice(&PATH_HASH_INDEX);
    out.extend_from_slice(&FULL_DIR_INDEX);
    out.extend_from_slice(&[0; 16]); // encryption key guid
    out.u8(0); // encrypted index
    out.u32(0x5A6F_12E1);
    out.u32(11);
    out.u64(0);
    out.u64(INDEX_SIZE);
    out.extend_from_slice(&Sha1::digest(&index));
    out.extend_from_slice(&[0; 5 * 32]);
    out
}
