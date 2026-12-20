//! Little-endian binary reading/writing helpers for Unreal archives.

use anyhow::{Result, bail};

pub struct Reader<'a> {
    pub data: &'a [u8],
    pub pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn at(data: &'a [u8], pos: usize) -> Self {
        Self { data, pos }
    }

    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let Some(end) = self.pos.checked_add(n).filter(|&e| e <= self.data.len()) else {
            bail!("unexpected end of data at offset {} (need {n} bytes of {})", self.pos, self.data.len());
        };
        let s = &self.data[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }

    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    pub fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    pub fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }

    pub fn i64(&mut self) -> Result<i64> {
        Ok(i64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }

    pub fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    pub fn f64(&mut self) -> Result<f64> {
        Ok(f64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }

    /// Element count of a serialized array, checked against the bytes left (`min_elem` bytes per element).
    pub fn count(&mut self, min_elem: usize) -> Result<usize> {
        let n = self.i32()?;
        if n < 0 || (n as usize).saturating_mul(min_elem) > self.remaining() {
            bail!("invalid element count {n} at offset {}", self.pos - 4);
        }
        Ok(n as usize)
    }

    /// `FString`; `None` is the zero-length form (distinct from `Some("")`, which stores a terminator).
    pub fn fstring(&mut self) -> Result<Option<UString>> {
        let len = self.i32()?;
        if len == 0 {
            return Ok(None);
        }
        if len > 0 {
            let bytes = self.take(len as usize)?;
            let body = bytes.strip_suffix(&[0]).unwrap_or(bytes);
            Ok(Some(UString { text: body.iter().map(|&b| b as char).collect(), wide: false }))
        } else {
            let units = len.checked_neg().filter(|&n| n > 0).map(|n| n as usize);
            let Some(units) = units else { bail!("invalid FString length {len}") };
            let bytes = self.take(units * 2)?;
            let mut u: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            if u.last() == Some(&0) {
                u.pop();
            }
            Ok(Some(UString { text: String::from_utf16_lossy(&u), wide: true }))
        }
    }
}

/// An `FString` with the encoding it was stored in, so it is written back byte for byte.
#[derive(Debug, Clone, PartialEq)]
pub struct UString {
    pub text: String,
    pub wide: bool,
}

impl UString {
    pub fn new(text: &str) -> Self {
        Self { text: text.to_string(), wide: text.chars().any(|c| c as u32 > 0x7f) }
    }
}

pub trait WriteExt {
    fn u8(&mut self, v: u8);
    fn u16(&mut self, v: u16);
    fn u32(&mut self, v: u32);
    fn i32(&mut self, v: i32);
    fn u64(&mut self, v: u64);
    fn i64(&mut self, v: i64);
    fn f32(&mut self, v: f32);
    fn f64(&mut self, v: f64);
    fn fstring(&mut self, s: Option<&UString>);
}

impl WriteExt for Vec<u8> {
    fn u8(&mut self, v: u8) {
        self.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.extend_from_slice(&v.to_le_bytes());
    }
    fn i32(&mut self, v: i32) {
        self.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.extend_from_slice(&v.to_le_bytes());
    }
    fn i64(&mut self, v: i64) {
        self.extend_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.extend_from_slice(&v.to_le_bytes());
    }
    fn f64(&mut self, v: f64) {
        self.extend_from_slice(&v.to_le_bytes());
    }
    fn fstring(&mut self, s: Option<&UString>) {
        match s {
            None => self.i32(0),
            Some(s) if s.wide => {
                let units: Vec<u16> = s.text.encode_utf16().collect();
                self.i32(-(units.len() as i32 + 1));
                for u in units {
                    self.u16(u);
                }
                self.u16(0);
            }
            Some(s) => {
                self.i32(s.text.chars().count() as i32 + 1);
                self.extend(s.text.chars().map(|c| c as u8));
                self.u8(0);
            }
        }
    }
}
