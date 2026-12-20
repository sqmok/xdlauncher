//! Инстансы в стиле Prism Launcher: изолированные папки игры и метаданные.

use crate::paths::{self, AppConfig};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{Read, Seek, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) const MAX_ZIP_ENTRIES: usize = 250_000;
pub(crate) const MAX_ZIP_TOTAL_BYTES: u64 = 32 * 1024 * 1024 * 1024;
pub(crate) const MAX_ZIP_FILE_BYTES: u64 = 8 * 1024 * 1024 * 1024;
pub(crate) const MAX_INSTANCE_JSON_BYTES: u64 = 8 * 1024 * 1024;
const MAX_COPY_DEPTH: usize = 64;

/// Файл мода, поставленного режимом «Буст FPS»: при выключении снимается
/// ровно он, а не то, что игрок потом обновил или поставил сам.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct FpsBoostMod {
    pub project_id: String,
    pub filename: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Instance {
    pub id: String,
    pub name: String,
    pub mc_version: String,
    pub loader: String,
    pub loader_version: String,
    pub group: String,
    pub icon: String,
    pub notes: String,
    pub created_at: i64,
    pub last_played_at: i64,
    pub playtime_seconds: i64,
    /// 0 = наследовать глобальную настройку.
    pub ram_mb: i64,
    pub java_path: String,
    pub java_args: String,
    pub resolution_w: i64,
    pub resolution_h: i64,
    pub account_username: String,
    pub server_address: String,
    pub pre_launch_command: String,
    pub post_exit_command: String,
    /// Режим «Буст FPS» (fps_boost.rs): моды оптимизации, JVM-флаги и графика.
    pub fps_boost: bool,
    pub fps_boost_mods: Vec<FpsBoostMod>,
    pub fps_boost_skipped: Vec<String>,
    /// Прежние значения ключей options.txt; None — ключа до режима не было.
    pub fps_boost_video: BTreeMap<String, Option<String>>,
    /// Версия и загрузчик, под которые поставлен набор модов буста.
    pub fps_boost_mc_version: String,
    pub fps_boost_loader: String,
}

impl Default for Instance {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "Новый инстанс".into(),
            mc_version: String::new(),
            loader: "vanilla".into(),
            loader_version: String::new(),
            group: String::new(),
            icon: "grass-block".into(),
            notes: String::new(),
            created_at: 0,
            last_played_at: 0,
            playtime_seconds: 0,
            ram_mb: 0,
            java_path: String::new(),
            java_args: String::new(),
            resolution_w: 0,
            resolution_h: 0,
            account_username: String::new(),
            server_address: String::new(),
            pre_launch_command: String::new(),
            post_exit_command: String::new(),
            fps_boost: false,
            fps_boost_mods: Vec::new(),
            fps_boost_skipped: Vec::new(),
            fps_boost_video: BTreeMap::new(),
            fps_boost_mc_version: String::new(),
            fps_boost_loader: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContentItem {
    pub name: String,
    pub filename: String,
    pub kind: String,
    pub enabled: bool,
    pub size_bytes: u64,
    pub modified_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstanceContent {
    pub mods: Vec<ContentItem>,
    pub resourcepacks: Vec<ContentItem>,
    pub shaderpacks: Vec<ContentItem>,
    pub worlds: Vec<ContentItem>,
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn validate_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 80
        || !id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        return Err("некорректный идентификатор инстанса".into());
    }
    Ok(())
}

pub(crate) fn unique_suffix() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{nanos}-{seq}", std::process::id())
}

pub(crate) fn unique_tmp_path(dest: &Path) -> PathBuf {
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".into());
    parent.join(format!(".{name}.part-{}", unique_suffix()))
}

/// Замена файла без окна, в котором назначения нет. На Windows обычный
/// `rename` не перезаписывает существующий файл, поэтому используется
/// MoveFileEx с REPLACE_EXISTING.
pub(crate) fn atomic_replace_file(tmp: &Path, dest: &Path) -> Result<(), String> {
    if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        extern "system" {
            fn MoveFileExW(existing: *const u16, new: *const u16, flags: u32) -> i32;
        }
        let from: Vec<u16> = tmp.as_os_str().encode_wide().chain(Some(0)).collect();
        let to: Vec<u16> = dest.as_os_str().encode_wide().chain(Some(0)).collect();
        let ok = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0x1 | 0x8) };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        return Ok(());
    }
    #[cfg(not(windows))]
    {
        fs::rename(tmp, dest).map_err(|e| e.to_string())
    }
}

pub(crate) fn write_file_atomic(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = unique_tmp_path(dest);
    let result = (|| -> Result<(), String> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| e.to_string())?;
        file.write_all(bytes).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        atomic_replace_file(&tmp, dest)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn is_windows_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim().to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit()
            && stem.as_bytes()[3] != b'0')
}

/// Один компонент пути, безопасный и на Windows: без разделителей, ADS
/// (`file:stream`), зарезервированных имён и хвостовых точки/пробела,
/// которые Windows молча отбрасывает.
pub(crate) fn safe_path_component(name: &str, allow_leading_dot: bool) -> Result<String, String> {
    if name.is_empty()
        || name.len() > 200
        || name == "."
        || name == ".."
        || name.starts_with(' ')
        || name.ends_with(' ')
        || name.ends_with('.')
        || (!allow_leading_dot && name.starts_with('.'))
        || name.chars().any(|c| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'))
        || is_windows_reserved_name(name)
    {
        return Err(format!("некорректное имя файла: {name}"));
    }
    Ok(name.to_string())
}

pub(crate) fn safe_file_name(name: &str) -> Result<String, String> {
    safe_path_component(name, false)
}

pub(crate) fn validate_mc_version(version: &str) -> Result<(), String> {
    let version = version.trim();
    if version.is_empty()
        || version.len() > 40
        || !version.chars().next().map(|c| c.is_ascii_alphanumeric()).unwrap_or(false)
        || !version.chars().any(|c| c.is_ascii_digit())
        || version.contains("..")
        || version.ends_with('.')
        || version.ends_with('-')
        || !version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
    {
        return Err(format!("некорректная версия Minecraft: {version}"));
    }
    Ok(())
}

pub(crate) fn validate_loader(loader: &str) -> Result<(), String> {
    match loader {
        "vanilla" | "fabric" | "forge" | "neoforge" | "optifine" => Ok(()),
        "quilt" => Err("загрузчик Quilt пока не поддерживается".into()),
        _ => Err(format!("неизвестный загрузчик: {loader}")),
    }
}

fn sync_locks() -> &'static Mutex<HashMap<String, Arc<Mutex<()>>>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    LOCKS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Короткий синхронный lock для read-modify-write метаданных одного инстанса.
/// Его нельзя держать через `.await`.
pub(crate) fn instance_sync_lock(id: &str) -> Arc<Mutex<()>> {
    let mut locks = sync_locks().lock().unwrap_or_else(|e| e.into_inner());
    locks.entry(id.to_string()).or_insert_with(|| Arc::new(Mutex::new(()))).clone()
}

fn install_locks() -> &'static Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    LOCKS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Сериализует долгие установки в один инстанс, не блокируя runtime-потоки.
pub(crate) async fn lock_instance_install(id: &str) -> tokio::sync::OwnedMutexGuard<()> {
    let lock = {
        let mut locks = install_locks().lock().unwrap_or_else(|e| e.into_inner());
        locks.entry(id.to_string()).or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))).clone()
    };
    lock.lock_owned().await
}

