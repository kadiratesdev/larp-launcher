//! A private working copy of a GTA VI XGameSave profile.

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use tempfile::{NamedTempFile, TempDir};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

use crate::{i18n::tr, tf};

mod cipher;
mod document;
mod fields;
mod packing;
mod slot_codec;

use document::{Document, Edit};
use slot_codec::{SlotData, game_cipher};

pub const TITLE_ID: &str = "7952987A";
const OFFLINE_PROVIDER: &str = "saves/0009000000000001/00000000-0000-0000-0000-00007952987a";
const MAX_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_ENTRIES: usize = 25_000;

pub fn json_child_ranges(json: &str, offset: usize) -> Vec<(String, Range<usize>)> {
    document::Token { text: json, offset }
        .members()
        .unwrap_or_default()
        .into_iter()
        .map(|(name, token)| (name, token.range()))
        .collect()
}

#[derive(Clone)]
pub struct Profile {
    workspace: Arc<TempDir>,
    source_root: Option<PathBuf>,
    pub source: PathBuf,
    pub slots: Vec<Slot>,
    pub has_storage: bool,
    pub single_slot: bool,
    pub file_count: usize,
}

#[derive(Clone)]
pub struct Slot {
    pub id: String,
    pub title: String,
    pub completion: Option<f32>,
    pub timestamp: Option<i64>,
    version_dir: PathBuf,
    saved_copy: PathBuf,
    source_version: u64,
}

#[derive(PartialEq, Eq)]
struct Entry {
    relative: PathBuf,
    file: Option<(u64, SystemTime)>,
}

fn path_error(path: &Path, err: impl std::fmt::Display) -> String {
    format!("{} · {err}", path.display())
}

fn invalid_profile() -> String {
    tr("GTA VI kayıt profili bulunamadı. İçinde saves klasörü olan 7952987A klasörünü veya profil ZIP dosyasını seçin.").to_owned()
}

fn too_large() -> String {
    tr("Profil 1 GB veya 25.000 girdi sınırını aşıyor.").to_owned()
}

fn safe_component(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !name.chars().any(char::is_control)
        && !matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(prefix).is_some_and(|n| {
                matches!(
                    n,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        })
}

fn is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    metadata.is_symlink()
}

fn profile_root(source: &Path) -> Result<PathBuf, String> {
    for candidate in [
        source.to_owned(),
        source.join(TITLE_ID),
        source.join("data").join(TITLE_ID),
    ] {
        if candidate.join("saves").is_dir() {
            return Ok(candidate);
        }
    }
    Err(invalid_profile())
}

fn inventory(root: &Path) -> Result<Vec<Entry>, String> {
    let mut pending = vec![PathBuf::from("saves")];
    if fs::symlink_metadata(root.join("storage")).is_ok() {
        pending.push(PathBuf::from("storage"));
    }
    let mut entries = Vec::new();
    let mut bytes = 0u64;
    while let Some(relative) = pending.pop() {
        let path = root.join(&relative);
        let metadata = fs::symlink_metadata(&path).map_err(|e| path_error(&path, e))?;
        let file = if is_link(&metadata) {
            return Err(path_error(
                &path,
                tr("Bağlantı veya yönlendirme içeren profil açılamadı."),
            ));
        } else if metadata.is_dir() {
            for child in fs::read_dir(&path).map_err(|e| path_error(&path, e))? {
                let name = child.map_err(|e| path_error(&path, e))?.file_name();
                // XGameSave uses .new for versions it has yet to commit.
                let name = name
                    .to_str()
                    .filter(|name| safe_component(name))
                    .ok_or_else(invalid_profile)?;
                if relative.starts_with("saves") && name.ends_with(".new") {
                    continue;
                }
                if entries.len() + pending.len() >= MAX_ENTRIES {
                    return Err(too_large());
                }
                pending.push(relative.join(name));
            }
            None
        } else if metadata.is_file() && relative.components().count() > 1 {
            bytes = bytes.saturating_add(metadata.len());
            if bytes > MAX_BYTES {
                return Err(too_large());
            }
            Some((
                metadata.len(),
                metadata.modified().map_err(|e| path_error(&path, e))?,
            ))
        } else {
            return Err(invalid_profile());
        };
        entries.push(Entry { relative, file });
    }
    entries.sort_by(|a, b| a.relative.cmp(&b.relative));
    Ok(entries)
}

