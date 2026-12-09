use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use sha2::{Digest, Sha256};

use super::cipher::SaveCipher;
use super::packing::{lz4_compress, lz4_decompress, save_tag};
use crate::i18n::tr;

const ASAV_HEADER: usize = 368;
const TAG: usize = 32;
const SIDE_HEADER: usize = 296;
const JSAV_LIMIT: usize = 16 * 1024 * 1024;
const SLOT_LIMIT: usize = 32 * 1024 * 1024;
const MANIFEST_LIMIT: usize = 1024 * 1024;
const VISS: &[u8; 8] = b"VISTOR01";

pub(super) fn invalid() -> String {
    tr("Kayıt verisi eksik veya biçimi desteklenmiyor.").to_owned()
}

fn failed() -> String {
    tr("Kayıt dosyasının bütünlüğü doğrulanamadı.").to_owned()
}

pub(super) fn read_limited(path: &Path, cap: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| f.take(cap as u64 + 1).read_to_end(&mut bytes))
        .map_err(|error| super::path_error(path, error))?;
    if bytes.len() > cap {
        return Err(invalid());
    }
    Ok(bytes)
}

pub(super) fn word(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

pub(super) fn put_word(bytes: &mut [u8], at: usize, value: usize) {
    bytes[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
}

fn push_word(bytes: &mut Vec<u8>, value: usize) {
    bytes.extend((value as u32).to_le_bytes());
}

fn take_counted<'a>(rest: &mut &'a [u8], cap: usize) -> Option<&'a [u8]> {
    let (length, tail) = rest.split_first_chunk::<4>()?;
    let length = u32::from_le_bytes(*length) as usize;
    if length > cap {
        return None;
    }
    let (value, tail) = tail.split_at_checked(length)?;
    *rest = tail;
    Some(value)
}

fn joaat(bytes: &[u8], seed: u32) -> u32 {
    let mut hash = seed;
    for &byte in bytes {
        hash = hash.wrapping_add((byte as i8 as i32) as u32);
        hash = hash.wrapping_add(hash << 10);
        hash ^= hash >> 6;
    }
    hash = hash.wrapping_add(hash << 3);
    hash ^= hash >> 11;
    hash.wrapping_add(hash << 15)
}

pub(super) fn hash_name(name: &str) -> u32 {
    joaat(name.as_bytes(), 0)
}

fn asav_checksum(header: &[u8]) -> u32 {
    let mut copy: [u8; ASAV_HEADER] = header[..ASAV_HEADER].try_into().unwrap();
    copy[352..356].fill(0);
    joaat(&copy, 0x4bf672ed)
}

fn companion(data: &[u8], previous: &[u8]) -> Vec<u8> {
    let mut bytes = previous.to_owned();
    put_word(&mut bytes, 0, 6);
    put_word(&mut bytes, 4, data.len());
    put_word(&mut bytes, 8, joaat(data, 0) as usize);
    bytes[16..24].copy_from_slice(&data[32..40]);
    bytes[24..28].copy_from_slice(&data[340..344]);
    bytes[28..36].copy_from_slice(&data[24..32]);
    bytes[36..292].copy_from_slice(&data[40..296]);
    let hash = [16..24, 36..292, 24..28, 28..32, 32..36, 8..12]
        .into_iter()
        .fold(0, |state, range| joaat(&bytes[range], state));
    put_word(&mut bytes, 12, hash as usize);
    bytes
}

pub(super) fn manifest_names(bytes: &[u8]) -> Option<Vec<&str>> {
    let mut rest = bytes;
    let mut names = Vec::new();
    while !rest.is_empty() && names.len() < 258 {
        names.push(std::str::from_utf8(take_counted(&mut rest, 65536)?).ok()?);
    }
    (rest.is_empty() && names.len() >= 2).then_some(names)
}

#[derive(PartialEq, Eq)]
pub(super) struct SlotData {
    manifest: Vec<u8>,
    blobs: Vec<Vec<u8>>,
    data_index: usize,
    header_index: usize,
}