#[derive(Default)]
struct InstanceActivity {
    operations: usize,
    running: usize,
}

fn instance_activity() -> &'static Mutex<HashMap<String, InstanceActivity>> {
    static ACTIVE: OnceLock<Mutex<HashMap<String, InstanceActivity>>> = OnceLock::new();
    ACTIVE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Единый guard активности инстанса. Пока он жив, противоположная сторона
/// (запуск против установки/удаления и наоборот) не может начаться.
pub(crate) struct InstanceOperationGuard {
    id: String,
    running: bool,
}

impl Drop for InstanceOperationGuard {
    fn drop(&mut self) {
        let mut active = instance_activity().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(activity) = active.get_mut(&self.id) {
            if self.running {
                activity.running = activity.running.saturating_sub(1);
            } else {
                activity.operations = activity.operations.saturating_sub(1);
            }
            if activity.operations == 0 && activity.running == 0 {
                active.remove(&self.id);
            }
        }
    }
}

/// Операция над только что созданным инстансом, который ещё не мог запуститься.
pub(crate) fn begin_instance_operation(id: &str) -> InstanceOperationGuard {
    let mut active = instance_activity().lock().unwrap_or_else(|e| e.into_inner());
    active.entry(id.to_string()).or_default().operations += 1;
    InstanceOperationGuard { id: id.to_string(), running: false }
}

/// Установка/изменение существующего инстанса: запрещено, пока игра работает.
pub(crate) fn try_begin_instance_operation(id: &str) -> Result<InstanceOperationGuard, String> {
    let mut active = instance_activity().lock().unwrap_or_else(|e| e.into_inner());
    let activity = active.entry(id.to_string()).or_default();
    if activity.running > 0 {
        return Err("инстанс сейчас запущен — сначала закрой игру".into());
    }
    activity.operations += 1;
    Ok(InstanceOperationGuard { id: id.to_string(), running: false })
}

/// Опасное изменение/удаление: запрещено и при игре, и при другой операции.
pub(crate) fn try_begin_exclusive_instance_operation(id: &str) -> Result<InstanceOperationGuard, String> {
    let mut active = instance_activity().lock().unwrap_or_else(|e| e.into_inner());
    let activity = active.entry(id.to_string()).or_default();
    if activity.running > 0 {
        return Err("инстанс сейчас запущен — сначала закрой игру".into());
    }
    if activity.operations > 0 {
        return Err("инстанс сейчас занят установкой или другой операцией".into());
    }
    activity.operations += 1;
    Ok(InstanceOperationGuard { id: id.to_string(), running: false })
}

/// Запуск игры: guard держится до выхода игры и post-exit команды.
pub(crate) fn try_begin_running_instance(id: &str) -> Result<InstanceOperationGuard, String> {
    let mut active = instance_activity().lock().unwrap_or_else(|e| e.into_inner());
    let activity = active.entry(id.to_string()).or_default();
    if activity.running > 0 {
        return Err("инстанс уже запущен или запускается".into());
    }
    if activity.operations > 0 {
        return Err("инстанс сейчас занят установкой, удалением или другой операцией".into());
    }
    activity.running += 1;
    Ok(InstanceOperationGuard { id: id.to_string(), running: true })
}

pub(crate) fn ensure_instance_launchable(id: &str) -> Result<(), String> {
    let active = instance_activity().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(activity) = active.get(id) {
        if activity.running > 0 {
            return Err("инстанс уже запущен или запускается".into());
        }
        if activity.operations > 0 {
            return Err("инстанс сейчас занят установкой, удалением или другой операцией".into());
        }
    }
    Ok(())
}

fn instance_running(id: &str) -> bool {
    instance_activity()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(id)
        .map(|activity| activity.running > 0)
        .unwrap_or(false)
}

fn slugify(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(|c| c.to_lowercase()) {
        let piece = match c {
            'а' => "a", 'б' => "b", 'в' => "v", 'г' => "g", 'д' => "d", 'е' => "e",
            'ё' => "yo", 'ж' => "zh", 'з' => "z", 'и' => "i", 'й' => "y", 'к' => "k",
            'л' => "l", 'м' => "m", 'н' => "n", 'о' => "o", 'п' => "p", 'р' => "r",
            'с' => "s", 'т' => "t", 'у' => "u", 'ф' => "f", 'х' => "h", 'ц' => "ts",
            'ч' => "ch", 'ш' => "sh", 'щ' => "shch", 'ъ' => "", 'ы' => "y", 'ь' => "",
            'э' => "e", 'ю' => "yu", 'я' => "ya",
            c if c.is_ascii_alphanumeric() => {
                out.push(c);
                continue;
            }
            _ => "-",
        };
        if piece == "-" {
            if !out.is_empty() && !out.ends_with('-') {
                out.push('-');
            }
        } else {
            out.push_str(piece);
        }
    }
    let slug = out.trim_matches('-').chars().take(64).collect::<String>();
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        "instance".into()
    } else if is_windows_reserved_name(&slug) {
        // CON/AUX/NUL/PRN/COM1/LPT1 и т.п. нельзя использовать как папку
        // на Windows, но имя инстанса из-за этого отклонять не нужно.
        format!("{slug}-instance")
    } else {
        slug
    }
}