fn write_member(source: &mut impl Read, target: &Path, size: u64) -> Result<(), String> {
    fs::create_dir_all(target.parent().unwrap()).map_err(|e| path_error(target, e))?;
    let mut output = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(target)
        .map_err(|e| path_error(target, e))?;
    let written =
        io::copy(&mut source.take(size + 1), &mut output).map_err(|e| path_error(target, e))?;
    if written != size {
        return Err(path_error(target, tr("Dosyanın boyutu değişti.")));
    }
    Ok(())
}

fn copy_profile(source: &Path, target: &Path) -> Result<(), String> {
    let entries = inventory(source)?;
    for entry in &entries {
        let path = target.join(&entry.relative);
        if let Some((size, _)) = entry.file {
            let original = source.join(&entry.relative);
            let mut file = File::open(&original).map_err(|e| path_error(&original, e))?;
            write_member(&mut file, &path, size)?;
        } else {
            fs::create_dir_all(&path).map_err(|e| path_error(&path, e))?;
        }
    }
    if inventory(source)? != entries {
        return Err(
            tr("Kayıtlar kopyalama sırasında değişti. Oyunu kapatıp tekrar deneyin.").to_owned(),
        );
    }
    Ok(())
}

fn zip_path(name: &str) -> Option<PathBuf> {
    let mut path = PathBuf::new();
    for part in name.trim_end_matches('/').split('/') {
        if !safe_component(part) {
            return None;
        }
        path.push(part);
    }
    Some(path)
}

fn zip_profile(source: &Path, target: &Path) -> Result<(), String> {
    let file = File::open(source).map_err(|e| path_error(source, e))?;
    let mut archive = ZipArchive::new(file).map_err(|e| path_error(source, e))?;
    if archive.len() > MAX_ENTRIES {
        return Err(too_large());
    }
    let mut profile_prefix = None;
    let mut members = Vec::new();
    let mut names = HashSet::new();
    let mut bytes = 0u64;
    for index in 0..archive.len() {
        let item = archive.by_index(index).map_err(|e| path_error(source, e))?;
        let path = zip_path(item.name()).ok_or_else(invalid_profile)?;
        let ancestors = path.ancestors().filter(|p| {
            p.file_name()
                .is_some_and(|n| n == "saves" || n == "storage")
        });
        let Some(branch) = ancestors.last() else {
            continue;
        };
        let prefix = branch.parent().unwrap();
        if !prefix.as_os_str().is_empty() && prefix.file_name().is_none_or(|n| n != TITLE_ID) {
            continue;
        }
        let relative = path.strip_prefix(prefix).map_err(|_| invalid_profile())?;
        if relative.starts_with("saves")
            && relative
                .components()
                .any(|part| part.as_os_str().to_string_lossy().ends_with(".new"))
        {
            continue;
        }
        if item.is_symlink()
            || !names.insert(relative.to_string_lossy().to_lowercase())
            || profile_prefix
                .as_ref()
                .is_some_and(|existing| existing != prefix)
        {
            return Err(path_error(
                source,
                tr("ZIP içinde birden fazla profil, yinelenen yol veya bağlantı var."),
            ));
        }
        profile_prefix = Some(prefix.to_path_buf());
        bytes = bytes.saturating_add(item.size());
        if bytes > MAX_BYTES {
            return Err(too_large());
        }
        members.push((index, relative.to_path_buf()));
    }
    for (index, relative) in members {
        let mut item = archive.by_index(index).map_err(|e| path_error(source, e))?;
        let path = target.join(relative);
        if item.is_dir() {
            fs::create_dir_all(&path).map_err(|e| path_error(&path, e))?;
        } else {
            let size = item.size();
            write_member(&mut item, &path, size)?;
        }
    }
    Ok(())
}

fn version_number(path: &Path) -> Option<u64> {
    let suffix = path.file_name()?.to_str()?.strip_prefix('v')?;
    if suffix.starts_with('0') || !suffix.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    suffix.parse().ok()
}

fn highest_version(container: &Path) -> Result<u64, String> {
    let mut latest = 0;
    for entry in fs::read_dir(container).map_err(|e| path_error(container, e))? {
        let entry = entry.map_err(|e| path_error(container, e))?;
        if let Some(number) = version_number(&entry.path()) {
            latest = latest.max(number);
        }
    }
    Ok(latest)
}