impl SlotData {
    fn new(manifest: Vec<u8>, blobs: Vec<Vec<u8>>) -> Result<Self, String> {
        let names = manifest_names(&manifest).ok_or_else(invalid)?;
        let labels = &names[2..];
        if labels.len() != blobs.len()
            || labels
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len()
                != labels.len()
        {
            return Err(invalid());
        }
        let data_index = labels
            .iter()
            .position(|&label| label == "Save Game Data")
            .ok_or_else(invalid)?;
        let header_index = labels
            .iter()
            .position(|&label| label == "Save Game Header")
            .ok_or_else(invalid)?;
        let data = &blobs[data_index];
        let header = &blobs[header_index];
        if data.len() < ASAV_HEADER + 16 + TAG
            || header.len() != SIDE_HEADER
            || data.get(..24) != Some(b"ASAV\x02\0\0\0\x01\0\0\0\x03\0\0\0\x80\x01\0\0\x70\x01\0\0")
        {
            return Err(invalid());
        }
        let id = &data[296..304];
        if names[0].as_bytes() != id
            || data[304] != 0
            || !id.starts_with(b"SARC00")
            || !(b"00"..=b"15").contains(&id[6..].try_into().unwrap())
            || !id[6..].iter().all(u8::is_ascii_digit)
        {
            return Err(invalid());
        }
        let size = u64::from_le_bytes(data[360..368].try_into().unwrap());
        if size != data.len() as u64
            || word(data, 352) != asav_checksum(data) as usize
            || *header != companion(data, header)
        {
            return Err(failed());
        }
        Ok(Self {
            manifest,
            blobs,
            data_index,
            header_index,
        })
    }

    pub(super) fn read(path: &Path) -> Result<Self, String> {
        let read_member = |name: &str, limit| {
            let file = path.join(name);
            let metadata = fs::symlink_metadata(&file).map_err(|e| super::path_error(&file, e))?;
            if !metadata.is_file() || super::is_link(&metadata) {
                return Err(invalid());
            }
            read_limited(&file, limit)
        };
        let manifest = read_member("manifest", MANIFEST_LIMIT)?;
        let count = manifest_names(&manifest).ok_or_else(invalid)?.len() - 2;
        let mut remaining = SLOT_LIMIT;
        let mut blobs = Vec::with_capacity(count);
        for index in 0..count {
            let blob = read_member(&index.to_string(), remaining)?;
            remaining -= blob.len();
            blobs.push(blob);
        }
        Self::new(manifest, blobs)
    }

    pub(super) fn read_viss(path: &Path) -> Result<Self, String> {
        let bytes = read_limited(path, SLOT_LIMIT + MANIFEST_LIMIT + 4096)?;
        let (body, tag) = bytes
            .split_at_checked(bytes.len().saturating_sub(TAG))
            .ok_or_else(invalid)?;
        if body.len() < 12 || !body.starts_with(VISS) || Sha256::digest(body)[..] != *tag {
            return Err(failed());
        }
        let mut tail = &body[VISS.len()..];
        let manifest = take_counted(&mut tail, MANIFEST_LIMIT)
            .ok_or_else(invalid)?
            .to_owned();
        let count = manifest_names(&manifest).ok_or_else(invalid)?.len() - 2;
        let mut remaining = SLOT_LIMIT;
        let mut blobs = Vec::new();
        for _ in 0..count {
            let bytes = take_counted(&mut tail, remaining).ok_or_else(invalid)?;
            remaining -= bytes.len();
            blobs.push(bytes.to_owned());
        }
        if !tail.is_empty() {
            return Err(invalid());
        }
        Self::new(manifest, blobs)
    }

    pub(super) fn write_viss(&self, path: &Path) -> Result<(), String> {
        let mut bytes = VISS.to_vec();
        push_word(&mut bytes, self.manifest.len());
        bytes.extend_from_slice(&self.manifest);
        for blob in &self.blobs {
            push_word(&mut bytes, blob.len());
            bytes.extend_from_slice(blob);
        }
        let tag = Sha256::digest(&bytes);
        bytes.extend(tag);
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        let mut file =
            tempfile::NamedTempFile::new_in(parent).map_err(|e| super::path_error(path, e))?;
        file.write_all(&bytes)
            .and_then(|()| file.as_file().sync_all())
            .map_err(|e| super::path_error(path, e))?;
        file.persist_noclobber(path)
            .map_err(|e| super::path_error(path, e.error))?;
        Ok(())
    }

