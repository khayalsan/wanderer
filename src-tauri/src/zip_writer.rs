//! Shared bounded classic ZIP encoder for already validated regular-file bytes.
use std::{fs::File, io::{Seek, Write}};
use flate2::{write::DeflateEncoder, Compression};

pub(crate) const MAX_FILES: usize = 32;
pub(crate) const MAX_EACH: u64 = 16 * 1024 * 1024;
pub(crate) const MAX_TOTAL: u64 = 64 * 1024 * 1024;
pub(crate) struct Input { pub(crate) name: String, pub(crate) bytes: Vec<u8> }
struct Written { name: String, offset: u32, crc: u32, compressed: u32, size: u32 }

fn u16_to(file: &mut File, value: u16) -> Result<(), String> { file.write_all(&value.to_le_bytes()).map_err(|_| "ZIP write failed".into()) }
fn u32_to(file: &mut File, value: u32) -> Result<(), String> { file.write_all(&value.to_le_bytes()).map_err(|_| "ZIP write failed".into()) }
fn position(file: &mut File) -> Result<u32, String> {
    file.stream_position().ok().and_then(|value| u32::try_from(value).ok()).ok_or("ZIP exceeds classic format limits".into())
}

pub(crate) fn write_zip(output: &mut File, inputs: Vec<Input>) -> Result<(), String> {
    let mut written = Vec::with_capacity(inputs.len());
    for input in inputs {
        let offset = position(output)?;
        let name = input.name.as_bytes();
        let name_len = u16::try_from(name.len()).map_err(|_| "File name is too long")?;
        u32_to(output, 0x0403_4b50)?; u16_to(output, 20)?; u16_to(output, 0x0808)?; u16_to(output, 8)?;
        u16_to(output, 0)?; u16_to(output, 0)?; u32_to(output, 0)?; u32_to(output, 0)?; u32_to(output, 0)?;
        u16_to(output, name_len)?; u16_to(output, 0)?;
        output.write_all(name).map_err(|_| "ZIP write failed")?;
        let start = position(output)?;
        let mut encoder = DeflateEncoder::new(&mut *output, Compression::default());
        encoder.write_all(&input.bytes).map_err(|_| "ZIP compression failed")?;
        encoder.finish().map_err(|_| "ZIP compression failed")?;
        let compressed = position(output)?.checked_sub(start).ok_or("ZIP size is invalid")?;
        let size = u32::try_from(input.bytes.len()).map_err(|_| "File exceeds classic ZIP limits")?;
        let crc = crc32fast::hash(&input.bytes);
        u32_to(output, 0x0807_4b50)?; u32_to(output, crc)?; u32_to(output, compressed)?; u32_to(output, size)?;
        written.push(Written { name: input.name, offset, crc, compressed, size });
    }
    let directory_start = position(output)?;
    for item in &written {
        u32_to(output, 0x0201_4b50)?; u16_to(output, 0x0314)?; u16_to(output, 20)?;
        u16_to(output, 0x0808)?; u16_to(output, 8)?; u16_to(output, 0)?; u16_to(output, 0)?;
        u32_to(output, item.crc)?; u32_to(output, item.compressed)?; u32_to(output, item.size)?;
        u16_to(output, item.name.len() as u16)?; u16_to(output, 0)?; u16_to(output, 0)?;
        u16_to(output, 0)?; u16_to(output, 0)?; u32_to(output, 0o100600 << 16)?; u32_to(output, item.offset)?;
        output.write_all(item.name.as_bytes()).map_err(|_| "ZIP write failed")?;
    }
    let directory_size = position(output)?.checked_sub(directory_start).ok_or("ZIP directory is invalid")?;
    u32_to(output, 0x0605_4b50)?; u16_to(output, 0)?; u16_to(output, 0)?;
    u16_to(output, written.len() as u16)?; u16_to(output, written.len() as u16)?;
    u32_to(output, directory_size)?; u32_to(output, directory_start)?; u16_to(output, 0)?;
    output.sync_all().map_err(|_| "ZIP staging write failed".to_owned())
}