fn plain_directory(path: &Path) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path).map_err(|e| path_error(path, e))?;
    if !metadata.is_dir() || is_link(&metadata) {
        return Err(invalid_profile());
    }
    Ok(())
}

fn read_manifest(path: &Path) -> Option<Vec<String>> {
    let bytes = slot_codec::read_limited(path, 1024 * 1024).ok()?;
    Some(
        slot_codec::manifest_names(&bytes)?
            .into_iter()
            .map(str::to_owned)
            .collect(),
    )
}

fn story_slot(version_dir: PathBuf, id: &str) -> Option<Slot> {
    let names = read_manifest(&version_dir.join("manifest"))?;
    let (name, blobs) = names.split_first()?;
    let blobs = blobs.get(1..)?;
    if name != id
        || !blobs
            .iter()
            .enumerate()
            .all(|(i, _)| version_dir.join(i.to_string()).is_file())
    {
        return None;
    }
    let data = blobs.iter().position(|name| name == "Save Game Data")?;
    blobs.iter().position(|name| name == "Save Game Header")?;
    let mut header = [0u8; 368];
    File::open(version_dir.join(data.to_string()))
        .ok()?
        .read_exact(&mut header)
        .ok()?;
    if &header[..12] != b"ASAV\x02\0\0\0\x01\0\0\0" || header.get(296..304)? != id.as_bytes() {
        return None;
    }
    let utf16: Vec<_> = header[40..296]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|c| *c != 0)
        .collect();
    let completion = f32::from_le_bytes(header[344..348].try_into().ok()?);
    Some(Slot {
        id: id.to_owned(),
        title: String::from_utf16_lossy(&utf16),
        completion: (0.0..=100.0).contains(&completion).then_some(completion),
        timestamp: i64::try_from(u64::from_le_bytes(header[32..40].try_into().ok()?)).ok(),
        saved_copy: version_dir.clone(),
        source_version: version_number(&version_dir)?,
        version_dir,
    })
}

impl Profile {
    pub fn open(source: PathBuf) -> Result<Self, String> {
        let workspace = tempfile::tempdir().map_err(|e| e.to_string())?;
        let single_slot = source.is_file()
            && source
                .extension()
                .and_then(OsStr::to_str)
                .is_some_and(|ext| ext.eq_ignore_ascii_case("viss"));
        let source_root = if source.is_dir() {
            let title = profile_root(&source)?;
            let root = title.canonicalize().map_err(|e| path_error(&title, e))?;
            copy_profile(&root, workspace.path())?;
            Some(root)
        } else if single_slot {
            let slot = SlotData::read_viss(&source)?;
            slot.write(
                &workspace
                    .path()
                    .join(OFFLINE_PROVIDER)
                    .join(slot.container_name())
                    .join("v1"),
            )?;
            None
        } else {
            zip_profile(&source, workspace.path())?;
            None
        };
        let mut profile = Self {
            workspace: Arc::new(workspace),
            source_root,
            source,
            slots: Vec::new(),
            has_storage: false,
            single_slot,
            file_count: 0,
        };
        profile.refresh()?;
        Ok(profile)
    }

    fn refresh(&mut self) -> Result<(), String> {
        let root = self.workspace.path();
        if !root.join("saves").is_dir() {
            return Err(invalid_profile());
        }
        let entries = inventory(root)?;
        let mut slots = BTreeMap::<_, (u64, Slot)>::new();
        for entry in &entries {
            if entry.relative.file_name().is_none_or(|n| n != "manifest")
                || !entry.relative.starts_with("saves")
            {
                continue;
            }
            let version = entry.relative.parent().unwrap();
            let Some(number) = version_number(version) else {
                continue;
            };
            let container = version.parent().unwrap();
            let Some((id, _)) = container
                .file_name()
                .and_then(|s| s.to_str())
                .and_then(|s| s.split_once('~'))
            else {
                continue;
            };
            if id.len() != 8
                || !id.starts_with("SARC00")
                || !id.bytes().skip(6).all(|b| b.is_ascii_digit())
            {
                continue;
            }
            if slots
                .get(container)
                .is_none_or(|(latest, _)| number > *latest)
            {
                if let Some(slot) = story_slot(root.join(version), id) {
                    slots.insert(container.to_owned(), (number, slot));
                }
            }
        }
        self.slots = slots.into_values().map(|(_, slot)| slot).collect();
        self.has_storage = root.join("storage").is_dir();
        self.file_count = entries.iter().filter(|entry| entry.file.is_some()).count();
        Ok(())
    }