/// Атомарно резервирует ID созданием папки: два параллельных создания с
/// одним именем не могут получить один и тот же инстанс.
fn reserve_instance_id(name: &str) -> Result<String, String> {
    let base = slugify(name);
    fs::create_dir_all(paths::instances_dir()).map_err(|e| e.to_string())?;
    for n in 0..10000 {
        let candidate = if n == 0 { base.clone() } else { format!("{base}-{}", n + 1) };
        match fs::create_dir(paths::instance_dir(&candidate)) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    let candidate = format!("{base}-{}", unique_suffix().replace('-', ""));
    let candidate: String = candidate.chars().take(80).collect();
    fs::create_dir(paths::instance_dir(&candidate)).map_err(|e| e.to_string())?;
    Ok(candidate)
}

fn sanitize(instance: &mut Instance) {
    instance.name = instance.name.trim().chars().take(80).collect();
    if instance.name.is_empty() {
        instance.name = "Новый инстанс".into();
    }
    instance.mc_version = instance.mc_version.trim().chars().take(40).collect();
    if !instance.mc_version.is_empty() && validate_mc_version(&instance.mc_version).is_err() {
        instance.mc_version.clear();
    }
    // Quilt не превращаем молча в vanilla: создание/импорт такого инстанса
    // отклоняется validate_loader, а существующий честно остаётся quilt.
    if !matches!(instance.loader.as_str(), "vanilla" | "fabric" | "forge" | "neoforge" | "optifine" | "quilt") {
        instance.loader = "vanilla".into();
    }
    instance.loader_version = instance.loader_version.trim().chars().take(80).collect();
    if instance.loader == "vanilla"
        || !instance.loader_version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
    {
        instance.loader_version.clear();
    }
    instance.group = instance.group.trim().chars().take(40).collect();
    instance.icon = instance.icon.trim().to_string();
    let icon_ok = matches!(
        instance.icon.as_str(),
        "grass-block" | "tnt" | "creeper" | "chest" | "crafting-table" | "furnace"
            | "enchanting-table" | "ender-chest" | "command-block" | "redstone-block"
            | "slime-block" | "sticky-piston" | "sword" | "pickaxe" | "beacon" | "lantern"
            | "campfire" | "bookshelf" | "cake" | "backpack" | "brown-bear" | "blue-shark"
            | "cogwheel" | "cooking-pot" | "couch" | "ender-dragon" | "engine" | "fabric"
            | "forge" | "gizmo" | "globe" | "moobloom" | "mr-pack" | "neoforge" | "orb"
            | "oxygen-distributor" | "pancakes" | "poke-ball" | "quilt" | "sculk-sensor"
            | "skeleton" | "skillet" | "space-helmet" | "terminal" | "tiny-potato" | "tire"
            | "wrench-rinth" | "wrench" | "zombie"
            // Старые SVG-иконки: frontend показывает для них реалистичную замену.
            | "grass" | "diamond" | "emerald" | "heart" | "shield" | "crown" | "star"
            | "moon" | "sun" | "flame" | "snow" | "leaf" | "potion" | "rocket" | "planet"
            | "ghost" | "castle" | "eye" | "compass" | "book"
    ) || (instance.icon.starts_with("https://") && instance.icon.len() <= 2048)
        || (instance.icon.starts_with("data:image/")
            && instance.icon.contains(";base64,")
            && instance.icon.len() <= 3_000_000);
    if !icon_ok {
        instance.icon = "grass-block".into();
    }
    instance.notes = instance.notes.trim().chars().take(500).collect();
    instance.ram_mb = if instance.ram_mb <= 0 { 0 } else { instance.ram_mb.clamp(1024, 65536) };
    instance.java_path = instance.java_path.trim().chars().take(500).collect();
    instance.java_args = instance.java_args.trim().chars().take(1000).collect();
    instance.resolution_w = if instance.resolution_w <= 0 { 0 } else { instance.resolution_w.clamp(320, 7680) };
    instance.resolution_h = if instance.resolution_h <= 0 { 0 } else { instance.resolution_h.clamp(240, 4320) };
    instance.account_username = instance.account_username.trim().chars().take(64).collect();
    instance.server_address = instance.server_address.trim().chars().take(255).collect();
    instance.pre_launch_command = instance.pre_launch_command.trim().chars().take(1000).collect();
    instance.post_exit_command = instance.post_exit_command.trim().chars().take(1000).collect();
    instance.playtime_seconds = instance.playtime_seconds.max(0);
}

/// Поля, которые могут привести к выполнению чужого кода при запуске.
/// При импорте чужого архива они никогда не наследуются.
pub(crate) fn clear_executable_fields(instance: &mut Instance) {
    instance.java_path.clear();
    instance.java_args.clear();
    instance.pre_launch_command.clear();
    instance.post_exit_command.clear();
}

pub fn instance_root(id: &str) -> Result<PathBuf, String> {
    validate_id(id)?;
    Ok(paths::instance_dir(id))
}

pub fn game_dir(id: &str) -> Result<PathBuf, String> {
    validate_id(id)?;
    Ok(paths::instance_game_dir(id))
}

fn ensure_instance_dirs(id: &str) -> Result<PathBuf, String> {
    let game = game_dir(id)?;
    for dir in ["mods", "resourcepacks", "shaderpacks", "saves", "logs", "config", "screenshots", "crash-reports"] {
        fs::create_dir_all(game.join(dir)).map_err(|e| e.to_string())?;
    }
    Ok(game)
}

pub fn ensure_dirs(id: &str) -> Result<PathBuf, String> {
    ensure_instance_dirs(id)
}

pub(crate) fn save_instance(instance: &Instance) -> Result<(), String> {
    validate_id(&instance.id)?;
    let root = paths::instance_dir(&instance.id);
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    ensure_instance_dirs(&instance.id)?;
    let text = serde_json::to_string_pretty(instance).map_err(|e| e.to_string())?;
    write_file_atomic(&root.join("instance.json"), text.as_bytes())
}

pub fn load_instance(id: &str) -> Result<Instance, String> {
    let root = instance_root(id)?;
    let path = root.join("instance.json");
    let metadata = fs::symlink_metadata(&path).map_err(|_| format!("инстанс {id} не найден"))?;
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
        return Err(format!("инстанс {id} не найден"));
    }
    if metadata.len() > MAX_INSTANCE_JSON_BYTES {
        return Err("instance.json слишком большой".into());
    }
    let mut file = fs::File::open(&path).map_err(|_| format!("инстанс {id} не найден"))?;
    let bytes = read_limited(&mut file, MAX_INSTANCE_JSON_BYTES)?;
    let text = String::from_utf8(bytes).map_err(|_| "instance.json не в UTF-8".to_string())?;
    let mut instance: Instance = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    instance.id = id.to_string();
    sanitize(&mut instance);
    Ok(instance)
}

pub fn list_instances() -> Vec<Instance> {
    let mut result = Vec::new();
    if let Ok(entries) = fs::read_dir(paths::instances_dir()) {
        for entry in entries.flatten() {
            if !entry.path().is_dir() {
                continue;
            }
            let id = entry.file_name().to_string_lossy().to_string();
            if validate_id(&id).is_ok() {
                if let Ok(instance) = load_instance(&id) {
                    result.push(instance);
                }
            }
        }
    }
    result.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    result
}

