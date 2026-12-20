use crate::instances;
use serde::Serialize;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

const MAX_TEXT_BYTES: u64 = 2_000_000;
const MAX_LOG_TAIL_BYTES: u64 = 1_000_000;
const MAX_SERVERS_BYTES: u64 = 16 * 1024 * 1024;
const MAX_LIST_ENTRIES: usize = 10_000;

#[derive(Debug, Clone, Serialize)]
pub struct InstanceFile {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub modified_at: i64,
    pub extension: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstanceTextFile {
    pub path: String,
    pub content: String,
    pub size_bytes: u64,
    pub modified_at: i64,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstanceLog {
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub modified_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstanceServer {
    pub name: String,
    pub address: String,
    pub icon: String,
}

fn modified_secs(path: &Path) -> i64 {
    fs::symlink_metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn safe_filename(filename: &str) -> Result<String, String> {
    instances::safe_path_component(filename, true)
}

fn safe_relative_path(rel: &str) -> Result<PathBuf, String> {
    let trimmed = rel.trim();
    if trimmed.is_empty() || trimmed == "." {
        return Ok(PathBuf::new());
    }
    if trimmed.len() > 4096 || trimmed.starts_with('/') || trimmed.starts_with('\\') {
        return Err("путь должен быть внутри папки инстанса".into());
    }
    let mut out = PathBuf::new();
    let mut depth = 0usize;
    for part in trimmed.split(['/', '\\']) {
        if part.is_empty() || part == "." {
            continue;
        }
        depth += 1;
        if depth > 64 {
            return Err("путь должен быть внутри папки инстанса".into());
        }
        out.push(instances::safe_path_component(part, true)?);
    }
    Ok(out)
}

fn checked_path(id: &str, rel: &str) -> Result<(PathBuf, PathBuf), String> {
    instances::load_instance(id)?;
    let root = instances::ensure_dirs(id)?;
    let rel = safe_relative_path(rel)?;
    let candidate = root.join(&rel);
    let root_canon = root.canonicalize().map_err(|e| e.to_string())?;
    let mut ancestor = candidate.as_path();
    while !ancestor.exists() {
        ancestor = ancestor.parent().ok_or_else(|| "некорректный путь".to_string())?;
    }
    let ancestor_canon = ancestor.canonicalize().map_err(|e| e.to_string())?;
    if !ancestor_canon.starts_with(&root_canon) {
        return Err("путь выходит за пределы папки инстанса".into());
    }
    if candidate.exists() {
        let candidate_canon = candidate.canonicalize().map_err(|e| e.to_string())?;
        if !candidate_canon.starts_with(&root_canon) {
            return Err("путь выходит за пределы папки инстанса".into());
        }
    }
    // Symlink/junction внутри инстанса не используем как проход наружу или
    // в другую часть инстанса: файловый менеджер работает только с обычными
    // файлами и папками.
    let mut current = root.clone();
    for component in rel.components() {
        if let Component::Normal(part) = component {
            current.push(part);
            if fs::symlink_metadata(&current).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
                return Err("путь содержит ссылку и не может быть открыт".into());
            }
        }
    }
    Ok((root, candidate))
}

fn display_rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default()
}

fn sync_index_for_path(id: &str, root: &Path, path: &Path, new_name: Option<&str>) -> Result<(), String> {
    let Some(parent) = path.parent() else { return Ok(()) };
    let folder = display_rel(root, parent);
    if folder.is_empty() {
        return Ok(());
    }
    let filename = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    instances::sync_installed_index_locked(id, &folder, &filename, new_name)
}

fn entry_for(root: &Path, path: &Path) -> InstanceFile {
    let metadata = fs::symlink_metadata(path).ok();
    let is_symlink = metadata.as_ref().map(|m| m.file_type().is_symlink()).unwrap_or(false);
    let is_dir = !is_symlink && metadata.as_ref().map(|m| m.file_type().is_dir()).unwrap_or(false);
    InstanceFile {
        name: path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        path: display_rel(root, path),
        is_dir,
        size_bytes: if !is_symlink && metadata.as_ref().map(|m| m.file_type().is_file()).unwrap_or(false) {
            metadata.map(|m| m.len()).unwrap_or(0)
        } else {
            0
        },
        modified_at: modified_secs(path),
        extension: path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default(),
    }
}

pub fn list_files(id: &str, rel: &str) -> Result<Vec<InstanceFile>, String> {
    let (root, dir) = checked_path(id, rel)?;
    if !dir.is_dir() {
        return Err("папка не найдена".into());
    }
    let mut result = Vec::new();
    for entry in fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten() {
        if result.len() >= MAX_LIST_ENTRIES {
            break;
        }
        result.push(entry_for(&root, &entry.path()));
    }
    result.sort_by(|a, b| {
        b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(result)
}

pub fn read_text_file(id: &str, rel: &str) -> Result<InstanceTextFile, String> {
    let (root, path) = checked_path(id, rel)?;
    let mut file = fs::File::open(&path).map_err(|_| "файл не найден".to_string())?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() {
        return Err("файл не найден".into());
    }
    let size = metadata.len();
    if size > MAX_TEXT_BYTES {
        return Err("файл слишком большой для встроенного редактора".into());
    }
    let mut bytes = Vec::new();
    (&mut file).take(MAX_TEXT_BYTES + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_TEXT_BYTES {
        return Err("файл слишком большой для встроенного редактора".into());
    }
    if bytes.contains(&0) {
        return Err("это бинарный файл, его нельзя редактировать как текст".into());
    }
    Ok(InstanceTextFile {
        path: display_rel(&root, &path),
        content: String::from_utf8_lossy(&bytes).into_owned(),
        size_bytes: size,
        modified_at: modified_secs(&path),
        truncated: false,
    })
}

pub fn write_text_file(id: &str, rel: &str, content: &str) -> Result<InstanceTextFile, String> {
    if content.len() as u64 > MAX_TEXT_BYTES {
        return Err("файл слишком большой для встроенного редактора".into());
    }
    let _operation = instances::try_begin_exclusive_instance_operation(id)?;
    let lock = instances::instance_sync_lock(id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let (_root, path) = checked_path(id, rel)?;
    if fs::symlink_metadata(&path).map(|m| m.file_type().is_dir()).unwrap_or(false) {
        return Err("нельзя записать текст в папку".into());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let (_root, path) = checked_path(id, rel)?;
    instances::write_file_atomic(&path, content.as_bytes())?;
    read_text_file(id, rel)
}

pub fn create_entry(id: &str, rel: &str, is_dir: bool) -> Result<InstanceFile, String> {
    if safe_relative_path(rel)?.as_os_str().is_empty() {
        return Err("укажи имя".into());
    }
    let _operation = instances::try_begin_exclusive_instance_operation(id)?;
    let lock = instances::instance_sync_lock(id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let (root, path) = checked_path(id, rel)?;
    if fs::symlink_metadata(&path).is_ok() {
        return Err("такой файл или папка уже существует".into());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let (root, path) = checked_path(id, rel)?;
    if is_dir {
        fs::create_dir(&path).map_err(|e| e.to_string())?;
    } else {
        fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| e.to_string())?;
    }
    Ok(entry_for(&root, &path))
}

pub fn rename_entry(id: &str, rel: &str, new_name: &str) -> Result<InstanceFile, String> {
    if safe_relative_path(rel)?.as_os_str().is_empty() {
        return Err("нельзя переименовать папку игры".into());
    }
    let new_name = safe_filename(new_name.trim())?;
    let _operation = instances::try_begin_exclusive_instance_operation(id)?;
    let lock = instances::instance_sync_lock(id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let (root, source) = checked_path(id, rel)?;
    if fs::symlink_metadata(&source).is_err() {
        return Err("файл не найден".into());
    }
    let target = source.parent().ok_or_else(|| "некорректный путь".to_string())?.join(&new_name);
    if target != source && fs::symlink_metadata(&target).is_ok() {
        return Err("такой файл или папка уже существует".into());
    }
    if target != source {
        fs::rename(&source, &target).map_err(|e| e.to_string())?;
        if let Err(e) = sync_index_for_path(id, &root, &source, Some(&new_name)) {
            let _ = fs::rename(&target, &source);
            return Err(e);
        }
    }
    Ok(entry_for(&root, &target))
}

pub fn delete_entry(id: &str, rel: &str) -> Result<(), String> {
    if safe_relative_path(rel)?.as_os_str().is_empty() {
        return Err("нельзя удалить папку игры".into());
    }
    let _operation = instances::try_begin_exclusive_instance_operation(id)?;
    let lock = instances::instance_sync_lock(id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let (root, path) = checked_path(id, rel)?;
    let metadata = fs::symlink_metadata(&path).map_err(|_| "файл не найден".to_string())?;
    if metadata.file_type().is_dir() && !metadata.file_type().is_symlink() {
        fs::remove_dir_all(&path).map_err(|e| e.to_string())?;
    } else if metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        fs::remove_file(&path).map_err(|e| e.to_string())?;
    } else {
        return Err("файл не найден".into());
    }
    sync_index_for_path(id, &root, &path, None)
}

fn copy_entry(source: &Path, target: &Path, depth: usize, counters: &mut (usize, u64)) -> Result<(), String> {
    if depth > 64 {
        return Err("слишком глубокая структура папок".into());
    }
    let metadata = fs::symlink_metadata(source).map_err(|_| "файл не найден".to_string())?;
    if metadata.file_type().is_symlink() {
        return Err("ссылки нельзя дублировать".into());
    }
    counters.0 += 1;
    if counters.0 > instances::MAX_ZIP_ENTRIES {
        return Err("слишком много файлов для дублирования".into());
    }
    if metadata.file_type().is_dir() {
        fs::create_dir(target).map_err(|e| e.to_string())?;
        for entry in fs::read_dir(source).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name().to_string_lossy().to_string();
            instances::safe_path_component(&name, true)?;
            copy_entry(&entry.path(), &target.join(name), depth + 1, counters)?;
        }
        Ok(())
    } else if metadata.file_type().is_file() {
        counters.1 = counters.1.saturating_add(metadata.len());
        if metadata.len() > instances::MAX_ZIP_FILE_BYTES || counters.1 > instances::MAX_ZIP_TOTAL_BYTES {
            return Err("файл слишком большой для дублирования".into());
        }
        let mut input = fs::File::open(source).map_err(|e| e.to_string())?;
        let mut output = fs::OpenOptions::new().write(true).create_new(true).open(target).map_err(|e| e.to_string())?;
        let copied = std::io::copy(&mut (&mut input).take(instances::MAX_ZIP_FILE_BYTES + 1), &mut output).map_err(|e| e.to_string())?;
        if copied > instances::MAX_ZIP_FILE_BYTES {
            return Err("файл слишком большой для дублирования".into());
        }
        output.sync_all().map_err(|e| e.to_string())?;
        Ok(())
    } else {
        Err("файл не найден".into())
    }
}

fn unique_sibling(source: &Path) -> PathBuf {
    let parent = source.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let stem: String = source.file_stem().map(|s| s.to_string_lossy().chars().take(150).collect()).unwrap_or_else(|| "copy".into());
    let extension: String = source.extension().map(|e| format!(".{}", e.to_string_lossy().chars().take(32).collect::<String>())).unwrap_or_default();
    let mut candidate = parent.join(format!("{stem} copy{extension}"));
    let mut number = 2;
    while fs::symlink_metadata(&candidate).is_ok() {
        candidate = parent.join(format!("{stem} copy {number}{extension}"));
        number += 1;
    }
    candidate
}

pub fn duplicate_entry(id: &str, rel: &str) -> Result<InstanceFile, String> {
    if safe_relative_path(rel)?.as_os_str().is_empty() {
        return Err("нельзя дублировать папку игры".into());
    }
    let _operation = instances::try_begin_exclusive_instance_operation(id)?;
    let lock = instances::instance_sync_lock(id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let (root, source) = checked_path(id, rel)?;
    if fs::symlink_metadata(&source).is_err() {
        return Err("файл не найден".into());
    }
    let target = unique_sibling(&source);
    let mut counters = (0usize, 0u64);
    if let Err(e) = copy_entry(&source, &target, 0, &mut counters) {
        if fs::symlink_metadata(&target).map(|m| m.file_type().is_dir() && !m.file_type().is_symlink()).unwrap_or(false) {
            let _ = fs::remove_dir_all(&target);
        } else {
            let _ = fs::remove_file(&target);
        }
        return Err(e);
    }
    Ok(entry_for(&root, &target))
}

pub fn upload_file(id: &str, rel_dir: &str, filename: &str, data: &[u8]) -> Result<InstanceFile, String> {
    if data.len() > 128 * 1024 * 1024 {
        return Err("файл больше 128 МБ".into());
    }
    let filename = safe_filename(filename)?;
    let _operation = instances::try_begin_exclusive_instance_operation(id)?;
    let lock = instances::instance_sync_lock(id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let (_root, dir) = checked_path(id, rel_dir)?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let (root, dir) = checked_path(id, rel_dir)?;
    let stem: String = Path::new(&filename).file_stem().map(|s| s.to_string_lossy().chars().take(150).collect()).unwrap_or_else(|| "file".into());
    let extension: String = Path::new(&filename).extension().map(|e| format!(".{}", e.to_string_lossy().chars().take(32).collect::<String>())).unwrap_or_default();
    let mut target = dir.join(&filename);
    let mut number = 2;
    while fs::symlink_metadata(&target).is_ok() {
        target = dir.join(format!("{stem} ({number}){extension}"));
        number += 1;
    }
    let result = (|| -> Result<(), String> {
        let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&target).map_err(|e| e.to_string())?;
        file.write_all(data).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&target);
        return Err(e);
    }
    Ok(entry_for(&root, &target))
}

pub fn open_target(id: &str, rel: &str) -> Result<PathBuf, String> {
    let (_root, path) = checked_path(id, rel)?;
    if !path.exists() {
        return Err("файл не найден".into());
    }
    Ok(path)
}

pub fn list_logs(id: &str) -> Result<Vec<InstanceLog>, String> {
    instances::load_instance(id)?;
    let root = instances::ensure_dirs(id)?;
    let mut result = Vec::new();
    for dir_name in ["logs", "crash-reports"] {
        let dir = root.join(dir_name);
        if fs::symlink_metadata(&dir).map(|m| m.file_type().is_symlink() || !m.file_type().is_dir()).unwrap_or(true) {
            continue;
        }
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                if result.len() >= MAX_LIST_ENTRIES {
                    break;
                }
                let path = entry.path();
                if entry.file_type().map(|t| t.is_symlink() || !t.is_file()).unwrap_or(true) {
                    continue;
                }
                let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                if extension != "log" && extension != "txt" {
                    continue;
                }
                result.push(InstanceLog {
                    name: entry.file_name().to_string_lossy().to_string(),
                    path: display_rel(&root, &path),
                    size_bytes: entry.metadata().map(|m| m.len()).unwrap_or(0),
                    modified_at: modified_secs(&path),
                });
            }
        }
    }
    result.sort_by(|a, b| b.modified_at.cmp(&a.modified_at));
    Ok(result)
}

fn checked_log_path(id: &str, rel: &str) -> Result<(PathBuf, PathBuf), String> {
    let safe = safe_relative_path(rel)?;
    let first = safe.components().next().and_then(|c| match c {
        Component::Normal(part) => Some(part.to_string_lossy().to_string()),
        _ => None,
    }).unwrap_or_default();
    if safe.components().count() < 2 || (first != "logs" && first != "crash-reports") {
        return Err("это не лог инстанса".into());
    }
    checked_path(id, rel)
}

pub fn read_log(id: &str, rel: &str) -> Result<InstanceTextFile, String> {
    let (root, path) = checked_log_path(id, rel)?;
    let mut file = fs::File::open(&path).map_err(|_| "лог не найден".to_string())?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() {
        return Err("лог не найден".into());
    }
    let size = metadata.len();
    let truncated = size > MAX_LOG_TAIL_BYTES;
    if truncated {
        file.seek(SeekFrom::Start(size - MAX_LOG_TAIL_BYTES)).map_err(|e| e.to_string())?;
    }
    let mut bytes = Vec::new();
    (&mut file).take(MAX_LOG_TAIL_BYTES).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    Ok(InstanceTextFile {
        path: display_rel(&root, &path),
        content: String::from_utf8_lossy(&bytes).into_owned(),
        size_bytes: size,
        modified_at: modified_secs(&path),
        truncated,
    })
}

pub fn delete_log(id: &str, rel: &str) -> Result<(), String> {
    let _operation = instances::try_begin_exclusive_instance_operation(id)?;
    let lock = instances::instance_sync_lock(id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let (_root, path) = checked_log_path(id, rel)?;
    if fs::symlink_metadata(&path).map(|m| m.file_type().is_file() && !m.file_type().is_symlink()).unwrap_or(false) {
        fs::remove_file(path).map_err(|e| e.to_string())
    } else {
        Err("лог не найден".into())
    }
}

#[derive(Debug, Clone)]
enum NbtValue {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<i8>),
    String(String),
    List(u8, Vec<NbtValue>),
    Compound(Vec<(String, NbtValue)>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

struct NbtReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> NbtReader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], String> {
        if self.pos.checked_add(count).map(|end| end > self.data.len()).unwrap_or(true) {
            return Err("повреждён servers.dat".into());
        }
        let start = self.pos;
        self.pos += count;
        Ok(&self.data[start..self.pos])
    }
    fn read_u8(&mut self) -> Result<u8, String> { Ok(self.take(1)?[0]) }
    fn read_i8(&mut self) -> Result<i8, String> { Ok(self.read_u8()? as i8) }
    fn read_u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }
    fn read_i16(&mut self) -> Result<i16, String> {
        let b = self.take(2)?;
        Ok(i16::from_be_bytes([b[0], b[1]]))
    }
    fn read_i32(&mut self) -> Result<i32, String> {
        let b = self.take(4)?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn read_i64(&mut self) -> Result<i64, String> {
        let b = self.take(8)?;
        Ok(i64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
    }
    fn read_f32(&mut self) -> Result<f32, String> { Ok(f32::from_bits(self.read_i32()? as u32)) }
    fn read_f64(&mut self) -> Result<f64, String> { Ok(f64::from_bits(self.read_i64()? as u64)) }
    fn read_string(&mut self) -> Result<String, String> {
        let len = self.read_u16()? as usize;
        let bytes = self.take(len)?;
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }
}

fn read_nbt_value(reader: &mut NbtReader<'_>, tag: u8) -> Result<NbtValue, String> {
    let mut budget = 1_000_000usize;
    read_nbt_value_depth(reader, tag, 0, &mut budget)
}

fn read_nbt_value_depth(reader: &mut NbtReader<'_>, tag: u8, depth: usize, budget: &mut usize) -> Result<NbtValue, String> {
    if depth > 64 || *budget == 0 {
        return Err("повреждён servers.dat".into());
    }
    *budget -= 1;
    Ok(match tag {
        1 => NbtValue::Byte(reader.read_i8()?), 
        2 => NbtValue::Short(reader.read_i16()?), 
        3 => NbtValue::Int(reader.read_i32()?), 
        4 => NbtValue::Long(reader.read_i64()?), 
        5 => NbtValue::Float(reader.read_f32()?), 
        6 => NbtValue::Double(reader.read_f64()?), 
        7 => {
            let len = reader.read_i32()?;
            if !(0..=10_000_000).contains(&len) || len as usize > reader.data.len() - reader.pos { return Err("повреждён servers.dat".into()); }
            let mut values = Vec::with_capacity((len as usize).min(1024));
            for _ in 0..len { values.push(reader.read_i8()?); }
            NbtValue::ByteArray(values)
        }
        8 => NbtValue::String(reader.read_string()?), 
        9 => {
            let element_tag = reader.read_u8()?;
            let len = reader.read_i32()?;
            let min_element_bytes = match element_tag {
                1 => 1,
                2 | 8 => 2,
                3 | 5 | 7 => 4,
                4 | 6 | 11 => 8,
                9 => 5,
                10 => 1,
                12 => 4,
                _ => return Err("повреждён servers.dat".into()),
            };
            if !(0..=1_000_000).contains(&len)
                || len as usize > *budget
                || (len as usize).saturating_mul(min_element_bytes) > reader.data.len() - reader.pos
            {
                return Err("повреждён servers.dat".into());
            }
            let mut values = Vec::with_capacity((len as usize).min(1024));
            for _ in 0..len { values.push(read_nbt_value_depth(reader, element_tag, depth + 1, budget)?); }
            NbtValue::List(element_tag, values)
        }
        10 => {
            let mut fields = Vec::new();
            loop {
                if fields.len() >= 10_000 { return Err("повреждён servers.dat".into()); }
                let field_tag = reader.read_u8()?;
                if field_tag == 0 { break; }
                let name = reader.read_string()?;
                let value = read_nbt_value_depth(reader, field_tag, depth + 1, budget)?;
                fields.push((name, value));
            }
            NbtValue::Compound(fields)
        }
        11 => {
            let len = reader.read_i32()?;
            if !(0..=10_000_000).contains(&len) || len as usize > (reader.data.len() - reader.pos) / 4 { return Err("повреждён servers.dat".into()); }
            let mut values = Vec::with_capacity((len as usize).min(1024));
            for _ in 0..len { values.push(reader.read_i32()?); }
            NbtValue::IntArray(values)
        }
        12 => {
            let len = reader.read_i32()?;
            if !(0..=10_000_000).contains(&len) || len as usize > (reader.data.len() - reader.pos) / 8 { return Err("повреждён servers.dat".into()); }
            let mut values = Vec::with_capacity((len as usize).min(1024));
            for _ in 0..len { values.push(reader.read_i64()?); }
            NbtValue::LongArray(values)
        }
        _ => return Err("повреждён servers.dat".into()),
    })
}

fn nbt_tag(value: &NbtValue) -> u8 {
    match value {
        NbtValue::Byte(_) => 1,
        NbtValue::Short(_) => 2,
        NbtValue::Int(_) => 3,
        NbtValue::Long(_) => 4,
        NbtValue::Float(_) => 5,
        NbtValue::Double(_) => 6,
        NbtValue::ByteArray(_) => 7,
        NbtValue::String(_) => 8,
        NbtValue::List(_, _) => 9,
        NbtValue::Compound(_) => 10,
        NbtValue::IntArray(_) => 11,
        NbtValue::LongArray(_) => 12,
    }
}

fn write_nbt_string(out: &mut Vec<u8>, value: &str) {
    let mut len = value.len().min(u16::MAX as usize);
    while len > 0 && !value.is_char_boundary(len) {
        len -= 1;
    }
    out.extend_from_slice(&(len as u16).to_be_bytes());
    out.extend_from_slice(&value.as_bytes()[..len]);
}

fn write_nbt_value(out: &mut Vec<u8>, value: &NbtValue) {
    match value {
        NbtValue::Byte(v) => out.push(*v as u8),
        NbtValue::Short(v) => out.extend_from_slice(&v.to_be_bytes()),
        NbtValue::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
        NbtValue::Long(v) => out.extend_from_slice(&v.to_be_bytes()),
        NbtValue::Float(v) => out.extend_from_slice(&v.to_bits().to_be_bytes()),
        NbtValue::Double(v) => out.extend_from_slice(&v.to_bits().to_be_bytes()),
        NbtValue::ByteArray(values) => {
            out.extend_from_slice(&(values.len() as i32).to_be_bytes());
            for value in values { out.push(*value as u8); }
        }
        NbtValue::String(value) => write_nbt_string(out, value),
        NbtValue::List(element_tag, values) => {
            out.push(*element_tag);
            out.extend_from_slice(&(values.len() as i32).to_be_bytes());
            for value in values { write_nbt_value(out, value); }
        }
        NbtValue::Compound(fields) => {
            for (name, value) in fields {
                out.push(nbt_tag(value));
                write_nbt_string(out, name);
                write_nbt_value(out, value);
            }
            out.push(0);
        }
        NbtValue::IntArray(values) => {
            out.extend_from_slice(&(values.len() as i32).to_be_bytes());
            for value in values { out.extend_from_slice(&value.to_be_bytes()); }
        }
        NbtValue::LongArray(values) => {
            out.extend_from_slice(&(values.len() as i32).to_be_bytes());
            for value in values { out.extend_from_slice(&value.to_be_bytes()); }
        }
    }
}

fn servers_path(id: &str) -> Result<PathBuf, String> {
    instances::load_instance(id)?;
    Ok(instances::ensure_dirs(id)?.join("servers.dat"))
}

fn load_servers_root(id: &str) -> Result<Vec<(String, NbtValue)>, String> {
    let path = servers_path(id)?;
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(_) => return Ok(Vec::new()),
    };
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() || metadata.len() > MAX_SERVERS_BYTES {
        return Err("повреждён servers.dat".into());
    }
    let mut file = fs::File::open(&path).map_err(|e| e.to_string())?;
    let mut data = Vec::new();
    (&mut file).take(MAX_SERVERS_BYTES + 1).read_to_end(&mut data).map_err(|e| e.to_string())?;
    if data.len() as u64 > MAX_SERVERS_BYTES {
        return Err("повреждён servers.dat".into());
    }
    let mut reader = NbtReader { data: &data, pos: 0 };
    if reader.read_u8()? != 10 {
        return Err("повреждён servers.dat".into());
    }
    let _root_name = reader.read_string()?;
    let root = match read_nbt_value(&mut reader, 10)? {
        NbtValue::Compound(fields) => fields,
        _ => return Err("повреждён servers.dat".into()),
    };
    if reader.pos != data.len() {
        return Err("повреждён servers.dat".into());
    }
    Ok(root)
}

fn save_servers_root(id: &str, root: &[(String, NbtValue)]) -> Result<(), String> {
    let path = servers_path(id)?;
    if fs::symlink_metadata(&path).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
        return Err("servers.dat является ссылкой".into());
    }
    let mut out = Vec::new();
    out.push(10);
    write_nbt_string(&mut out, "");
    write_nbt_value(&mut out, &NbtValue::Compound(root.to_vec()));
    if out.len() as u64 > MAX_SERVERS_BYTES {
        return Err("servers.dat слишком большой".into());
    }
    instances::write_file_atomic(&path, &out)
}

fn compound_string(fields: &[(String, NbtValue)], key: &str) -> String {
    fields.iter().find(|(name, _)| name == key).and_then(|(_, value)| match value {
        NbtValue::String(text) => Some(text.clone()),
        _ => None,
    }).unwrap_or_default()
}

pub fn list_servers(id: &str) -> Result<Vec<InstanceServer>, String> {
    let root = load_servers_root(id)?;
    let mut result = Vec::new();
    if let Some((_, NbtValue::List(_, items))) = root.iter().find(|(name, _)| name == "servers") {
        for item in items {
            if let NbtValue::Compound(fields) = item {
                result.push(InstanceServer {
                    name: compound_string(fields, "name"),
                    address: compound_string(fields, "ip"),
                    icon: compound_string(fields, "icon"),
                });
            }
        }
    }
    Ok(result)
}

fn servers_items_mut(root: &mut Vec<(String, NbtValue)>) -> Result<&mut Vec<NbtValue>, String> {
    let position = match root.iter().position(|(name, _)| name == "servers") {
        Some(position) => position,
        None => {
            root.push(("servers".into(), NbtValue::List(10, Vec::new())));
            root.len() - 1
        }
    };
    match &mut root[position].1 {
        NbtValue::List(element_tag, items) => {
            if items.is_empty() {
                *element_tag = 10;
            } else if *element_tag != 10 {
                return Err("повреждён servers.dat".into());
            }
            Ok(items)
        }
        _ => Err("повреждён servers.dat".into()),
    }
}

fn set_compound_string(fields: &mut Vec<(String, NbtValue)>, key: &str, value: &str) {
    if let Some((_, existing)) = fields.iter_mut().find(|(name, _)| name == key) {
        *existing = NbtValue::String(value.to_string());
    } else {
        fields.push((key.to_string(), NbtValue::String(value.to_string())));
    }
}

pub fn save_server(id: &str, index: Option<usize>, name: &str, address: &str) -> Result<Vec<InstanceServer>, String> {
    let name = name.trim().chars().take(80).collect::<String>();
    let address = address.trim().chars().take(255).collect::<String>();
    if name.is_empty() || address.is_empty() || address.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("укажи название и адрес сервера".into());
    }
    let _operation = instances::try_begin_exclusive_instance_operation(id)?;
    let lock = instances::instance_sync_lock(id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut root = load_servers_root(id)?;
    let items = servers_items_mut(&mut root)?;
    match index {
        Some(index) => {
            let item = items.get_mut(index).ok_or_else(|| "сервер не найден".to_string())?;
            if let NbtValue::Compound(fields) = item {
                set_compound_string(fields, "name", &name);
                set_compound_string(fields, "ip", &address);
            } else {
                return Err("повреждён servers.dat".into());
            }
        }
        None => items.push(NbtValue::Compound(vec![
            ("name".into(), NbtValue::String(name)),
            ("ip".into(), NbtValue::String(address)),
        ])),
    }
    save_servers_root(id, &root)?;
    list_servers(id)
}

pub fn delete_server(id: &str, index: usize) -> Result<Vec<InstanceServer>, String> {
    let _operation = instances::try_begin_exclusive_instance_operation(id)?;
    let lock = instances::instance_sync_lock(id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut root = load_servers_root(id)?;
    let items = servers_items_mut(&mut root)?;
    if index >= items.len() {
        return Err("сервер не найден".into());
    }
    items.remove(index);
    save_servers_root(id, &root)?;
    list_servers(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_windows_aliases_and_traversal() {
        assert!(safe_relative_path("../mods").is_err());
        assert!(safe_relative_path("mods/file.jar:stream").is_err());
        assert!(safe_relative_path("mods/CON.jar").is_err());
        assert!(safe_relative_path("mods/name. ").is_err());
        assert!(safe_relative_path("mods/normal.jar").is_ok());
    }

    #[test]
    fn nbt_rejects_deep_nesting_and_bad_list_tag() {
        let mut data = Vec::new();
        for _ in 0..100 {
            data.extend_from_slice(&[10, 0, 1, b'x']);
        }
        data.extend(std::iter::repeat(0).take(101));
        let mut reader = NbtReader { data: &data, pos: 0 };
        assert!(read_nbt_value(&mut reader, 10).is_err());

        let mut root = vec![("servers".to_string(), NbtValue::List(0, Vec::new()))];
        assert!(servers_items_mut(&mut root).is_ok());
        assert!(matches!(root[0].1, NbtValue::List(10, _)));
    }
}