    pub fn export_zip(&self, output: &Path) -> Result<(), String> {
        let root = self.workspace.path();
        let mut tmp = NamedTempFile::new_in(output.parent().unwrap_or_else(|| Path::new(".")))
            .map_err(|e| path_error(output, e))?;
        let mut zip = ZipWriter::new(tmp.as_file_mut());
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for entry in inventory(root)? {
            let name = format!(
                "{TITLE_ID}/{}",
                entry.relative.to_string_lossy().replace('\\', "/")
            );
            if entry.file.is_some() {
                zip.start_file(name, options)
                    .map_err(|e| path_error(output, e))?;
                let path = root.join(entry.relative);
                let mut file = File::open(&path).map_err(|e| path_error(&path, e))?;
                io::copy(&mut file, &mut zip).map_err(|e| path_error(output, e))?;
            } else {
                zip.add_directory(name, options)
                    .map_err(|e| path_error(output, e))?;
            }
        }
        zip.finish()
            .map_err(|e| path_error(output, e))?
            .sync_all()
            .map_err(|e| path_error(output, e))?;
        tmp.persist_noclobber(output)
            .map_err(|e| path_error(output, e.error))?;
        Ok(())
    }

    pub fn export_folder(&self, parent: &Path) -> Result<PathBuf, String> {
        let output = parent.join(TITLE_ID);
        if fs::symlink_metadata(&output).is_ok() {
            return Err(path_error(
                &output,
                tr("Hedef zaten var. Yeni bir konum seçin."),
            ));
        }
        let tmp = tempfile::tempdir_in(parent).map_err(|e| path_error(parent, e))?;
        let staged = tmp.path().join(TITLE_ID);
        copy_profile(self.workspace.path(), &staged)?;
        fs::rename(staged, &output).map_err(|e| path_error(&output, e))?;
        Ok(output)
    }

    pub fn inspect(&self, index: usize, image: &Path) -> Result<Inspection, String> {
        let slot = SlotData::read(&self.slots[index].version_dir)?;
        let document = Document::parse(slot.decode(&game_cipher(image)?)?)?;
        inspection(&slot, &document)
    }

    pub fn read_block(&self, slot: usize, image: &Path, block: usize) -> Result<String, String> {
        let data = SlotData::read(&self.slots[slot].version_dir)?;
        let document = Document::parse(data.decode(&game_cipher(image)?)?)?;
        document
            .raw(block)
            .map(|token| token.display())
            .ok_or_else(slot_codec::invalid)
    }

    pub fn export_slot(&self, index: usize, output: &Path) -> Result<(), String> {
        SlotData::read(&self.slots[index].version_dir)?.write_viss(output)
    }

    pub fn is_from_title_folder(&self, folder: &Path) -> bool {
        self.source_root
            .as_ref()
            .is_some_and(|source| folder.canonicalize().is_ok_and(|path| path == *source))
    }

    pub fn is_same_source(&self, path: &Path) -> bool {
        self.source == path
            || self.is_from_title_folder(path)
            || (path.is_dir()
                && profile_root(path).is_ok_and(|root| self.is_from_title_folder(&root)))
    }

    pub fn has_pending_game_save(&self, index: usize) -> bool {
        self.source_root.is_some() && self.slots[index].saved_copy != self.slots[index].version_dir
    }