pub fn create_instance(
    name: &str,
    mc_version: &str,
    loader: &str,
    loader_version: &str,
    group: &str,
    icon: &str,
    notes: &str,
) -> Result<Instance, String> {
    let loader = if loader.trim().is_empty() { "vanilla" } else { loader.trim() };
    validate_loader(loader)?;
    if !mc_version.trim().is_empty() {
        validate_mc_version(mc_version)?;
    }
    let id = reserve_instance_id(name)?;
    let _operation = begin_instance_operation(&id);
    let mut instance = Instance {
        id: id.clone(),
        name: name.to_string(),
        mc_version: mc_version.to_string(),
        loader: loader.to_string(),
        loader_version: loader_version.to_string(),
        group: group.to_string(),
        icon: icon.to_string(),
        notes: notes.to_string(),
        created_at: now_secs(),
        ..Instance::default()
    };
    sanitize(&mut instance);
    if let Err(e) = save_instance(&instance) {
        let _ = fs::remove_dir_all(paths::instance_dir(&id));
        return Err(e);
    }
    Ok(instance)
}

fn copy_dir_contents(src: &Path, dst: &Path) -> Result<(), String> {
    let mut counters = (0usize, 0u64);
    copy_dir_contents_inner(src, dst, 0, false, true, &mut counters)
}