    pub(super) fn write(&self, path: &Path) -> Result<usize, String> {
        fs::create_dir_all(path).map_err(|e| super::path_error(path, e))?;
        let write = |name: &str, data: &[u8]| {
            let file = path.join(name);
            File::create(&file)
                .and_then(|mut f| f.write_all(data).and_then(|()| f.sync_all()))
                .map_err(|e| super::path_error(&file, e))
        };
        write("manifest", &self.manifest)?;
        for (index, blob) in self.blobs.iter().enumerate() {
            write(&index.to_string(), blob)?;
        }
        Ok(self.blobs.len() + 1)
    }

    pub(super) fn container_name(&self) -> String {
        let id = &self.data()[296..304];
        let hash = id.iter().fold(0xcbf29ce484222325u64, |h, byte| {
            (h ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
        });
        format!("{}~{hash:016x}", String::from_utf8_lossy(id))
    }

    fn data(&self) -> &[u8] {
        &self.blobs[self.data_index]
    }

    pub(super) fn title(&self) -> Result<String, String> {
        let utf16 = self.data()[40..296]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&c| c != 0)
            .collect::<Vec<_>>();
        if utf16.len() >= 128 {
            return Err(invalid());
        }
        String::from_utf16(&utf16).map_err(|_| invalid())
    }

    pub(super) fn decode(&self, cipher: &SaveCipher) -> Result<Vec<u8>, String> {
        let data = self.data();
        let (covered, mac) = data.split_at(data.len() - TAG);
        let body = &covered[ASAV_HEADER..];
        let stored = word(covered, 24)
            .checked_sub(ASAV_HEADER)
            .ok_or_else(invalid)?;
        let decoded = word(covered, 28)
            .checked_sub(ASAV_HEADER)
            .ok_or_else(invalid)?;
        let padding = 16 - stored % 16;
        if body.len() != stored + padding
            || !(16..=JSAV_LIMIT).contains(&decoded)
            || mac != save_tag(covered)
        {
            return Err(failed());
        }
        let plain = cipher.crypt(body);
        if !plain[stored..].iter().all(|&byte| byte as usize == padding) {
            return Err(failed());
        }
        let jsav = lz4_decompress(&plain[..stored], decoded).map_err(|e| e.to_string())?;
        if jsav.len() != decoded {
            return Err(failed());
        }
        Ok(jsav)
    }

    pub(super) fn rebuild(
        &mut self,
        cipher: &SaveCipher,
        jsav: Option<&[u8]>,
        title: Option<&str>,
    ) -> Result<(), String> {
        let source = self.data();
        let mut data = source[..ASAV_HEADER].to_vec();
        if let Some(title) = title {
            let units = title.encode_utf16().collect::<Vec<_>>();
            if units.is_empty() || units.len() > 127 || title.chars().any(char::is_control) {
                return Err(invalid());
            }
            let old = self.title()?.encode_utf16().count();
            data[40..40 + (old.max(units.len()) + 1) * 2].fill(0);
            for (index, unit) in units.into_iter().enumerate() {
                data[40 + index * 2..42 + index * 2].copy_from_slice(&unit.to_le_bytes());
            }
        }
        if let Some(jsav) = jsav {
            if jsav.len() > JSAV_LIMIT {
                return Err(invalid());
            }
            let mut body = lz4_compress(jsav);
            put_word(&mut data, 24, ASAV_HEADER + body.len());
            put_word(&mut data, 28, ASAV_HEADER + jsav.len());
            let padding = 16 - body.len() % 16;
            body.resize(body.len() + padding, padding as u8);
            data.extend(cipher.crypt(&body));
        } else {
            data.extend_from_slice(&source[ASAV_HEADER..source.len() - TAG]);
        }
        let size = (data.len() + TAG) as u64;
        data[360..368].copy_from_slice(&size.to_le_bytes());
        let checksum = asav_checksum(&data);
        put_word(&mut data, 352, checksum as usize);
        let tag = save_tag(&data);
        data.extend(tag);
        self.blobs[self.header_index] = companion(&data, &self.blobs[self.header_index]);
        self.blobs[self.data_index] = data;
        Ok(())
    }
}

pub(super) fn game_cipher(image: &Path) -> Result<SaveCipher, String> {
    let mut exe = File::open(image).map_err(|e| super::path_error(image, e))?;
    SaveCipher::from_exe(&mut exe).map_err(|e| super::path_error(image, e))
}