    pub fn save_to_game(
        &mut self,
        index: usize,
        ensure_closed: impl Fn() -> Result<(), String>,
    ) -> Result<PathBuf, String> {
        let root = self.source_root.as_ref().ok_or_else(invalid_profile)?;
        let slot = &self.slots[index];
        let relative = slot
            .version_dir
            .parent()
            .unwrap()
            .strip_prefix(self.workspace.path())
            .map_err(|_| invalid_profile())?;
        let mut container = root.clone();
        plain_directory(&container)?;
        for part in relative.components() {
            container.push(part);
            plain_directory(&container)?;
        }
        let check_latest = || -> Result<(), String> {
            if highest_version(&container)? != slot.source_version {
                return Err(tr("Oyun kaydı diskte değişti. Önce çalışma kopyasını dışa aktarın, ardından profili diskten yenileyin.").to_owned());
            }
            Ok(())
        };
        ensure_closed()?;
        check_latest()?;
        let current = container.join(format!("v{}", slot.source_version));
        plain_directory(&current)?;
        let original = SlotData::read(&current)?;
        let check_original = |live: &SlotData| -> Result<(), String> {
            if live != &original {
                return Err(tr("Oyun kaydı diskte değişti. Önce çalışma kopyasını dışa aktarın, ardından profili diskten yenileyin.").to_owned());
            }
            Ok(())
        };
        check_original(&SlotData::read(&slot.saved_copy)?)?;
        let next = slot
            .source_version
            .checked_add(1)
            .ok_or_else(invalid_profile)?;
        let updated = SlotData::read(&slot.version_dir)?;
        let staging = tempfile::Builder::new()
            .prefix(".larp-save-")
            .tempdir_in(&container)
            .map_err(|e| path_error(&container, e))?;
        let staged = staging.path().join("version");
        updated.write(&staged)?;
        if SlotData::read(&staged)? != updated {
            return Err(tr("Düzenlenen değerler doğrulanamadı.").to_owned());
        }
        let backups =
            crate::config::LauncherConfig::config_file_path().with_file_name("save-editor-backups");
        fs::create_dir_all(&backups).map_err(|e| path_error(&backups, e))?;
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        let backup = tempfile::Builder::new()
            .prefix(&format!("{stamp}-{}-", slot.id))
            .tempdir_in(&backups)
            .map_err(|e| path_error(&backups, e))?;
        let filename = format!("{}.viss", slot.id);
        original.write_viss(&backup.path().join(&filename))?;
        ensure_closed()?;
        check_latest()?;
        check_original(&SlotData::read(&current)?)?;
        let destination = container.join(format!("v{next}"));
        fs::rename(&staged, &destination).map_err(|e| path_error(&destination, e))?;
        let backup_path = backup.keep().join(filename);
        let slot = &mut self.slots[index];
        slot.source_version = next;
        slot.saved_copy.clone_from(&slot.version_dir);
        Ok(backup_path)
    }

    pub fn edit(
        &mut self,
        index: usize,
        image: &Path,
        changes: &Changes,
    ) -> Result<Inspection, String> {
        let slot = &self.slots[index];
        let container = slot.version_dir.parent().unwrap();
        let next = highest_version(container)?
            .checked_add(1)
            .ok_or_else(invalid_profile)?;
        let cipher = game_cipher(image)?;
        let mut data = SlotData::read(&slot.version_dir)?;
        let original = data.decode(&cipher)?;
        let document = Document::parse(original.clone())?;
        let mut edits = fields::edits(&document, &changes.fields)?;
        if let Some(block) = &changes.block {
            let token = document.raw(block.index).ok_or_else(slot_codec::invalid)?;
            let text = block.json.trim();
            if !text.starts_with('{')
                || serde_json::from_str::<&serde_json::value::RawValue>(text).is_err()
            {
                return Err(tr("Kayıt bloğu geçerli bir JSON nesnesi olmalı.").to_owned());
            }
            edits.push(Edit {
                range: token.range(),
                text: text.to_owned(),
            });
        }
        let updated = if edits.is_empty() {
            None
        } else {
            Some(document.rewrite(edits)?)
        };
        data.rebuild(&cipher, updated.as_deref(), changes.title.as_deref())?;
        let staging = tempfile::tempdir_in(self.workspace.path()).map_err(|e| e.to_string())?;
        let written = staging.path().join("v1");
        let added_files = data.write(&written)?;
        let decoded = SlotData::read(&written)?;
        let bytes = decoded.decode(&cipher)?;
        if bytes.as_slice() != updated.as_deref().unwrap_or(&original) {
            return Err(tr("Düzenlenen değerler doğrulanamadı.").to_owned());
        }
        let verified = inspection(&decoded, &Document::parse(bytes)?)?;
        if changes
            .title
            .as_ref()
            .is_some_and(|title| title != &verified.title)
            || changes
                .fields
                .iter()
                .any(|(key, value)| verified.fields.get(key).is_none_or(|f| f.value != *value))
        {
            return Err(tr("Düzenlenen değerler doğrulanamadı.").to_owned());
        }
        let output = container.join(format!("v{next}"));
        let mut new_slot = story_slot(written.clone(), &slot.id).ok_or_else(invalid_profile)?;
        fs::rename(written, &output).map_err(|e| path_error(&output, e))?;
        new_slot.version_dir = output;
        new_slot.saved_copy.clone_from(&slot.saved_copy);
        new_slot.source_version = slot.source_version;
        self.slots[index] = new_slot;
        self.file_count += added_files;
        Ok(verified)
    }
}

