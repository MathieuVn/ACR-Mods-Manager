//! Decoding cooked `UTexture2D` packages into small RGBA images.
//!
//! The texture object's own properties are unversioned, so instead of decoding them the platform data is located
//! by its signature: the pixel format FName, the skip offset, a 16-byte placeholder, the size, and the pixel format
//! again as an FString.

use anyhow::{Context, Result, bail, ensure};

use super::bin::Reader;
use super::zen::ZenPackage;

const FLAG_SEPARATE_FILE: u32 = 0x100;
const FLAG_OPTIONAL: u32 = 0x800;
const FLAG_MEMORY_MAPPED: u32 = 0x1000;
const PACKED_HAS_OPT_DATA: u32 = 1 << 30;

/// Chunk type of a separately stored payload, for the package's own chunk id.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BulkChunk {
    BulkData = 2,
    OptionalBulkData = 3,
    MemoryMappedBulkData = 4,
}

pub struct Image {
    pub width: usize,
    pub height: usize,
    /// RGBA, 8 bits per channel.
    pub rgba: Vec<u8>,
}

struct Mip {
    width: usize,
    height: usize,
    flags: u32,
    offset: u64,
    size: u64,
}

fn find_platform_data(pkg: &ZenPackage) -> Result<(usize, String)> {
    let data = &pkg.export_data;
    for (index, name) in pkg.names().enumerate().filter(|(_, n)| n.starts_with("PF_")) {
        let mut pattern = (index as u32).to_le_bytes().to_vec();
        pattern.extend_from_slice(&0u32.to_le_bytes());
        let mut expected = ((name.len() + 1) as i32).to_le_bytes().to_vec();
        expected.extend_from_slice(name.as_bytes());
        expected.push(0);
        // FName, int64 skip offset, 16-byte placeholder, SizeX, SizeY, PackedData, then the FString.
        let string_at = 8 + 8 + 16 + 12;
        for pos in (0..data.len().saturating_sub(string_at + expected.len())).filter(|&p| data[p..].starts_with(&pattern)) {
            if data[pos + string_at..].starts_with(&expected) {
                return Ok((pos + 8 + 8 + 16, name.to_string()));
            }
        }
    }
    bail!("no texture platform data found")
}

/// Decodes the mip closest to `max_side` (without going below it when a bigger one exists), then scales it
/// down to fit `max_side`. `read_chunk` returns the package's separately stored payload chunk.
pub fn decode(pkg: &ZenPackage, max_side: usize, read_chunk: &dyn Fn(BulkChunk) -> Result<Vec<u8>>) -> Result<Image> {
    let (start, format) = find_platform_data(pkg)?;
    let data = &pkg.export_data;
    let bulk = pkg.bulk_data();
    let mut r = Reader::at(data, start);
    let _size = (r.i32()?, r.i32()?);
    let packed = r.u32()?;
    r.fstring()?;
    if packed & PACKED_HAS_OPT_DATA != 0 {
        r.take(8)?;
    }
    let _first_mip = r.i32()?;
    let count = r.count(16)?;
    let mut mips = Vec::with_capacity(count);
    for _ in 0..count {
        let index = r.i32()?;
        let entry = *bulk.get(index as usize).with_context(|| format!("bulk data index {index} out of range"))?;
        if entry.flags & FLAG_SEPARATE_FILE == 0 {
            // Inline payload: it follows in the export data.
            r.pos = usize::try_from(entry.offset + entry.size).context("bad inline payload")?;
        }
        let (w, h, _d) = (r.i32()?, r.i32()?, r.i32()?);
        ensure!(w > 0 && h > 0, "invalid mip size {w}x{h}");
        mips.push(Mip { width: w as usize, height: h as usize, flags: entry.flags, offset: entry.offset, size: entry.size });
    }
    ensure!(!mips.is_empty(), "texture has no mips");

    // Mips go from largest to smallest: take the smallest one that is still at least `max_side`.
    let mip = mips.iter().rev().find(|m| m.width.max(m.height) >= max_side).unwrap_or(&mips[0]);
    let payload: Vec<u8>;
    let bytes: &[u8] = if mip.flags & FLAG_SEPARATE_FILE == 0 {
        let start = mip.offset as usize;
        data.get(start..start + mip.size as usize).context("inline mip out of range")?
    } else {
        let kind = if mip.flags & FLAG_OPTIONAL != 0 {
            BulkChunk::OptionalBulkData
        } else if mip.flags & FLAG_MEMORY_MAPPED != 0 {
            BulkChunk::MemoryMappedBulkData
        } else {
            BulkChunk::BulkData
        };
        payload = read_chunk(kind)?;
        let start = mip.offset as usize;
        payload.get(start..start + mip.size as usize).context("mip out of range in bulk chunk")?
    };
    let image = decode_pixels(&format, bytes, mip.width, mip.height)?;
    Ok(downscale(image, max_side))
}

fn decode_pixels(format: &str, data: &[u8], width: usize, height: usize) -> Result<Image> {
    let pixels = width * height;
    let rgba = match format {
        "PF_B8G8R8A8" => {
            ensure!(data.len() >= pixels * 4, "truncated BGRA data");
            data[..pixels * 4].chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect()
        }
        "PF_R8G8B8A8" => {
            ensure!(data.len() >= pixels * 4, "truncated RGBA data");
            data[..pixels * 4].to_vec()
        }
        "PF_G8" => data.iter().take(pixels).flat_map(|&g| [g, g, g, 255]).collect(),
        _ => {
            let mut out = vec![0u32; pixels];
            let result = match format {
                "PF_DXT1" => texture2ddecoder::decode_bc1(data, width, height, &mut out),
                "PF_DXT3" => texture2ddecoder::decode_bc2(data, width, height, &mut out),
                "PF_DXT5" => texture2ddecoder::decode_bc3(data, width, height, &mut out),
                "PF_BC4" => texture2ddecoder::decode_bc4(data, width, height, &mut out),
                "PF_BC5" => texture2ddecoder::decode_bc5(data, width, height, &mut out),
                "PF_BC7" => texture2ddecoder::decode_bc7(data, width, height, &mut out),
                other => bail!("unsupported pixel format {other}"),
            };
            result.map_err(|e| anyhow::anyhow!("decoding {format}: {e}"))?;
            // The decoder writes BGRA words.
            out.iter().flat_map(|p| {
                let [b, g, r, a] = p.to_le_bytes();
                [r, g, b, a]
            }).collect()
        }
    };
    Ok(Image { width, height, rgba })
}

/// Box filter down to fit in `max_side` x `max_side`.
fn downscale(img: Image, max_side: usize) -> Image {
    let factor = img.width.max(img.height).div_ceil(max_side).max(1);
    if factor == 1 {
        return img;
    }
    let (w, h) = (img.width / factor, img.height / factor);
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0u32; 4];
            for dy in 0..factor {
                let row = (y * factor + dy) * img.width;
                for dx in 0..factor {
                    let p = (row + x * factor + dx) * 4;
                    for c in 0..4 {
                        acc[c] += img.rgba[p + c] as u32;
                    }
                }
            }
            let n = (factor * factor) as u32;
            let o = (y * w + x) * 4;
            for c in 0..4 {
                rgba[o + c] = (acc[c] / n) as u8;
            }
        }
    }
    Image { width: w, height: h, rgba }
}