/// Копирование без перехода по symlink/junction: ссылка внутри инстанса не
/// должна утягивать в копию или экспорт файлы снаружи.
fn copy_dir_contents_inner(
    src: &Path,
    dst: &Path,
    depth: usize,
    skip_root_instance_json: bool,
    skip_existing: bool,
    counters: &mut (usize, u64),
) -> Result<(), String> {
    if depth > MAX_COPY_DEPTH {
        return Err("слишком глубокая структура папок инстанса".into());
    }
    let src_type = match fs::symlink_metadata(src) {
        Ok(m) => m.file_type(),
        Err(_) => return Ok(()),
    };
    if src_type.is_symlink() || !src_type.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        counters.0 += 1;
        if counters.0 > MAX_ZIP_ENTRIES {
            return Err("в инстансе слишком много файлов".into());
        }
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let file_type = entry.file_type().map_err(|e| e.to_string())?;
        if file_type.is_symlink() {
            continue;
        }
        if depth == 0 && skip_root_instance_json && entry.file_name() == "instance.json" {
            continue;
        }
        if file_type.is_dir() {
            copy_dir_contents_inner(&from, &to, depth + 1, false, skip_existing, counters)?;
        } else if file_type.is_file() {
            if to.exists() {
                if skip_existing {
                    continue;
                }
                return Err(format!("файл уже существует: {}", to.display()));
            }
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            counters.1 = counters.1.saturating_add(size);
            if counters.1 > MAX_ZIP_TOTAL_BYTES {
                return Err("инстанс слишком большой для копирования".into());
            }
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            fs::copy(&from, &to).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Первый запуск после обновления: переносим существующие миры/моды в инстанс «Основной».
pub fn ensure_default(cfg: &AppConfig) -> Vec<Instance> {
    let _ = fs::create_dir_all(paths::instances_dir());
    let marker = paths::instances_dir().join(".xd-migrated");
    let existing = list_instances();
    if !existing.is_empty() {
        // Marker не пишем здесь: если миграция ниже завершилась частично и
        // пользователь удалит созданный инстанс, перенос можно будет повторить.
        return existing;
    }
    if marker.exists() {
        return existing;
    }
    let version = if cfg.last_version.trim().is_empty() {
        paths::installed_versions().into_iter().next().unwrap_or_default()
    } else {
        cfg.last_version.clone()
    };
    let loader = if validate_loader(&cfg.last_loader).is_ok() {
        cfg.last_loader.as_str()
    } else {
        "vanilla"
    };
    let mut migrated = false;
    if let Ok(instance) = create_instance("Основной", &version, loader, "", "", "grass-block", "Перенесён из прежней папки лаунчера") {
        migrated = true;
        if let Ok(game) = game_dir(&instance.id) {
            for dir in ["mods", "resourcepacks", "shaderpacks", "saves", "config", "screenshots"] {
                if copy_dir_contents(&paths::mc_dir().join(dir), &game.join(dir)).is_err() {
                    migrated = false;
                }
            }
            for file in ["options.txt", "servers.dat", "usercache.json"] {
                let from = paths::mc_dir().join(file);
                let to = game.join(file);
                let is_regular = fs::symlink_metadata(&from)
                    .map(|m| m.file_type().is_file())
                    .unwrap_or(false);
                if is_regular && !to.exists() && fs::copy(&from, &to).is_err() {
                    migrated = false;
                }
            }
        } else {
            migrated = false;
        }
    }
    if migrated {
        let _ = fs::write(&marker, "1");
    }
    list_instances()
}

pub fn update_instance(mut instance: Instance) -> Result<Instance, String> {
    validate_id(&instance.id)?;
    let _operation = try_begin_exclusive_instance_operation(&instance.id)?;
    let lock = instance_sync_lock(&instance.id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let existing = load_instance(&instance.id)?;
    if instance.loader.trim().is_empty() {
        instance.loader = "vanilla".into();
    }
    validate_loader(instance.loader.trim())?;
    instance.loader = instance.loader.trim().to_string();
    if !instance.mc_version.trim().is_empty() {
        validate_mc_version(&instance.mc_version)?;
    }
    instance.created_at = existing.created_at;
    instance.last_played_at = existing.last_played_at;
    instance.playtime_seconds = existing.playtime_seconds;
    sanitize(&mut instance);
    // Состояние буста меняет только его собственная команда: снимок настроек
    // из интерфейса не должен стирать список поставленных режимом модов.
    instance.fps_boost = existing.fps_boost;
    instance.fps_boost_mods = existing.fps_boost_mods;
    instance.fps_boost_skipped = existing.fps_boost_skipped;
    instance.fps_boost_video = existing.fps_boost_video;
    instance.fps_boost_mc_version = existing.fps_boost_mc_version;
    instance.fps_boost_loader = existing.fps_boost_loader;
    save_instance(&instance)?;
    Ok(instance)
}

pub fn duplicate_instance(id: &str, new_name: &str) -> Result<Instance, String> {
    let source = load_instance(id)?;
    let name = if new_name.trim().is_empty() {
        format!("{} копия", source.name)
    } else {
        new_name.trim().to_string()
    };
    let _source_operation = try_begin_exclusive_instance_operation(id)?;
    let source = load_instance(id)?;
    let mut copy = source.clone();
    copy.id = reserve_instance_id(&name)?;
    let _copy_operation = begin_instance_operation(&copy.id);
    copy.name = name;
    copy.created_at = now_secs();
    copy.last_played_at = 0;
    copy.playtime_seconds = 0;
    sanitize(&mut copy);
    let from = instance_root(id)?;
    let to = instance_root(&copy.id)?;
    // instance.json источника не копируем: до финального save_instance
    // частичная копия не видна в списке инстансов, а при ошибке удаляется.
    let mut counters = (0usize, 0u64);
    let result = copy_dir_contents_inner(&from, &to, 0, true, false, &mut counters)
        .and_then(|_| save_instance(&copy));
    if let Err(e) = result {
        let _ = fs::remove_dir_all(&to);
        return Err(e);
    }
    Ok(copy)
}

pub fn delete_instance(id: &str) -> Result<(), String> {
    validate_id(id)?;
    let _operation = try_begin_exclusive_instance_operation(id)?;
    let root = instance_root(id)?;
    let lock = instance_sync_lock(id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    if root.exists() {
        fs::remove_dir_all(root).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Откат только что созданного инстанса при ошибке установки модпака.
pub(crate) fn delete_instance_force(id: &str) -> Result<(), String> {
    // Вызывающий держит operation guard только что созданного инстанса,
    // поэтому запуск в этот момент начаться не может. Работающую игру
    // не удаляем даже при откате.
    if instance_running(id) {
        return Err("инстанс сейчас запущен — сначала закрой игру".into());
    }
    let root = instance_root(id)?;
    let lock = instance_sync_lock(id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    if root.exists() {
        fs::remove_dir_all(root).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn mark_launched(id: &str) {
    let lock = instance_sync_lock(id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    if let Ok(mut instance) = load_instance(id) {
        instance.last_played_at = now_secs();
        let _ = save_instance(&instance);
    }
}

pub fn record_playtime(id: &str, seconds: i64) {
    if seconds <= 0 {
        return;
    }
    let lock = instance_sync_lock(id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    if let Ok(mut instance) = load_instance(id) {
        instance.playtime_seconds = instance.playtime_seconds.saturating_add(seconds);
        instance.last_played_at = now_secs();
        let _ = save_instance(&instance);
    }
}

fn dir_size(path: &Path) -> u64 {
    fn inner(path: &Path, depth: usize) -> u64 {
        if depth > MAX_COPY_DEPTH {
            return 0;
        }
        let mut total = 0u64;
        if let Ok(entries) = fs::read_dir(path) {
            for entry in entries.flatten() {
                let Ok(file_type) = entry.file_type() else { continue };
                if file_type.is_symlink() {
                    continue;
                }
                if file_type.is_dir() {
                    total = total.saturating_add(inner(&entry.path(), depth + 1));
                } else if file_type.is_file() {
                    if let Ok(meta) = entry.metadata() {
                        total = total.saturating_add(meta.len());
                    }
                }
            }
        }
        total
    }
    inner(path, 0)
}

fn modified_secs(path: &Path) -> i64 {
    fs::symlink_metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn content_dir(id: &str, kind: &str) -> Result<PathBuf, String> {
    let game = game_dir(id)?;
    let dir = match kind {
        "mods" => game.join("mods"),
        "resourcepacks" => game.join("resourcepacks"),
        "shaderpacks" => game.join("shaderpacks"),
        "worlds" => game.join("saves"),
        "screenshots" => game.join("screenshots"),
        "logs" => game.join("logs"),
        "config" => game.join("config"),
        "game" => game,
        "instance" => instance_root(id)?,
        _ => return Err("неизвестный тип контента".into()),
    };
    Ok(dir)
}

pub fn open_target(id: &str, kind: &str) -> Result<PathBuf, String> {
    let dir = content_dir(id, kind)?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn display_name(filename: &str) -> String {
    let mut name = filename.strip_suffix(".disabled").unwrap_or(filename);
    for ext in [".jar", ".zip"] {
        if let Some(stripped) = name.strip_suffix(ext) {
            name = stripped;
            break;
        }
    }
    name.to_string()
}

fn list_files(id: &str, kind: &str) -> Vec<ContentItem> {
    let Ok(dir) = content_dir(id, kind) else { return Vec::new() };
    let mut result = Vec::new();
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else { continue };
            if file_type.is_symlink() || !file_type.is_file() {
                continue;
            }
            let filename = entry.file_name().to_string_lossy().to_string();
            if filename.starts_with('.') {
                continue;
            }
            result.push(ContentItem {
                name: display_name(&filename),
                enabled: !filename.ends_with(".disabled"),
                size_bytes: entry.metadata().map(|m| m.len()).unwrap_or(0),
                modified_at: modified_secs(&path),
                filename,
                kind: kind.to_string(),
            });
        }
    }
    result.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    result
}

fn list_worlds(id: &str) -> Vec<ContentItem> {
    let Ok(dir) = content_dir(id, "worlds") else { return Vec::new() };
    let mut result = Vec::new();
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else { continue };
            if file_type.is_symlink() || !file_type.is_dir() {
                continue;
            }
            let filename = entry.file_name().to_string_lossy().to_string();
            result.push(ContentItem {
                name: filename.clone(),
                filename,
                kind: "worlds".into(),
                enabled: true,
                size_bytes: dir_size(&path),
                modified_at: modified_secs(&path),
            });
        }
    }
    result.sort_by(|a, b| b.modified_at.cmp(&a.modified_at));
    result
}

pub fn get_content(id: &str) -> Result<InstanceContent, String> {
    load_instance(id)?;
    ensure_instance_dirs(id)?;
    Ok(InstanceContent {
        mods: list_files(id, "mods"),
        resourcepacks: list_files(id, "resourcepacks"),
        shaderpacks: list_files(id, "shaderpacks"),
        worlds: list_worlds(id),
    })
}

fn safe_filename(filename: &str) -> Result<String, String> {
    safe_file_name(filename)
}

/// Синхронизирует .xdlauncher-projects.json после rename/delete/toggle из
/// файлового менеджера. Вызывать только под instance_sync_lock.
pub(crate) fn sync_installed_index_locked(
    id: &str,
    folder: &str,
    old_filename: &str,
    new_filename: Option<&str>,
) -> Result<(), String> {
    let game = game_dir(id)?;
    let path = game.join(".xdlauncher-projects.json");
    let Ok(metadata) = fs::symlink_metadata(&path) else {
        return Ok(());
    };
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() || metadata.len() > MAX_INSTANCE_JSON_BYTES {
        return Ok(());
    }
    let Ok(mut file) = fs::File::open(&path) else {
        return Ok(());
    };
    let Ok(bytes) = read_limited(&mut file, MAX_INSTANCE_JSON_BYTES) else {
        return Ok(());
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return Ok(());
    };
    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Ok(());
    };
    let Some(object) = value.as_object_mut() else {
        return Ok(());
    };
    let world_prefix = format!("saves/{old_filename}/");
    let mut changed = false;
    object.retain(|_, entry| {
        let entry_folder = entry.get("folder").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let entry_filename = entry.get("filename").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let filenames: Vec<String> = entry
            .get("filenames")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
            .unwrap_or_default();
        let direct = entry_folder == folder
            && (entry_filename == old_filename || filenames.iter().any(|name| name == old_filename));
        let inside_world = folder == "saves" && entry_folder.starts_with(&world_prefix);
        if inside_world {
            match new_filename {
                Some(new_name) => {
                    let suffix = entry_folder[world_prefix.len()..].to_string();
                    if let Some(slot) = entry.get_mut("folder") {
                        *slot = serde_json::Value::String(format!("saves/{new_name}/{suffix}"));
                        changed = true;
                    }
                }
                None => {
                    changed = true;
                    return false;
                }
            }
        }
        if direct {
            match new_filename {
                Some(new_name) => {
                    if entry_filename == old_filename {
                        if let Some(slot) = entry.get_mut("filename") {
                            *slot = serde_json::Value::String(new_name.to_string());
                        }
                    }
                    if let Some(names) = entry.get_mut("filenames").and_then(|v| v.as_array_mut()) {
                        for name in names.iter_mut() {
                            if name.as_str() == Some(old_filename) {
                                *name = serde_json::Value::String(new_name.to_string());
                            }
                        }
                    }
                    changed = true;
                }
                None => {
                    if filenames.len() > 1 {
                        let remaining: Vec<String> = filenames.into_iter().filter(|name| name != old_filename).collect();
                        if entry_filename == old_filename {
                            if let Some(first) = remaining.first() {
                                if let Some(slot) = entry.get_mut("filename") {
                                    *slot = serde_json::Value::String(first.clone());
                                }
                            }
                        }
                        if let Some(slot) = entry.get_mut("filenames") {
                            *slot = serde_json::json!(remaining);
                        }
                        changed = true;
                    } else {
                        changed = true;
                        return false;
                    }
                }
            }
        }
        true
    });
    if changed {
        let text = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
        write_file_atomic(&path, text.as_bytes())?;
    }
    Ok(())
}

pub fn toggle_content(id: &str, kind: &str, filename: &str, enabled: bool) -> Result<InstanceContent, String> {
    if !matches!(kind, "mods" | "resourcepacks" | "shaderpacks") {
        return Err("этот тип контента нельзя включать и выключать".into());
    }
    let filename = safe_filename(filename)?;
    let _operation = try_begin_exclusive_instance_operation(id)?;
    let lock = instance_sync_lock(id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let dir = content_dir(id, kind)?;
    let from = dir.join(&filename);
    let metadata = fs::symlink_metadata(&from).map_err(|_| "файл не найден".to_string())?;
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
        return Err("файл не найден".into());
    }
    let target_name = if enabled {
        filename.strip_suffix(".disabled").unwrap_or(&filename).to_string()
    } else if filename.ends_with(".disabled") {
        filename.clone()
    } else {
        format!("{filename}.disabled")
    };
    let target_name = safe_filename(&target_name)?;
    let to = dir.join(&target_name);
    if from != to {
        if to.exists() {
            return Err("файл с таким именем уже существует".into());
        }
        fs::rename(&from, &to).map_err(|e| e.to_string())?;
        let index_old = filename.strip_suffix(".disabled").unwrap_or(&filename);
        let index_new = target_name.strip_suffix(".disabled").unwrap_or(&target_name);
        if let Err(e) = sync_installed_index_locked(id, kind, index_old, Some(index_new)) {
            let _ = fs::rename(&to, &from);
            return Err(e);
        }
    }
    get_content(id)
}

pub fn delete_content(id: &str, kind: &str, filename: &str) -> Result<InstanceContent, String> {
    // Явный allowlist: через эту команду нельзя удалить config, logs,
    // instance.json, servers.dat или папку игры целиком.
    if !matches!(kind, "mods" | "resourcepacks" | "shaderpacks" | "worlds") {
        return Err("этот тип контента нельзя удалять этой командой".into());
    }
    let filename = safe_filename(filename)?;
    let _operation = try_begin_exclusive_instance_operation(id)?;
    let lock = instance_sync_lock(id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let path = content_dir(id, kind)?.join(&filename);
    let metadata = fs::symlink_metadata(&path).map_err(|_| "файл не найден".to_string())?;
    if metadata.file_type().is_symlink() || metadata.file_type().is_file() {
        fs::remove_file(&path).map_err(|e| e.to_string())?;
    } else if metadata.file_type().is_dir() {
        if kind != "worlds" {
            return Err("папку нельзя удалить этой командой".into());
        }
        fs::remove_dir_all(&path).map_err(|e| e.to_string())?;
    } else {
        return Err("файл не найден".into());
    }
    let folder = if kind == "worlds" { "saves" } else { kind };
    let index_name = filename.strip_suffix(".disabled").unwrap_or(&filename);
    sync_installed_index_locked(id, folder, index_name, None)?;
    get_content(id)
}

pub(crate) fn read_limited(reader: &mut dyn Read, max_bytes: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let mut limited = (&mut *reader).take(max_bytes.saturating_add(1));
    limited.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > max_bytes {
        return Err("файл в архиве слишком большой".into());
    }
    Ok(bytes)
}

/// Распаковка одной записи с лимитами по фактическим байтам, а не только по
/// заголовку ZIP. Пишет во временный файл и атомарно заменяет назначение,
/// поэтому битая запись не оставляет обрезанный файл на месте.
pub(crate) fn extract_zip_entry_limited(
    entry: &mut dyn Read,
    declared_size: u64,
    dest: &Path,
    total_bytes: &mut u64,
    allow_overwrite: bool,
) -> Result<(), String> {
    if declared_size > MAX_ZIP_FILE_BYTES {
        return Err("один файл в архиве слишком большой".into());
    }
    if total_bytes.saturating_add(declared_size) > MAX_ZIP_TOTAL_BYTES {
        return Err("архив после распаковки слишком большой".into());
    }
    if let Ok(metadata) = fs::symlink_metadata(dest) {
        if metadata.file_type().is_dir() || !allow_overwrite {
            return Err(format!("файл уже существует: {}", dest.display()));
        }
    }
    if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = unique_tmp_path(dest);
    let result = (|| -> Result<u64, String> {
        let mut out = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| e.to_string())?;
        let copied = std::io::copy(&mut (&mut *entry).take(MAX_ZIP_FILE_BYTES + 1), &mut out)
            .map_err(|e| e.to_string())?;
        if copied > MAX_ZIP_FILE_BYTES || total_bytes.saturating_add(copied) > MAX_ZIP_TOTAL_BYTES {
            return Err("архив после распаковки слишком большой".into());
        }
        out.sync_all().map_err(|e| e.to_string())?;
        drop(out);
        if !allow_overwrite && dest.exists() {
            return Err(format!("файл уже существует: {}", dest.display()));
        }
        atomic_replace_file(&tmp, dest)?;
        Ok(copied)
    })();
    match result {
        Ok(copied) => {
            *total_bytes = total_bytes.saturating_add(copied);
            Ok(())
        }
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

fn add_dir_to_zip<W: Write + Seek>(
    writer: &mut zip::ZipWriter<W>,
    base: &Path,
    current: &Path,
    prefix: &str,
    depth: usize,
    counters: &mut (usize, u64),
) -> Result<(), String> {
    if depth > MAX_COPY_DEPTH {
        return Err("слишком глубокая структура папок инстанса".into());
    }
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut entries: Vec<_> = fs::read_dir(current)
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        counters.0 += 1;
        if counters.0 > MAX_ZIP_ENTRIES {
            return Err("в инстансе слишком много файлов для экспорта".into());
        }
        let file_type = entry.file_type().map_err(|e| e.to_string())?;
        if file_type.is_symlink() {
            continue;
        }
        let file_name = entry.file_name().to_string_lossy().to_string();
        if file_name.starts_with('.') && file_name.contains(".part-") {
            continue;
        }
        let path = entry.path();
        let rel = path.strip_prefix(base).map_err(|e| e.to_string())?;
        let rel_text = rel.to_string_lossy().replace('\\', "/");
        if rel.components().count() == 1 && matches!(rel_text.as_str(), "logs" | "crash-reports") {
            continue;
        }
        let zip_name = format!("{prefix}/{rel_text}");
        if file_type.is_dir() {
            writer.start_file(format!("{zip_name}/"), options).map_err(|e| e.to_string())?;
            add_dir_to_zip(writer, base, &path, prefix, depth + 1, counters)?;
        } else if file_type.is_file() {
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if counters.1.saturating_add(size) > MAX_ZIP_TOTAL_BYTES {
                return Err("инстанс слишком большой для экспорта".into());
            }
            writer.start_file(zip_name, options).map_err(|e| e.to_string())?;
            let mut file = fs::File::open(&path).map_err(|e| e.to_string())?;
            let remaining = MAX_ZIP_TOTAL_BYTES.saturating_sub(counters.1);
            let copied = std::io::copy(&mut (&mut file).take(remaining.saturating_add(1)), writer).map_err(|e| e.to_string())?;
            counters.1 = counters.1.saturating_add(copied);
            if counters.1 > MAX_ZIP_TOTAL_BYTES {
                return Err("инстанс слишком большой для экспорта".into());
            }
        }
    }
    Ok(())
}

pub fn export_instance(id: &str) -> Result<String, String> {
    let _operation = try_begin_exclusive_instance_operation(id)?;
    let mut instance = load_instance(id)?;
    // Экспорт может уйти другому человеку: команды запуска и путь к Java
    // в архив не кладём.
    clear_executable_fields(&mut instance);
    let game = ensure_instance_dirs(id)?;
    let exports = paths::mc_dir().join("exports");
    fs::create_dir_all(&exports).map_err(|e| e.to_string())?;
    let dest = exports.join(format!("{}-{}-{}.zip", slugify(&instance.name), now_secs(), unique_suffix()));
    let tmp = exports.join(format!(".export-{}.zip.part", unique_suffix()));
    let result = (|| -> Result<(), String> {
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| e.to_string())?;
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer.start_file("instance.json", options).map_err(|e| e.to_string())?;
        writer
            .write_all(serde_json::to_string_pretty(&instance).map_err(|e| e.to_string())?.as_bytes())
            .map_err(|e| e.to_string())?;
        let mut counters = (0usize, 0u64);
        add_dir_to_zip(&mut writer, &game, &game, ".minecraft", 0, &mut counters)?;
        let file = writer.finish().map_err(|e| e.to_string())?;
        drop(file);
        atomic_replace_file(&tmp, &dest)
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(dest.to_string_lossy().to_string())
}

pub fn import_instance_zip(path: &str, fallback_version: &str, fallback_loader: &str) -> Result<Instance, String> {
    let file = fs::File::open(path).map_err(|e| format!("не удалось открыть ZIP: {e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("некорректный ZIP: {e}"))?;
    if archive.len() > MAX_ZIP_ENTRIES {
        return Err("в ZIP слишком много записей".into());
    }
    let mut names = Vec::new();
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| e.to_string())?;
        if entry.name().len() > 4096 {
            return Err("в ZIP слишком длинное имя записи".into());
        }
        names.push(entry.name().replace('\\', "/"));
    }
    let metadata_name = names
        .iter()
        .filter(|n| n.as_str() == "instance.json" || n.ends_with("/instance.json"))
        .min_by_key(|n| n.matches('/').count())
        .cloned();
    let prefix = metadata_name
        .as_deref()
        .map(|n| n.strip_suffix("instance.json").unwrap_or("").to_string())
        .unwrap_or_default();
    let mut instance = Instance::default();
    if let Some(name) = &metadata_name {
        let mut entry = archive.by_name(name).map_err(|e| e.to_string())?;
        if entry.size() > MAX_INSTANCE_JSON_BYTES {
            return Err("instance.json в архиве слишком большой".into());
        }
        let bytes = read_limited(&mut entry, MAX_INSTANCE_JSON_BYTES)?;
        let text = String::from_utf8(bytes).map_err(|_| "instance.json не в UTF-8".to_string())?;
        instance = serde_json::from_str(&text).map_err(|e| format!("instance.json: {e}"))?;
    } else if let Some(stem) = Path::new(path).file_stem() {
        instance.name = stem.to_string_lossy().to_string();
    }
    // Чужой архив не должен задавать команды запуска, Java, аккаунт или
    // сервер автоподключения.
    clear_executable_fields(&mut instance);
    instance.account_username.clear();
    instance.server_address.clear();
    if instance.mc_version.trim().is_empty() {
        instance.mc_version = fallback_version.trim().to_string();
    }
    if instance.mc_version.trim().is_empty() {
        return Err("в архиве не указана версия Minecraft".into());
    }
    validate_mc_version(&instance.mc_version)?;
    instance.mc_version = instance.mc_version.trim().to_string();
    if instance.loader.trim().is_empty() {
        instance.loader = if fallback_loader.trim().is_empty() { "vanilla".into() } else { fallback_loader.trim().to_string() };
    }
    validate_loader(instance.loader.trim())?;
    instance.loader = instance.loader.trim().to_string();
    instance.created_at = now_secs();
    instance.last_played_at = 0;
    instance.playtime_seconds = 0;
    sanitize(&mut instance);
    instance.id = reserve_instance_id(&instance.name)?;
    let _operation = begin_instance_operation(&instance.id);
    let root = instance_root(&instance.id)?;
    let game = match ensure_instance_dirs(&instance.id) {
        Ok(game) => game,
        Err(e) => {
            let _ = fs::remove_dir_all(&root);
            return Err(e);
        }
    };
    let has_metadata = metadata_name.is_some();
    // Инстанс не виден в списке, пока не записан instance.json в самом
    // конце; любая ошибка импорта удаляет зарезервированную папку целиком.
    let result = (|| -> Result<(), String> {
        let mut total_bytes = 0u64;
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
            if entry.enclosed_name().is_none() {
                return Err("в ZIP есть небезопасный путь".into());
            }
            if entry.unix_mode().map(|mode| mode & 0o170000 == 0o120000).unwrap_or(false) {
                continue;
            }
            let entry_name = entry.name().replace('\\', "/");
            if !prefix.is_empty() && !entry_name.starts_with(&prefix) {
                continue;
            }
            let rel_text = entry_name.strip_prefix(&prefix).unwrap_or(&entry_name).trim_start_matches('/');
            if rel_text.is_empty() || rel_text.eq_ignore_ascii_case("instance.json") {
                continue;
            }
            let mut rel = PathBuf::new();
            for part in rel_text.split('/') {
                if part.is_empty() || part == "." {
                    continue;
                }
                rel.push(safe_path_component(part, true)?);
            }
            if rel.as_os_str().is_empty() {
                continue;
            }
            let first = rel.components().next().and_then(|c| match c {
                Component::Normal(part) => part.to_str().map(String::from),
                _ => None,
            }).unwrap_or_default();
            let known_game_entry = matches!(
                first.as_str(),
                "mods" | "resourcepacks" | "shaderpacks" | "saves" | "config" | "screenshots"
                    | "logs" | "crash-reports" | "options.txt" | "servers.dat" | "usercache.json"
                    | ".xdlauncher-projects.json"
            );
            let dest = if first == ".minecraft" {
                root.join(&rel)
            } else if has_metadata && !known_game_entry {
                root.join(&rel)
            } else {
                game.join(&rel)
            };
            if !dest.starts_with(&root) {
                return Err("в ZIP есть небезопасный путь".into());
            }
            if entry.is_dir() {
                fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
            } else {
                let declared_size = entry.size();
                extract_zip_entry_limited(&mut entry, declared_size, &dest, &mut total_bytes, false)?;
            }
        }
        save_instance(&instance)
    })();
    if let Err(e) = result {
        let _ = fs::remove_dir_all(&root);
        return Err(e);
    }
    Ok(instance)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn safe_components_reject_windows_aliases() {
        assert!(safe_file_name("normal.jar").is_ok());
        assert!(safe_file_name("CON.jar").is_err());
        assert!(safe_file_name("mod.jar:stream").is_err());
        assert!(safe_file_name("mod.jar. ").is_err());
        assert!(safe_file_name("../mod.jar").is_err());
        assert!(safe_file_name(".hidden").is_err());
        assert!(safe_path_component(".minecraft", true).is_ok());
    }

    #[test]
    fn versions_loaders_and_executable_fields_are_strict() {
        assert!(validate_mc_version("1.21.1").is_ok());
        assert!(validate_mc_version("../1.21.1").is_err());
        assert!(validate_mc_version("1..21").is_err());
        assert!(validate_loader("fabric").is_ok());
        assert!(validate_loader("quilt").is_err());
        let mut instance = Instance {
            java_path: "java".into(),
            java_args: "-Xmx4G".into(),
            pre_launch_command: "before".into(),
            post_exit_command: "after".into(),
            ..Instance::default()
        };
        clear_executable_fields(&mut instance);
        assert!(instance.java_path.is_empty());
        assert!(instance.java_args.is_empty());
        assert!(instance.pre_launch_command.is_empty());
        assert!(instance.post_exit_command.is_empty());
    }

    #[test]
    fn slugify_reserved_windows_names_get_safe_ids() {
        for name in ["CON", "aux", "Nul", "PRN", "COM1", "lpt9"] {
            let id = slugify(name);
            assert!(!is_windows_reserved_name(&id), "{name} -> {id}");
            assert!(validate_id(&id).is_ok(), "{name} -> {id}");
        }
        assert_eq!(slugify("CON"), "con-instance");
        assert_eq!(slugify("COM1"), "com1-instance");
    }

    #[test]
    fn activity_guard_blocks_launch_and_mutation_both_ways() {
        let id = format!("test-{}", unique_suffix());
        let operation = begin_instance_operation(&id);
        assert!(try_begin_running_instance(&id).is_err());
        assert!(try_begin_exclusive_instance_operation(&id).is_err());
        drop(operation);
        let running = try_begin_running_instance(&id).unwrap();
        assert!(try_begin_instance_operation(&id).is_err());
        assert!(try_begin_exclusive_instance_operation(&id).is_err());
        assert!(try_begin_running_instance(&id).is_err());
        drop(running);
        assert!(try_begin_instance_operation(&id).is_ok());
    }

    #[test]
    fn limited_extraction_does_not_overwrite() {
        let base = std::env::temp_dir().join(format!("xdinstances-test-{}", unique_suffix()));
        fs::create_dir_all(&base).unwrap();
        let dest = base.join("file.txt");
        let mut total = 0u64;
        let mut input = Cursor::new(b"hello".to_vec());
        extract_zip_entry_limited(&mut input, 5, &dest, &mut total, false).unwrap();
        assert_eq!(fs::read_to_string(&dest).unwrap(), "hello");
        assert_eq!(total, 5);
        let mut replacement = Cursor::new(b"again".to_vec());
        assert!(extract_zip_entry_limited(&mut replacement, 5, &dest, &mut total, false).is_err());
        assert_eq!(fs::read_to_string(&dest).unwrap(), "hello");
        let mut limited = Cursor::new(b"123456".to_vec());
        assert!(read_limited(&mut limited, 5).is_err());
        let _ = fs::remove_dir_all(base);
    }
}