fn inspection(slot: &SlotData, doc: &Document) -> Result<Inspection, String> {
    Ok(Inspection {
        title: slot.title()?,
        fields: fields::inspect(doc),
        blocks: doc.list(),
    })
}

#[derive(Default)]
pub struct Changes {
    pub title: Option<String>,
    pub fields: BTreeMap<String, f64>,
    pub block: Option<BlockChange>,
}

pub struct BlockChange {
    pub index: usize,
    pub json: String,
}

pub struct Inspection {
    pub title: String,
    pub fields: BTreeMap<String, EditableField>,
    pub blocks: Vec<BlockInfo>,
}

pub struct BlockInfo {
    pub index: usize,
    pub hash: String,
    pub script: bool,
    pub bytes: usize,
}

pub struct EditableField {
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub label: Option<String>,
    pub decimals: usize,
    /// Informational only: never blocks editing.
    pub note: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn profile_round_trip_keeps_storage_and_latest_complete_slot() {
        let fixtures = tempfile::tempdir().unwrap();
        let title = fixtures.path().join(TITLE_ID);
        let container = title.join("saves/user/provider/SARC0000~f3a9b4e1a0576c96");
        for (version, label) in [("v9", "Old"), ("v10", "Latest"), ("v11.new", "In progress")] {
            let dir = container.join(version);
            fs::create_dir_all(&dir).unwrap();
            let mut manifest = Vec::new();
            for name in ["SARC0000", "", "Save Game Header", "Save Game Data"] {
                manifest.extend_from_slice(&(name.len() as u32).to_le_bytes());
                manifest.extend_from_slice(name.as_bytes());
            }
            fs::write(dir.join("manifest"), manifest).unwrap();
            fs::write(dir.join("0"), b"paired header").unwrap();
            let mut data = [0u8; 368];
            data[..12].copy_from_slice(b"ASAV\x02\0\0\0\x01\0\0\0");
            data[296..304].copy_from_slice(b"SARC0000");
            for (offset, c) in label.encode_utf16().enumerate() {
                data[40 + offset * 2..42 + offset * 2].copy_from_slice(&c.to_le_bytes());
            }
            fs::write(dir.join("1"), data).unwrap();
        }
        fs::create_dir(title.join("storage")).unwrap();
        fs::write(title.join("storage/profile.bin"), b"profile contents").unwrap();
        let profile = Profile::open(fixtures.path().to_owned()).unwrap();
        assert_eq!(profile.slots[0].title, "Latest");
        assert!(profile.has_storage);

        let zip = fixtures.path().join("copy.zip");
        profile.export_zip(&zip).unwrap();
        assert!(profile.export_zip(&zip).is_err());
        let from_zip = Profile::open(zip).unwrap();
        assert_eq!(from_zip.slots[0].title, "Latest");
        let restored = tempfile::tempdir().unwrap();
        let output = from_zip.export_folder(restored.path()).unwrap();
        assert!(from_zip.export_folder(restored.path()).is_err());
        assert_eq!(
            fs::read(output.join("storage/profile.bin")).unwrap(),
            b"profile contents"
        );
        assert!(
            !output
                .join("saves/user/provider/SARC0000~f3a9b4e1a0576c96/v11.new")
                .exists()
        );
        assert!(container.join("v11.new/1").is_file());
    }

    #[test]
    fn zip_import_rejects_paths_that_escape_or_alias_the_profile() {
        let tmp = tempfile::tempdir().unwrap();
        for bad_name in [
            "7952987A/saves/../../outside",
            "7952987A/saves/CON.txt",
            "7952987A/saves/FILE",
        ] {
            let file = tmp.path().join("invalid.zip");
            let mut zip = ZipWriter::new(File::create(&file).unwrap());
            let options = SimpleFileOptions::default();
            zip.start_file("7952987A/saves/file", options).unwrap();
            zip.write_all(b"valid data").unwrap();
            zip.start_file(bad_name, options).unwrap();
            zip.write_all(b"invalid data").unwrap();
            zip.finish().unwrap();
            assert!(Profile::open(file).is_err(), "{bad_name}");
        }
    }
}
