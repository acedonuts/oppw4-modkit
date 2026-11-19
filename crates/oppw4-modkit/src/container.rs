use std::{fs, io::Read, path::Path};

use flate2::read::ZlibDecoder;

pub const LINKDATA_MAGIC: u32 = 0x0007_7df9;
const TABLE_OFFSET: usize = 0x10;
const RECORD_SIZE: usize = 0x10;
const OFFSET_GRANULARITY: usize = 0x100;

#[derive(Clone, Debug)]
pub struct EntryInfo {
    pub index: usize,
    pub data_offset: usize,
    pub compressed_span: usize,
    pub uncompressed_size: usize,
}

pub struct LinkData {
    bytes: Vec<u8>,
    entries: Vec<EntryInfo>,
}

impl LinkData {
    pub fn open(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|error| {
            format!(
                "failed to read LINKDATA path={} error={error}",
                path.display()
            )
        })?;
        Self::from_bytes(bytes)
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, String> {
        let entries = parse_table(&bytes)?;
        Ok(Self { bytes, entries })
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entry(&self, index: usize) -> Result<Vec<u8>, String> {
        let info = self
            .entries
            .get(index)
            .ok_or_else(|| format!("entry {index} out of bounds, count={}", self.entries.len()))?;
        inflate_entry(&self.bytes, info)
    }
}

fn parse_table(bytes: &[u8]) -> Result<Vec<EntryInfo>, String> {
    if bytes.len() < TABLE_OFFSET || read_u32(bytes, 0)? != LINKDATA_MAGIC {
        return Err("invalid LINKDATA header".to_string());
    }
    let count = read_u32(bytes, 4)? as usize;
    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        let table_offset = TABLE_OFFSET + index * RECORD_SIZE;
        if table_offset + RECORD_SIZE > bytes.len() {
            return Err(format!("truncated LINKDATA table at entry {index}"));
        }
        entries.push(EntryInfo {
            index,
            data_offset: read_u32(bytes, table_offset)? as usize * OFFSET_GRANULARITY,
            compressed_span: read_u32(bytes, table_offset + 0x08)? as usize,
            uncompressed_size: read_u32(bytes, table_offset + 0x0c)? as usize,
        });
    }
    Ok(entries)
}

fn inflate_entry(bytes: &[u8], entry: &EntryInfo) -> Result<Vec<u8>, String> {
    if entry.uncompressed_size == 0 || entry.uncompressed_size == entry.compressed_span {
        let end = entry.data_offset + entry.compressed_span;
        return bytes
            .get(entry.data_offset..end)
            .map(|payload| payload.to_vec())
            .ok_or_else(|| format!("entry {} out of bounds", entry.index));
    }

    let block_uncompressed = read_u32(bytes, entry.data_offset)? as usize;
    let expected = entry.uncompressed_size.min(block_uncompressed);
    let mut cursor = entry.data_offset + 4;
    let mut output = Vec::with_capacity(expected);
    while output.len() < expected {
        let compressed_size = read_u32(bytes, cursor)? as usize;
        cursor += 4;
        let end = cursor + compressed_size;
        let chunk = bytes
            .get(cursor..end)
            .ok_or_else(|| format!("entry {} truncated zlib chunk", entry.index))?;
        ZlibDecoder::new(chunk)
            .read_to_end(&mut output)
            .map_err(|error| format!("entry {} inflate failed: {error}", entry.index))?;
        cursor = end;
    }
    output.truncate(expected);
    Ok(output)
}

pub fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, String> {
    let Some(raw) = bytes.get(offset..offset + 4) else {
        return Err(format!("read_u32 out of bounds at 0x{offset:x}"));
    };
    Ok(u32::from_le_bytes(raw.try_into().unwrap()))
}

pub fn read_uint(bytes: &[u8], offset: usize, width: usize) -> Result<u32, String> {
    let Some(raw) = bytes.get(offset..offset + width) else {
        return Err(format!(
            "read of {width} bytes out of bounds at 0x{offset:x}"
        ));
    };
    Ok(raw
        .iter()
        .rev()
        .fold(0u32, |value, byte| (value << 8) | u32::from(*byte)))
}

pub fn uint_bytes(value: u32, width: usize) -> Result<Vec<u8>, String> {
    if width < 4 && value >> (width * 8) != 0 {
        return Err(format!("value 0x{value:x} does not fit in {width} bytes"));
    }
    Ok(value.to_le_bytes()[..width].to_vec())
}
