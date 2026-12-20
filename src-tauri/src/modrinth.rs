//! Каталог Modrinth в стиле Modrinth App: поиск v3 (new_filters), теги, страница проекта,
//! версии, установка конкретной версии с обязательными зависимостями, модпаки (.mrpack)
//! и учёт установленных проектов инстанса (.xdlauncher-projects.json в папке игры).

use crate::instances;
use crate::net;
use crate::services::{parse_version, urlencoding, ModrinthFile, ModrinthVersion};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha512};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

const API: &str = "https://api.modrinth.com";
const INDEX_FILE: &str = ".xdlauncher-projects.json";

// ---------- HTTP-слой Modrinth: повторы, кэш и понятные ошибки ----------
//
// Modrinth периодически отвечает 429/502/503 или рвёт соединение. Раньше любой
// такой ответ сразу всплывал в UI, а список модов очищался. Теперь запрос
// повторяется с нарастающей паузой, успешный ответ кэшируется, а при полном
// отказе отдаётся последний удачный кэш.

struct CacheEntry {
    at: Instant,
    value: Value,
}

fn api_cache() -> &'static Mutex<HashMap<String, CacheEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<String, CacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cache_get(key: &str, max_age: Duration) -> Option<Value> {
    let cache = api_cache().lock().ok()?;
    let entry = cache.get(key)?;
    (entry.at.elapsed() <= max_age).then(|| entry.value.clone())
}

fn cache_put(key: &str, value: &Value) {
    if let Ok(mut cache) = api_cache().lock() {
        cache.retain(|_, e| e.at.elapsed() < Duration::from_secs(7 * 24 * 3600));
        while cache.len() >= 96 && !cache.contains_key(key) {
            let Some(oldest) = cache.iter().min_by_key(|(_, e)| e.at).map(|(k, _)| k.clone()) else { break };
            cache.remove(&oldest);
        }
        cache.insert(key.to_string(), CacheEntry { at: Instant::now(), value: value.clone() });
    }
}

fn api_locks() -> &'static Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    LOCKS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn api_lock(url: &str) -> Arc<tokio::sync::Mutex<()>> {
    let mut locks = api_locks().lock().unwrap_or_else(|e| e.into_inner());
    if locks.len() > 256 {
        locks.retain(|_, lock| Arc::strong_count(lock) > 1);
    }
    locks.entry(url.to_string()).or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))).clone()
}

fn retry_delay(error: &str, attempt: u32) -> Duration {
    let lower = error.to_ascii_lowercase();
    if lower.contains("429") {
        if let Some(pos) = lower.find("retry-after") {
            let digits: String = lower[pos..].chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(seconds) = digits.parse::<u64>() {
                return Duration::from_secs(seconds.clamp(1, 60));
            }
        }
        return Duration::from_secs(2u64 << attempt.min(3));
    }
    Duration::from_millis(500 * (1u64 << attempt.min(3)) + (attempt as u64 * 137) % 180)
}

/// 400/401/403/404/422 повторять бессмысленно — это не сеть, а сам запрос.
fn retryable(error: &str) -> bool {
    let e = error.to_ascii_lowercase();
    !["status client error (400", "status client error (401", "status client error (403", "status client error (404", "status client error (422"]
        .iter()
        .any(|p| e.contains(p))
}

fn friendly(error: &str) -> String {
    let e = error.to_ascii_lowercase();
    if e.contains("429") {
        "Modrinth ограничил частоту запросов. Подожди несколько секунд и повтори.".into()
    } else if e.contains("timed out") || e.contains("timeout") {
        "Modrinth не ответил вовремя. Проверь интернет и попробуй ещё раз.".into()
    } else if ["500", "502", "503", "504"].iter().any(|c| e.contains(c)) {
        "Серверы Modrinth временно недоступны. Попробуй через минуту.".into()
    } else {
        let short: String = error.chars().take(180).collect();
        format!("Не удалось связаться с Modrinth. Проверь интернет/VPN и повтори. [{short}]")
    }
}

async fn api_get(path: &str, ttl: Duration, timeout_sec: u64) -> Result<Value, String> {
    let url = format!("{API}{path}");
    if ttl > Duration::ZERO {
        if let Some(v) = cache_get(&url, ttl) {
            return Ok(v);
        }
    }
    // Single-flight: параллельные одинаковые запросы не усиливают rate-limit.
    let lock = api_lock(&url);
    let _guard = lock.lock().await;
    if ttl > Duration::ZERO {
        if let Some(v) = cache_get(&url, ttl) {
            return Ok(v);
        }
    }
    let mut last = String::new();
    for attempt in 0..3u32 {
        match net::get_json(&url, timeout_sec).await {
            Ok(v) => {
                cache_put(&url, &v);
                return Ok(v);
            }
            Err(e) => {
                last = e;
                if attempt == 2 || !retryable(&last) {
                    break;
                }
                tokio::time::sleep(retry_delay(&last, attempt)).await;
            }
        }
    }
    // Устаревший кэш лучше пустого экрана: отдаём последнее удачное значение.
    if let Some(v) = cache_get(&url, Duration::from_secs(7 * 24 * 3600)) {
        return Ok(v);
    }
    Err(friendly(&last))
}

// ---------- поиск и теги ----------

/// Поиск как в Modrinth App: `/v3/search` с выражением `new_filters`.
pub async fn search(query: &str, filters: &str, index: &str, offset: u32, limit: u32) -> Result<Value, String> {
    let index = match index {
        "relevance" | "downloads" | "follows" | "newest" | "updated" => index,
        _ => "relevance",
    };
    let mut path = format!(
        "/v3/search?query={}&index={index}&offset={}&limit={}",
        urlencoding(query.trim()),
        offset.min(10_000),
        limit.clamp(1, 100)
    );
    if !filters.trim().is_empty() {
        path.push_str("&new_filters=");
        path.push_str(&urlencoding(filters.trim()));
    }
    api_get(&path, Duration::from_secs(60), 15).await
}

/// `/v2/tag/{category|loader|game_version}` — теги статичны, кэш на 6 часов.
pub async fn tags(kind: &str) -> Result<Value, String> {
    if !matches!(kind, "category" | "loader" | "game_version") {
        return Err("неизвестный тип тегов".into());
    }
    api_get(&format!("/v2/tag/{kind}"), Duration::from_secs(6 * 3600), 15).await
}

// ---------- проект и версии ----------

pub async fn project(id: &str) -> Result<Value, String> {
    let id = clean_id(id)?;
    let project = api_get(&format!("/v2/project/{id}"), Duration::from_secs(600), 20).await?;
    let members = api_get(&format!("/v2/project/{id}/members"), Duration::from_secs(1800), 15)
        .await
        .unwrap_or(Value::Array(vec![]));
    Ok(json!({ "project": project, "members": members }))
}

pub async fn versions(id: &str, loaders: &[String], game_versions: &[String]) -> Result<Vec<ModrinthVersion>, String> {
    let id = clean_id(id)?;
    if loaders.len() > 16 || game_versions.len() > 16 {
        return Err("слишком много фильтров версий".into());
    }
    for value in loaders.iter().chain(game_versions.iter()) {
        if value.is_empty() || value.len() > 40 || !value.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+')) {
            return Err("некорректный фильтр версий".into());
        }
    }
    let mut path = format!("/v2/project/{id}/version");
    let mut params = Vec::new();
    if !loaders.is_empty() {
        params.push(format!("loaders={}", urlencoding(&serde_json::to_string(loaders).unwrap_or_default())));
    }
    if !game_versions.is_empty() {
        params.push(format!("game_versions={}", urlencoding(&serde_json::to_string(game_versions).unwrap_or_default())));
    }
    if !params.is_empty() {
        path.push('?');
        path.push_str(&params.join("&"));
    }
    let r = api_get(&path, Duration::from_secs(180), 20).await?;
    Ok(r.as_array().map(|a| a.iter().map(parse_version).collect()).unwrap_or_default())
}

async fn version(id: &str) -> Result<ModrinthVersion, String> {
    let id = clean_id(id)?;
    Ok(parse_version(&api_get(&format!("/v2/version/{id}"), Duration::from_secs(6 * 3600), 20).await?))
}

fn clean_id(id: &str) -> Result<&str, String> {
    let id = id.trim();
    if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err("некорректный ID проекта Modrinth".into());
    }
    Ok(id)
}

/// Загрузчик инстанса -> загрузчик Modrinth для модов.
fn mod_loader(instance_loader: &str) -> Option<&'static str> {
    match instance_loader {
        "fabric" => Some("fabric"),
        "forge" => Some("forge"),
        "neoforge" => Some("neoforge"),
        _ => None,
    }
}

/// Лучшая версия проекта под инстанс: совпадающая версия игры (+ загрузчик для модов), релиз предпочтительнее.
async fn best_version(project_id: &str, project_type: &str, mc: &str, loader: &str) -> Result<Option<ModrinthVersion>, String> {
    let loaders: Vec<String> = match project_type {
        "mod" => match mod_loader(loader) {
            Some(l) => vec![l.to_string()],
            None => return Ok(None),
        },
        "datapack" => vec!["datapack".into()],
        _ => vec![],
    };
    let list = versions(project_id, &loaders, &[mc.to_string()]).await?;
    let compatible: Vec<_> = list.into_iter().filter(|v| {
        v.game_versions.iter().any(|g| g == mc)
            && match project_type {
                "mod" => mod_loader(loader).map(|l| v.loaders.iter().any(|x| x == l)).unwrap_or(false),
                "datapack" => v.loaders.is_empty() || v.loaders.iter().any(|x| x == "datapack"),
                "resourcepack" => v.loaders.is_empty() || v.loaders.iter().any(|x| x == "minecraft"),
                "shader" => v.loaders.is_empty() || v.loaders.iter().any(|x| matches!(x.as_str(), "iris" | "optifine" | "canvas" | "vanilla")),
                _ => false,
            }
    }).collect();
    Ok(compatible.iter().find(|v| v.version_type == "release").or_else(|| compatible.first()).cloned())
}

// ---------- индекс установленного ----------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct InstalledProject {
    pub project_id: String,
    pub version_id: String,
    pub version_number: String,
    pub project_type: String,
    pub title: String,
    pub filename: String,
    /// Все файлы/миры проекта; filename оставлен для совместимости как первый.
    #[serde(default)]
    pub filenames: Vec<String>,
    /// Папка относительно .minecraft (mods, resourcepacks, shaderpacks, saves/<мир>/datapacks).
    pub folder: String,
}

fn index_path(instance_id: &str) -> Result<PathBuf, String> {
    Ok(instances::game_dir(instance_id)?.join(INDEX_FILE))
}

pub(crate) fn load_index(instance_id: &str) -> BTreeMap<String, InstalledProject> {
    let Ok(path) = index_path(instance_id) else { return BTreeMap::new() };
    let Ok(metadata) = std::fs::symlink_metadata(&path) else { return BTreeMap::new() };
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() || metadata.len() > instances::MAX_INSTANCE_JSON_BYTES {
        return BTreeMap::new();
    }
    let Ok(mut file) = std::fs::File::open(&path) else { return BTreeMap::new() };
    let Ok(bytes) = instances::read_limited(&mut file, instances::MAX_INSTANCE_JSON_BYTES) else { return BTreeMap::new() };
    String::from_utf8(bytes)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Вызывать под instance_sync_lock, если индекс меняется как read-modify-write.
pub(crate) fn save_index(instance_id: &str, index: &BTreeMap<String, InstalledProject>) -> Result<(), String> {
    let text = serde_json::to_string_pretty(index).map_err(|e| e.to_string())?;
    instances::write_file_atomic(&index_path(instance_id)?, text.as_bytes())
}

fn entry_exists(game: &Path, e: &InstalledProject) -> bool {
    let Ok(folder) = safe_relative(&e.folder) else { return false };
    let dir = game.join(folder);
    let names: Vec<&str> = if e.filenames.is_empty() {
        vec![e.filename.as_str()]
    } else {
        e.filenames.iter().map(String::as_str).collect()
    };
    names.iter().any(|name| {
        let Ok(name) = safe_name(name) else { return false };
        let path = dir.join(&name);
        let disabled = dir.join(format!("{name}.disabled"));
        [path, disabled].iter().any(|p| {
            std::fs::symlink_metadata(p)
                .map(|m| !m.file_type().is_symlink() && (m.file_type().is_file() || m.file_type().is_dir()))
                .unwrap_or(false)
        })
    })
}

/// Установленные проекты инстанса; записи, чьи файлы удалили вручную, отбрасываются.
pub fn installed(instance_id: &str) -> Result<BTreeMap<String, InstalledProject>, String> {
    instances::validate_id(instance_id)?;
    let lock = instances::instance_sync_lock(instance_id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let game = instances::game_dir(instance_id)?;
    let index = load_index(instance_id);
    let alive: BTreeMap<_, _> = index.iter().filter(|(_, e)| entry_exists(&game, e)).map(|(k, v)| (k.clone(), v.clone())).collect();
    if alive.len() != index.len() {
        let _ = save_index(instance_id, &alive);
    }
    Ok(alive)
}

// ---------- загрузка ----------

pub(crate) fn progress(app: Option<&AppHandle>, value: i64, maximum: i64, status: &str) {
    let Some(app) = app else { return };
    let _ = app.emit("progress", json!({ "value": value, "maximum": maximum, "status": status }));
}

pub(crate) fn safe_name(name: &str) -> Result<String, String> {
    instances::safe_file_name(name)
}

/// Относительный путь без `..`, абсолютных частей, ADS и Windows-алиасов.
pub(crate) fn safe_relative(path: &str) -> Result<PathBuf, String> {
    if path.is_empty() || path.len() > 4096 || path.starts_with('/') || path.starts_with('\\') {
        return Err(format!("небезопасный путь в модпаке: {path}"));
    }
    let mut out = PathBuf::new();
    let mut depth = 0usize;
    for part in path.split(['/', '\\']) {
        if part.is_empty() || part == "." {
            continue;
        }
        depth += 1;
        if depth > 64 {
            return Err(format!("слишком глубокий путь в модпаке: {path}"));
        }
        out.push(instances::safe_path_component(part, true)?);
    }
    if out.as_os_str().is_empty() {
        return Err(format!("пустой путь в модпаке: {path}"));
    }
    Ok(out)
}

fn sha512_file(path: &Path) -> Result<String, String> {
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut h = Sha512::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

pub(crate) struct DownloadedFile {
    pub final_url: String,
    pub content_type: String,
    pub content_disposition: String,
    pub size: u64,
}

/// Потоковое скачивание только по HTTPS с жёстким лимитом фактических байт:
/// сервер не может заполнить диск, просто не прислав Content-Length.
pub(crate) async fn download_https_limited(
    url: &str,
    dest: &Path,
    max_bytes: u64,
    headers: &[(String, String)],
) -> Result<DownloadedFile, String> {
    download_https_limited_expected(url, dest, max_bytes, 0, headers).await
}

pub(crate) async fn download_https_limited_expected(
    url: &str,
    dest: &Path,
    max_bytes: u64,
    expected_size: u64,
    headers: &[(String, String)],
) -> Result<DownloadedFile, String> {
    if !url.starts_with("https://") {
        return Err(format!("небезопасная ссылка: {url}"));
    }
    let _permit = crate::net::download_permit().await?;
    let sensitive_headers = headers.iter().any(|(name, _)| crate::net::is_sensitive_header(name));
    let client = reqwest::Client::builder()
        .user_agent(concat!("xd-launcher/", env!("CARGO_PKG_VERSION"), " (+https://xdlaunch.fun)"))
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(900))
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if !sensitive_headers && attempt.url().scheme() == "https" && attempt.previous().len() < 10 {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
        .map_err(|e| e.to_string())?;
    let mut request = client.get(url);
    for (name, value) in headers {
        let name = reqwest::header::HeaderName::from_bytes(name.as_bytes()).map_err(|e| e.to_string())?;
        let value = reqwest::header::HeaderValue::from_str(value).map_err(|e| e.to_string())?;
        request = request.header(name, value);
    }
    let mut response = request.send().await.map_err(|e| e.to_string())?.error_for_status().map_err(|e| e.to_string())?;
    if response.url().scheme() != "https" {
        return Err("скачивание перенаправлено на небезопасный адрес".into());
    }
    let final_url = response.url().to_string();
    let content_type = response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let content_disposition = response.headers().get(reqwest::header::CONTENT_DISPOSITION).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let limit = if expected_size > 0 { expected_size.min(max_bytes) } else { max_bytes };
    if response.content_length().map(|len| len > limit).unwrap_or(false) {
        return Err("файл превышает ожидаемый размер или лимит установки".into());
    }
    if expected_size > 0 {
        if let Some(len) = response.content_length() {
            if len != expected_size {
                return Err(format!("размер файла не совпал: сервер обещал {len}, ожидалось {expected_size}"));
            }
        }
    }
    if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = instances::unique_tmp_path(dest);
    let result = async {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp).map_err(|e| e.to_string())?;
        let mut total = 0u64;
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| e.to_string())?;
            total = total.checked_add(chunk.len() as u64).ok_or_else(|| "файл слишком большой".to_string())?;
            if total > limit {
                return Err("файл превышает ожидаемый размер или лимит установки".into());
            }
            file.write_all(&chunk).map_err(|e| e.to_string())?;
        }
        if total == 0 {
            return Err("источник отдал пустой файл".into());
        }
        if expected_size > 0 && total != expected_size {
            return Err(format!("размер файла не совпал: получено {total}, ожидалось {expected_size}"));
        }
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        instances::atomic_replace_file(&tmp, dest)?;
        Ok::<u64, String>(total)
    }.await;
    match result {
        Ok(size) => Ok(DownloadedFile { final_url, content_type, content_disposition, size }),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Полная проверка ZIP/JAR: центральный каталог, дубли, symlink-записи,
/// фактический размер и CRC каждой записи, а не только PK-заголовок.
pub(crate) fn validate_zip_archive(path: &Path, project_type: &str) -> Result<(), String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| "файл не является корректным ZIP/JAR".to_string())?;
    if zip.len() == 0 || zip.len() > instances::MAX_ZIP_ENTRIES {
        return Err("в архиве недопустимое число записей".into());
    }
    let mut names = HashSet::new();
    let mut total = 0u64;
    let mut has_file = false;
    let mut semantic_ok = !matches!(project_type, "mod" | "resourcepack" | "datapack" | "shader" | "map");
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        if entry.unix_mode().map(|mode| mode & 0o170000 == 0o120000).unwrap_or(false) {
            return Err("в архиве есть symlink-запись".into());
        }
        let name = entry.name().replace('\\', "/");
        if name.len() > 4096 || !names.insert(name.to_ascii_lowercase()) {
            return Err("в архиве есть дублирующиеся или слишком длинные имена".into());
        }
        if entry.is_dir() {
            continue;
        }
        has_file = true;
        if entry.size() > instances::MAX_ZIP_FILE_BYTES || total.saturating_add(entry.size()) > instances::MAX_ZIP_TOTAL_BYTES {
            return Err("архив после распаковки слишком большой".into());
        }
        let lower = name.to_ascii_lowercase();
        semantic_ok = semantic_ok || match project_type {
            "mod" => lower.ends_with(".class") || matches!(lower.as_str(), "meta-inf/manifest.mf" | "fabric.mod.json" | "mods.toml" | "meta-inf/mods.toml" | "meta-inf/neoforge.mods.toml" | "quilt.mod.json"),
            "resourcepack" | "datapack" => lower == "pack.mcmeta",
            "shader" => lower.starts_with("shaders/") && (lower.ends_with(".fsh") || lower.ends_with(".vsh") || lower.ends_with(".glsl") || lower.ends_with("shaders.properties")),
            "map" => lower == "level.dat" || lower.ends_with("/level.dat"),
            _ => true,
        };
        let copied = std::io::copy(&mut (&mut entry).take(instances::MAX_ZIP_FILE_BYTES + 1), &mut std::io::sink())
            .map_err(|e| format!("повреждённая запись архива {name}: {e}"))?;
        total = total.saturating_add(copied);
        if copied > instances::MAX_ZIP_FILE_BYTES || total > instances::MAX_ZIP_TOTAL_BYTES {
            return Err("архив после распаковки слишком большой".into());
        }
    }
    if !has_file {
        return Err("архив пустой".into());
    }
    if !semantic_ok {
        return Err(format!("архив не похож на контент типа {project_type}"));
    }
    Ok(())
}

pub(crate) fn staging_path(game: &Path, filename: &str) -> PathBuf {
    let safe = safe_name(filename).unwrap_or_else(|_| "download.bin".into());
    game.join(".xdlauncher-tmp").join(format!("{}-{safe}", instances::unique_suffix()))
}

/// Скачивает во временный файл, сверяет размер/sha512/ZIP и только потом
/// атомарно кладёт на место. CDN иногда обрывает соединение — до трёх попыток.
pub(crate) async fn download_verified(url: &str, dest: &Path, sha512: &str) -> Result<(), String> {
    download_verified_limited(url, dest, sha512, instances::MAX_ZIP_FILE_BYTES, 0).await
}

pub(crate) async fn download_verified_limited(
    url: &str,
    dest: &Path,
    sha512: &str,
    max_bytes: u64,
    expected_size: u64,
) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err(format!("небезопасная ссылка: {url}"));
    }
    if expected_size > max_bytes {
        return Err("файл слишком большой для установки".into());
    }
    if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut last = String::new();
    for attempt in 0..3u32 {
        if attempt > 0 {
            tokio::time::sleep(retry_delay(&last, attempt)).await;
        }
        let tmp = instances::unique_tmp_path(dest);
        let attempt_result = async {
            let info = download_https_limited_expected(url, &tmp, max_bytes, expected_size, &[]).await?;
            let size = info.size;
            if size == 0 || size > max_bytes {
                return Err("скачанный файл пустой или слишком большой".into());
            }
            if expected_size > 0 && size != expected_size {
                return Err(format!("размер файла не совпал: получено {size}, ожидалось {expected_size}"));
            }
            if !sha512.is_empty() {
                if sha512.len() != 128 || !sha512.chars().all(|c| c.is_ascii_hexdigit()) {
                    return Err("у файла некорректный sha512".into());
                }
                let actual = sha512_file(&tmp)?;
                if !actual.eq_ignore_ascii_case(sha512) {
                    return Err(format!("контрольная сумма не совпала: {}", dest.display()));
                }
            }
            let lower = dest.to_string_lossy().to_ascii_lowercase();
            if lower.ends_with(".jar") {
                validate_zip_archive(&tmp, "mod")?;
            } else if lower.ends_with(".zip") || lower.ends_with(".mrpack") {
                validate_zip_archive(&tmp, "archive")?;
            }
            instances::atomic_replace_file(&tmp, dest)
        }
        .await;
        match attempt_result {
            Ok(()) => return Ok(()),
            Err(e) => {
                last = e;
                let _ = std::fs::remove_file(&tmp);
            }
        }
    }
    Err(format!("не удалось скачать {}: {last}", dest.display()))
}

/// Коммит уже скачанного staging-файла: коллизии чужих файлов запрещены,
/// disabled-состояние обновления сохраняется, индекс пишется атомарно,
/// при ошибке индекса прежний файл восстанавливается из backup.
pub(crate) fn commit_installed_file(
    instance_id: &str,
    game: &Path,
    index: &mut BTreeMap<String, InstalledProject>,
    mut entry: InstalledProject,
    staged: &Path,
) -> Result<(), String> {
    entry.filename = safe_name(&entry.filename)?;
    if entry.filenames.is_empty() {
        entry.filenames = vec![entry.filename.clone()];
    }
    let folder = safe_relative(&entry.folder)?;
    let lock = instances::instance_sync_lock(instance_id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    // Индекс мог измениться после загрузки вызывающим кодом: под lock
    // перечитываем его, а не коммитим поверх устаревшего снимка.
    *index = load_index(instance_id)
        .into_iter()
        .filter(|(_, e)| entry_exists(game, e))
        .collect();
    for (other_id, other) in index.iter() {
        if other_id == &entry.project_id {
            continue;
        }
        let other_names: Vec<&str> = if other.filenames.is_empty() { vec![other.filename.as_str()] } else { other.filenames.iter().map(String::as_str).collect() };
        if other.folder.eq_ignore_ascii_case(&entry.folder)
            && other_names.iter().any(|name| name.eq_ignore_ascii_case(&entry.filename))
        {
            return Err(format!("файл {} уже принадлежит проекту {}", entry.filename, other.title));
        }
    }
    let dir = game.join(&folder);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let target = dir.join(&entry.filename);
    let target_disabled = dir.join(format!("{}.disabled", entry.filename));
    let old_entry = index.get(&entry.project_id).cloned();
    let owns_target = old_entry.as_ref().map(|old| {
        old.folder.eq_ignore_ascii_case(&entry.folder) && old.filename.eq_ignore_ascii_case(&entry.filename)
    }).unwrap_or(false);
    if !owns_target && (target.exists() || target_disabled.exists()) {
        return Err(format!("файл {} уже существует и не принадлежит этому проекту", entry.filename));
    }
    let mut owned_paths: Vec<PathBuf> = Vec::new();
    if let Some(old) = &old_entry {
        if let Ok(old_folder) = safe_relative(&old.folder) {
            if let Ok(old_name) = safe_name(&old.filename) {
                owned_paths.push(game.join(&old_folder).join(&old_name));
                owned_paths.push(game.join(&old_folder).join(format!("{old_name}.disabled")));
            }
        }
    }
    if owns_target {
        owned_paths.push(target.clone());
        owned_paths.push(target_disabled.clone());
    }
    owned_paths.sort();
    owned_paths.dedup();
    let was_disabled = owned_paths.iter().any(|p| p.to_string_lossy().ends_with(".disabled") && p.is_file())
        && !owned_paths.iter().any(|p| !p.to_string_lossy().ends_with(".disabled") && p.is_file());
    let final_path = if was_disabled { target_disabled.clone() } else { target.clone() };
    let mut backups: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut rollback = |backups: &[(PathBuf, PathBuf)]| {
        for (backup, original) in backups {
            let _ = instances::atomic_replace_file(backup, original);
        }
    };
    for path in owned_paths.iter().filter(|p| p.exists()) {
        if std::fs::symlink_metadata(path).map(|m| m.file_type().is_symlink() || m.file_type().is_dir()).unwrap_or(true) {
            rollback(&backups);
            return Err(format!("нельзя заменить существующий путь {}", path.display()));
        }
        let backup = instances::unique_tmp_path(path);
        if let Err(e) = std::fs::rename(path, &backup) {
            rollback(&backups);
            return Err(e.to_string());
        }
        backups.push((backup, path.clone()));
    }
    if let Err(e) = instances::atomic_replace_file(staged, &final_path) {
        rollback(&backups);
        return Err(e);
    }
    index.insert(entry.project_id.clone(), entry.clone());
    if let Err(e) = save_index(instance_id, index) {
        match old_entry {
            Some(old) => { index.insert(entry.project_id.clone(), old); }
            None => { index.remove(&entry.project_id); }
        }
        let _ = std::fs::remove_file(&final_path);
        rollback(&backups);
        return Err(e);
    }
    for (backup, _) in backups {
        let _ = std::fs::remove_file(backup);
    }
    Ok(())
}

/// Коммит записи индекса для контента, который уже разложен на диск
/// вызывающим кодом (например, миров карты). Проверка коллизий и запись
/// индекса выполняются под тем же lock, что и у обычного коммита файла.
pub(crate) fn commit_installed_entry(instance_id: &str, mut entry: InstalledProject) -> Result<(), String> {
    instances::validate_id(instance_id)?;
    entry.filename = safe_name(&entry.filename)?;
    if entry.filenames.is_empty() {
        entry.filenames = vec![entry.filename.clone()];
    }
    for name in &mut entry.filenames {
        *name = safe_name(name)?;
    }
    let mut seen_names = HashSet::new();
    entry.filenames.retain(|name| seen_names.insert(name.to_ascii_lowercase()));
    if !entry.filenames.iter().any(|name| name.eq_ignore_ascii_case(&entry.filename)) {
        entry.filename = entry.filenames[0].clone();
    }
    let _folder = safe_relative(&entry.folder)?;
    let lock = instances::instance_sync_lock(instance_id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let game = instances::game_dir(instance_id)?;
    let mut index: BTreeMap<String, InstalledProject> = load_index(instance_id)
        .into_iter()
        .filter(|(_, e)| entry_exists(&game, e))
        .collect();
    for (other_id, other) in index.iter() {
        if other_id == &entry.project_id || !other.folder.eq_ignore_ascii_case(&entry.folder) {
            continue;
        }
        let other_names: Vec<&str> = if other.filenames.is_empty() {
            vec![other.filename.as_str()]
        } else {
            other.filenames.iter().map(String::as_str).collect()
        };
        if other_names.iter().any(|name| entry.filenames.iter().any(|own| own.eq_ignore_ascii_case(name))) {
            return Err(format!("файл уже принадлежит проекту {}", other.title));
        }
    }
    index.insert(entry.project_id.clone(), entry);
    save_index(instance_id, &index)
}

/// Куда ставить версию. У мультитиповых проектов (мод + датапак) v2 отдаёт project_type = mod,
/// поэтому смотрим на загрузчики самой версии.
fn install_kind(v: &ModrinthVersion, project_type: &str) -> String {
    let only = |set: &[&str]| !v.loaders.is_empty() && v.loaders.iter().all(|l| set.contains(&l.as_str()));
    if project_type == "modpack" {
        "modpack".into()
    } else if only(&["datapack"]) {
        "datapack".into()
    } else if only(&["minecraft"]) {
        "resourcepack".into()
    } else if only(&["iris", "optifine", "canvas", "vanilla"]) {
        "shader".into()
    } else if v.loaders.iter().any(|l| matches!(l.as_str(), "fabric" | "forge" | "neoforge" | "quilt")) {
        "mod".into()
    } else {
        project_type.into()
    }
}

fn primary_file(v: &ModrinthVersion) -> Result<&ModrinthFile, String> {
    v.files.iter().find(|f| f.primary).or_else(|| v.files.first()).ok_or_else(|| "у версии нет файлов".to_string())
}

pub(crate) fn folder_for(project_type: &str, world: Option<&str>) -> Result<String, String> {
    Ok(match project_type {
        "mod" => "mods".into(),
        "resourcepack" => "resourcepacks".into(),
        "shader" => "shaderpacks".into(),
        "datapack" => {
            let world = world.map(str::trim).filter(|w| !w.is_empty()).ok_or("выбери мир для датапака")?;
            format!("saves/{}/datapacks", safe_name(world)?)
        }
        "modpack" => return Err("модпак ставится как новый инстанс".into()),
        other => return Err(format!("тип «{other}» пока не поддерживается")),
    })
}

pub(crate) fn validate_world(game: &Path, world: Option<&str>) -> Result<String, String> {
    let world = world.map(str::trim).filter(|w| !w.is_empty()).ok_or("выбери мир для датапака")?;
    let world = safe_name(world)?;
    let level = game.join("saves").join(&world).join("level.dat");
    let ok = std::fs::symlink_metadata(&level)
        .map(|m| !m.file_type().is_symlink() && m.file_type().is_file())
        .unwrap_or(false);
    if !ok {
        return Err(format!("мир «{world}» не найден"));
    }
    Ok(world)
}

fn compatible_version(v: &ModrinthVersion, project_type: &str, instance: &instances::Instance) -> bool {
    let game_ok = v.game_versions.iter().any(|available| {
        available == &instance.mc_version
            || instance.mc_version.strip_prefix(available.as_str()).map(|rest| rest.starts_with('.')).unwrap_or(false)
    });
    if !game_ok {
        return false;
    }
    match project_type {
        "mod" => mod_loader(&instance.loader).map(|loader| v.loaders.iter().any(|l| l == loader)).unwrap_or(false),
        "datapack" => v.loaders.is_empty() || v.loaders.iter().any(|l| l == "datapack"),
        "resourcepack" => v.loaders.is_empty() || v.loaders.iter().any(|l| l == "minecraft"),
        "shader" => v.loaders.is_empty() || v.loaders.iter().any(|l| matches!(l.as_str(), "iris" | "optifine" | "canvas" | "vanilla")),
        _ => false,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallResult {
    pub installed: Vec<String>,
    pub skipped: Vec<String>,
}

/// Ставит конкретную версию проекта в инстанс + обязательные зависимости.
/// Вся установка одного инстанса сериализуется, файлы сначала попадают в
/// staging и коммитятся только после проверки совместимости, хэша и архива.
pub async fn install_version(
    app: Option<&AppHandle>,
    version_id: &str,
    instance_id: &str,
    world: Option<&str>,
) -> Result<InstallResult, String> {
    let _install_guard = instances::lock_instance_install(instance_id).await;
    let _operation = instances::try_begin_instance_operation(instance_id)?;
    install_version_inner(app, version_id, instance_id, world).await
}

/// Та же установка для вызывающего, который уже держит install-lock и
/// operation-guard инстанса (режим «Буст FPS» ставит набор из нескольких модов).
pub(crate) async fn install_version_inner(
    app: Option<&AppHandle>,
    version_id: &str,
    instance_id: &str,
    world: Option<&str>,
) -> Result<InstallResult, String> {
    let instance = instances::load_instance(instance_id)?;
    if instance.mc_version.is_empty() {
        return Err("у инстанса не указана версия Minecraft".into());
    }
    let game = instances::ensure_dirs(instance_id)?;
    let mut index = installed(instance_id)?;
    let mut result = InstallResult { installed: vec![], skipped: vec![] };
    let mut queue: VecDeque<(ModrinthVersion, bool, Option<String>)> = VecDeque::new();
    queue.push_back((version(version_id).await?, true, None));
    let mut seen: HashSet<String> = HashSet::new();

    while let Some((v, is_root, required_version_id)) = queue.pop_front() {
        let proj = api_get(&format!("/v2/project/{}", clean_id(&v.project_id)?), Duration::from_secs(600), 20).await?;
        let project_type = install_kind(&v, proj.get("project_type").and_then(|x| x.as_str()).unwrap_or("mod"));
        let title = proj.get("title").and_then(|x| x.as_str()).unwrap_or(&v.project_id).to_string();
        if seen.contains(&v.project_id) {
            continue;
        }
        if seen.len() >= 64 {
            result.skipped.push(format!("{title}: превышен лимит зависимостей"));
            continue;
        }
        seen.insert(v.project_id.clone());
        if project_type == "modpack" {
            return Err("модпак ставится как новый инстанс".into());
        }
        if !compatible_version(&v, &project_type, &instance) {
            let message = format!("{title} {} несовместим с {} {}", v.version_number, instance.loader, instance.mc_version);
            if is_root {
                return Err(message);
            }
            result.skipped.push(message);
            continue;
        }
        if !is_root {
            if let Some(existing) = index.get(&v.project_id).cloned() {
                let existing_ok = match &required_version_id {
                    Some(required) => &existing.version_id == required,
                    None => version(&existing.version_id).await
                        .map(|ev| ev.project_id == v.project_id && compatible_version(&ev, &project_type, &instance))
                        .unwrap_or(false),
                };
                if existing_ok {
                    result.skipped.push(title);
                    continue;
                }
            }
        }
        let folder = if project_type == "datapack" {
            let world = validate_world(&game, world)?;
            folder_for(&project_type, Some(&world))?
        } else {
            folder_for(&project_type, None)?
        };
        let file = primary_file(&v)?.clone();
        let filename = safe_name(&file.filename)?;
        let lower = filename.to_ascii_lowercase();
        let extension_ok = match project_type.as_str() {
            "mod" => lower.ends_with(".jar"),
            "resourcepack" | "datapack" | "shader" => lower.ends_with(".zip"),
            _ => false,
        };
        if !extension_ok {
            let message = format!("{title}: неожиданный тип файла {filename}");
            if is_root {
                return Err(message);
            }
            result.skipped.push(message);
            continue;
        }
        progress(app, -1, -1, &format!("Скачиваю {title} {}", v.version_number));
        let staged = staging_path(&game, &filename);
        let max_bytes = if project_type == "mod" { 1024 * 1024 * 1024 } else { 2 * 1024 * 1024 * 1024 };
        let expected_size = u64::try_from(file.size).unwrap_or(0);
        let download_result = async {
            download_verified_limited(&file.url, &staged, &file.sha512, max_bytes, expected_size).await?;
            validate_zip_archive(&staged, &project_type)
        }.await;
        if let Err(e) = download_result {
            let _ = std::fs::remove_file(&staged);
            if is_root {
                return Err(e);
            }
            result.skipped.push(format!("{title}: {e}"));
            continue;
        }
        let entry = InstalledProject {
            project_id: v.project_id.clone(),
            version_id: v.id.clone(),
            version_number: v.version_number.clone(),
            project_type: project_type.clone(),
            title: title.clone(),
            filename: filename.clone(),
            filenames: vec![filename],
            folder,
        };
        if let Err(e) = commit_installed_file(instance_id, &game, &mut index, entry, &staged) {
            let _ = std::fs::remove_file(&staged);
            if is_root {
                return Err(e);
            }
            result.skipped.push(format!("{title}: {e}"));
            continue;
        }
        result.installed.push(title);

        for dep in v.dependencies.iter().filter(|d| d.dependency_type == "required") {
            if dep.version_id.is_none() && dep.project_id.is_none() {
                if let Some(file_name) = &dep.file_name {
                    result.skipped.push(format!("встроенная зависимость {file_name} уже находится в файле мода"));
                }
                continue;
            }
            let dep_version = match (&dep.version_id, &dep.project_id) {
                (Some(vid), _) => version(vid).await.ok().map(|dv| (dv, Some(vid.clone()))),
                (None, Some(pid)) => {
                    if seen.contains(pid) {
                        continue;
                    }
                    let Ok(pid_clean) = clean_id(pid) else {
                        result.skipped.push(format!("зависимость {pid}: некорректный ID"));
                        continue;
                    };
                    let dep_type = match api_get(&format!("/v2/project/{pid_clean}"), Duration::from_secs(600), 15).await {
                        Ok(p) => p.get("project_type").and_then(|x| x.as_str()).unwrap_or("mod").to_string(),
                        Err(e) => {
                            result.skipped.push(format!("зависимость {pid}: {e}"));
                            continue;
                        }
                    };
                    if matches!(dep_type.as_str(), "modpack" | "map") {
                        result.skipped.push(format!("зависимость {pid}: тип {dep_type} нельзя установить автоматически"));
                        continue;
                    }
                    best_version(pid, &dep_type, &instance.mc_version, &instance.loader).await.ok().flatten().map(|dv| (dv, None))
                }
                _ => None,
            };
            match dep_version {
                Some((dv, required)) => queue.push_back((dv, false, required)),
                None => result.skipped.push(format!(
                    "зависимость {} (нет версии под {} {})",
                    dep.project_id.as_deref().unwrap_or("?"),
                    instance.loader,
                    instance.mc_version
                )),
            }
        }
    }
    progress(app, -1, -1, "готов");
    Ok(result)
}

// ---------- модпаки (.mrpack) ----------

#[derive(Deserialize)]
struct PackFile {
    path: String,
    #[serde(default)]
    hashes: HashMap<String, String>,
    #[serde(default)]
    env: HashMap<String, String>,
    #[serde(default)]
    downloads: Vec<String>,
    #[serde(default, rename = "fileSize")]
    file_size: Option<u64>,
}

#[derive(Deserialize)]
struct PackIndex {
    #[serde(default)]
    name: String,
    #[serde(default)]
    files: Vec<PackFile>,
    #[serde(default)]
    dependencies: HashMap<String, String>,
}

const MAX_PACK_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const MAX_PACK_FILE_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const MAX_PACK_TOTAL_BYTES: u64 = 32 * 1024 * 1024 * 1024;

struct PackJob {
    rel: PathBuf,
    downloads: Vec<String>,
    sha512: String,
    file_size: u64,
}

fn validate_loader_version(version: &str) -> Result<(), String> {
    if version.is_empty()
        || version.len() > 80
        || !version.chars().next().map(|c| c.is_ascii_alphanumeric()).unwrap_or(false)
        || version.contains("..")
        || !version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
    {
        return Err(format!("некорректная версия загрузчика: {version}"));
    }
    Ok(())
}

fn pack_path_forbidden(rel: &Path) -> bool {
    let parts: Vec<String> = rel
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(part) => Some(part.to_string_lossy().to_ascii_lowercase()),
            _ => None,
        })
        .collect();
    if parts.is_empty() {
        return true;
    }
    if matches!(parts[0].as_str(), ".xdlauncher-tmp" | "overrides" | "client-overrides") {
        return true;
    }
    parts.len() == 1
        && matches!(
            parts[0].as_str(),
            ".xdlauncher-projects.json" | "instance.json" | "servers.dat" | "usercache.json" | "usernamecache.json"
        )
}

fn validate_pack_index(index: &PackIndex) -> Result<Vec<PackJob>, String> {
    if index.files.len() > 10_000 {
        return Err("в модпаке слишком много файлов".into());
    }
    let mut jobs = Vec::new();
    let mut destinations = HashSet::new();
    let mut expected_total = 0u64;
    for file in &index.files {
        let client = file.env.get("client").map(String::as_str).unwrap_or("required");
        if !matches!(client, "required" | "optional" | "unsupported") {
            return Err(format!("некорректное значение env.client для {}", file.path));
        }
        if client == "unsupported" {
            continue;
        }
        let rel = safe_relative(&file.path)?;
        if pack_path_forbidden(&rel) {
            return Err(format!("модпак пытается записать служебный файл {}", file.path));
        }
        let destination_key = rel.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
        if !destinations.insert(destination_key) {
            return Err(format!("в модпаке дублируется путь {}", file.path));
        }
        if file.downloads.is_empty() || file.downloads.len() > 8 {
            return Err(format!("некорректный список ссылок для {}", file.path));
        }
        for url in &file.downloads {
            if !url.starts_with("https://") || url.len() > 4096 || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
                return Err(format!("небезопасная ссылка для {}", file.path));
            }
        }
        let sha512 = file.hashes.get("sha512").cloned().unwrap_or_default();
        if sha512.len() != 128 || !sha512.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("у файла {} нет корректного sha512", file.path));
        }
        let file_size = file.file_size.unwrap_or(0);
        if file_size > MAX_PACK_FILE_BYTES {
            return Err(format!("файл {} слишком большой", file.path));
        }
        expected_total = expected_total.saturating_add(file_size);
        if expected_total > MAX_PACK_TOTAL_BYTES {
            return Err("модпак после установки слишком большой".into());
        }
        jobs.push(PackJob { rel, downloads: file.downloads.clone(), sha512, file_size });
    }
    Ok(jobs)
}

fn pack_loader(index: &PackIndex) -> Result<(String, String, String), String> {
    let mc = index.dependencies.get("minecraft").cloned().ok_or("в модпаке не указана версия Minecraft")?;
    instances::validate_mc_version(&mc)?;
    let loader_keys: Vec<&str> = ["fabric-loader", "neoforge", "forge", "quilt-loader"]
        .into_iter()
        .filter(|key| index.dependencies.contains_key(*key))
        .collect();
    if loader_keys.len() > 1 {
        return Err("в модпаке указано несколько загрузчиков".into());
    }
    let (loader, loader_version) = match loader_keys.first().copied() {
        Some("fabric-loader") => ("fabric", index.dependencies["fabric-loader"].clone()),
        Some("neoforge") => ("neoforge", index.dependencies["neoforge"].clone()),
        Some("forge") => ("forge", format!("{}-{}", mc, index.dependencies["forge"])),
        Some("quilt-loader") => return Err("модпаки на Quilt пока не поддерживаются".into()),
        _ => ("vanilla", String::new()),
    };
    if !loader_version.is_empty() {
        validate_loader_version(&loader_version)?;
    }
    Ok((mc, loader.to_string(), loader_version))
}

fn read_pack_index(pack_path: &Path) -> Result<PackIndex, String> {
    validate_zip_archive(pack_path, "archive")?;
    let file = std::fs::File::open(pack_path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    if zip.len() > instances::MAX_ZIP_ENTRIES {
        return Err("в модпаке слишком много записей".into());
    }
    let mut entry = zip.by_name("modrinth.index.json").map_err(|_| "в модпаке нет modrinth.index.json".to_string())?;
    if entry.size() > instances::MAX_INSTANCE_JSON_BYTES {
        return Err("modrinth.index.json слишком большой".into());
    }
    let bytes = instances::read_limited(&mut entry, instances::MAX_INSTANCE_JSON_BYTES)?;
    let text = String::from_utf8(bytes).map_err(|_| "modrinth.index.json не в UTF-8".to_string())?;
    serde_json::from_str(&text).map_err(|e| format!("modrinth.index.json: {e}"))
}

fn validate_pack_file(rel: &Path, dest: &Path) -> Result<(), String> {
    let lower = rel.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    let kind = if lower.starts_with("mods/") && lower.ends_with(".jar") {
        "mod"
    } else if lower.starts_with("resourcepacks/") && lower.ends_with(".zip") {
        "resourcepack"
    } else if lower.starts_with("shaderpacks/") && lower.ends_with(".zip") {
        "shader"
    } else if lower.contains("/datapacks/") && lower.ends_with(".zip") {
        "datapack"
    } else if lower.ends_with(".jar") || lower.ends_with(".zip") {
        "archive"
    } else {
        return Ok(());
    };
    validate_zip_archive(dest, kind)
}

fn extract_pack_overrides(pack_path: &Path, game: &Path) -> Result<(), String> {
    let file = std::fs::File::open(pack_path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    if zip.len() > instances::MAX_ZIP_ENTRIES {
        return Err("в модпаке слишком много записей".into());
    }
    let mut total_bytes = 0u64;
    for prefix in ["overrides/", "client-overrides/"] {
        let mut destinations = HashSet::new();
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            if entry.unix_mode().map(|mode| mode & 0o170000 == 0o120000).unwrap_or(false) {
                return Err("в модпаке есть symlink-запись".into());
            }
            let name = entry.name().replace('\\', "/");
            if name.len() > 4096 {
                return Err("в модпаке слишком длинное имя записи".into());
            }
            let Some(rest) = name.strip_prefix(prefix) else { continue };
            if rest.is_empty() || entry.is_dir() {
                continue;
            }
            let rel = safe_relative(rest)?;
            if pack_path_forbidden(&rel) {
                return Err(format!("модпак пытается записать служебный файл {rest}"));
            }
            let key = rel.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
            if !destinations.insert(key) {
                return Err(format!("в overrides модпака дублируется путь {rest}"));
            }
            let dest = game.join(&rel);
            let declared_size = entry.size();
            instances::extract_zip_entry_limited(&mut entry, declared_size, &dest, &mut total_bytes, true)?;
            if total_bytes > MAX_PACK_TOTAL_BYTES {
                return Err("overrides модпака слишком большие".into());
            }
        }
    }
    Ok(())
}

/// Модпак ставится как новый инстанс: версия игры и загрузчик берутся из modrinth.index.json.
pub async fn install_modpack(app: Option<&AppHandle>, version_id: &str, icon: &str) -> Result<instances::Instance, String> {
    let v = version(version_id).await?;
    let file = v.files.iter().find(|f| f.primary && f.filename.to_ascii_lowercase().ends_with(".mrpack"))
        .or_else(|| v.files.iter().find(|f| f.filename.to_ascii_lowercase().ends_with(".mrpack")))
        .ok_or("у версии нет .mrpack")?
        .clone();
    safe_name(&file.filename)?;
    let expected_size = u64::try_from(file.size).unwrap_or(0);
    if expected_size > MAX_PACK_BYTES {
        return Err("модпак слишком большой".into());
    }
    let proj = api_get(&format!("/v2/project/{}", clean_id(&v.project_id)?), Duration::from_secs(600), 15).await.ok();
    if let Some(project_type) = proj.as_ref().and_then(|p| p.get("project_type")).and_then(|x| x.as_str()) {
        if project_type != "modpack" {
            return Err("выбранный проект не является модпаком".into());
        }
    }
    let title: String = proj.as_ref().and_then(|p| p.get("title")).and_then(|x| x.as_str()).unwrap_or("Модпак").chars().take(120).collect();

    let tmp_dir = std::env::temp_dir().join("xdlauncher-mrpack");
    std::fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
    let pack_path = tmp_dir.join(format!("pack-{}.mrpack", instances::unique_suffix()));
    progress(app, -1, -1, &format!("Скачиваю модпак {title}"));
    let result = async {
        download_verified_limited(&file.url, &pack_path, &file.sha512, MAX_PACK_BYTES, expected_size).await?;
        validate_zip_archive(&pack_path, "archive")?;
        install_modpack_from_path(app, &pack_path, Some(&title), Some(&v.version_number), None, icon).await
    }
    .await;
    let _ = std::fs::remove_file(&pack_path);
    result
}

/// Загруженный пользователем .mrpack ставится тем же путём, что и модпак из каталога.
pub async fn install_modpack_from_bytes(app: Option<&AppHandle>, filename: &str, data_base64: &str, icon: &str) -> Result<instances::Instance, String> {
    let filename = safe_name(filename)?;
    if !filename.to_ascii_lowercase().ends_with(".mrpack") {
        return Err("для загрузки модпака нужен файл .mrpack".into());
    }
    const MAX_UPLOAD_BYTES: usize = 512 * 1024 * 1024;
    if data_base64.len() > ((MAX_UPLOAD_BYTES + 2) / 3) * 4 + 1024 {
        return Err("файл модпака слишком большой".into());
    }
    let bytes = STANDARD.decode(data_base64).map_err(|_| "не удалось прочитать файл модпака".to_string())?;
    if bytes.is_empty() || bytes.len() > MAX_UPLOAD_BYTES {
        return Err("файл модпака пустой или слишком большой".into());
    }
    let tmp_dir = std::env::temp_dir().join("xdlauncher-mrpack");
    std::fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
    let pack_path = tmp_dir.join(format!("upload-{}.mrpack", instances::unique_suffix()));
    let write_result = (|| -> Result<(), String> {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&pack_path).map_err(|e| e.to_string())?;
        file.write_all(&bytes).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())
    })();
    if let Err(e) = write_result {
        let _ = std::fs::remove_file(&pack_path);
        return Err(e);
    }
    let result = install_modpack_from_path(app, &pack_path, None, None, Some(&filename), icon).await;
    let _ = std::fs::remove_file(&pack_path);
    result
}

pub(crate) async fn install_modpack_from_path(
    app: Option<&AppHandle>,
    pack_path: &Path,
    title: Option<&str>,
    version_number: Option<&str>,
    source_name: Option<&str>,
    icon: &str,
) -> Result<instances::Instance, String> {
    let index = read_pack_index(pack_path)?;
    let jobs = validate_pack_index(&index)?;
    let (mc, loader, loader_version) = pack_loader(&index)?;
    let fallback_title: String = title
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .or_else(|| source_name.map(|name| name.trim_end_matches(".mrpack").trim_end_matches(".MRPACK").to_string()))
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| "Модпак".to_string())
        .chars()
        .take(120)
        .collect();
    let name: String = if index.name.trim().is_empty() {
        fallback_title.clone()
    } else {
        index.name.trim().chars().take(120).collect()
    };
    let notes: String = match version_number {
        Some(v) => format!("Modrinth: {fallback_title} {v}"),
        None => format!("Загруженный модпак: {}", source_name.unwrap_or(&fallback_title)),
    }
    .chars()
    .take(500)
    .collect();
    let instance = instances::create_instance(&name, &mc, &loader, &loader_version, "Модпаки", icon, &notes)?;
    let _operation = instances::try_begin_instance_operation(&instance.id)?;

    match fill_modpack(app, &instance.id, jobs, pack_path).await {
        Ok(()) => {
            progress(app, -1, -1, "готов");
            Ok(instance)
        }
        Err(e) => {
            let _ = instances::delete_instance_force(&instance.id);
            progress(app, -1, -1, "ошибка установки модпака");
            Err(e)
        }
    }
}

async fn fill_modpack(app: Option<&AppHandle>, instance_id: &str, jobs: Vec<PackJob>, pack_path: &Path) -> Result<(), String> {
    let game = instances::ensure_dirs(instance_id)?;
    let total = jobs.len() as i64;
    let mut done = 0i64;
    let mut downloaded_total = 0u64;
    let mut stream = futures_util::stream::iter(jobs.into_iter().map(|job| {
        let game = game.clone();
        async move {
            let dest = game.join(&job.rel);
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut last = String::new();
            for url in &job.downloads {
                let result = async {
                    download_verified_limited(url, &dest, &job.sha512, MAX_PACK_FILE_BYTES, job.file_size).await?;
                    validate_pack_file(&job.rel, &dest)?;
                    std::fs::metadata(&dest).map(|m| m.len()).map_err(|e| e.to_string())
                }
                .await;
                match result {
                    Ok(size) => return Ok::<u64, String>(size),
                    Err(e) => {
                        last = e;
                        let _ = std::fs::remove_file(&dest);
                    }
                }
            }
            Err(format!("{}: {last}", job.rel.display()))
        }
    }))
    .buffer_unordered(4);
    while let Some(r) = stream.next().await {
        downloaded_total = downloaded_total.saturating_add(r?);
        if downloaded_total > MAX_PACK_TOTAL_BYTES {
            return Err("модпак после установки слишком большой".into());
        }
        done += 1;
        progress(app, done, total, &format!("Файлы модпака: {done}/{total}"));
    }
    extract_pack_overrides(pack_path, &game)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack_file(path: &str) -> PackFile {
        PackFile {
            path: path.into(),
            hashes: HashMap::from([("sha512".into(), "a".repeat(128))]),
            env: HashMap::new(),
            downloads: vec!["https://example.com/file.jar".into()],
            file_size: Some(1),
        }
    }

    #[test]
    fn pack_index_rejects_duplicates_and_sensitive_paths() {
        let mut index = PackIndex {
            name: "Pack".into(),
            files: vec![pack_file("mods/a.jar"), pack_file("MODS/A.JAR")],
            dependencies: HashMap::from([("minecraft".into(), "1.21.1".into())]),
        };
        assert!(validate_pack_index(&index).is_err());
        index.files = vec![pack_file("servers.dat")];
        assert!(validate_pack_index(&index).is_err());
        index.files = vec![pack_file("mods/a.jar")];
        assert_eq!(validate_pack_index(&index).unwrap().len(), 1);
        assert!(safe_relative("mods/CON.jar").is_err());
        assert!(safe_relative("mods/a.jar:stream").is_err());
        assert_eq!(retry_delay("(429) retry-after: 7", 0), Duration::from_secs(7));
        assert_eq!(retry_delay("(429) retry-after: 999", 0), Duration::from_secs(60));
    }

    /// Живой тест против api.modrinth.com: `cargo test modrinth_live -- --ignored --nocapture`.
    /// Создаёт временный инстанс и удаляет его в конце.
    #[tokio::test]
    #[ignore]
    async fn modrinth_live() {
        let r = search("sodium", "project_types = `mod` AND categories = `fabric` AND game_versions = `1.21.1`", "relevance", 0, 5).await.unwrap();
        assert!(r["total_hits"].as_i64().unwrap() > 0);
        assert!(!tags("category").await.unwrap().as_array().unwrap().is_empty());

        let inst = instances::create_instance("zz-claude-test", "1.21.1", "fabric", "", "", "grass-block", "").unwrap();
        let id = inst.id.clone();
        let result = async {
            // Sodium Extra требует Sodium (зависимость должна подтянуться сама).
            let v = best_version("sodium-extra", "mod", "1.21.1", "fabric").await?.ok_or("нет версии")?;
            let r = install_version(None, &v.id, &id, None).await?;
            println!("install: {r:?}");
            let idx = installed(&id)?;
            println!("index: {:?}", idx.values().map(|e| (&e.title, &e.filename)).collect::<Vec<_>>());
            if idx.len() < 2 { return Err(format!("зависимости не установились: {idx:?}")); }
            // Повторная установка той же версии не должна ломать индекс.
            install_version(None, &v.id, &id, None).await?;
            // Ресурспак.
            let rp = best_version("fresh-animations", "resourcepack", "1.21.1", "fabric").await?.ok_or("нет rp")?;
            install_version(None, &rp.id, &id, None).await?;
            // Датапак без мира — ошибка; с миром — ок. Настоящий мир
            // определяется по level.dat, одной папки недостаточно.
            let test_world = instances::game_dir(&id)?.join("saves/TestWorld");
            std::fs::create_dir_all(&test_world).map_err(|e| e.to_string())?;
            std::fs::write(test_world.join("level.dat"), b"test").map_err(|e| e.to_string())?;
            let dp = best_version("terralith", "datapack", "1.21.1", "fabric").await?.ok_or("нет dp")?;
            if install_version(None, &dp.id, &id, None).await.is_ok() { return Err("датапак без мира не должен ставиться".into()); }
            install_version(None, &dp.id, &id, Some("TestWorld")).await?;
            let idx = installed(&id)?;
            println!("final index: {:?}", idx.values().map(|e| (&e.project_type, &e.folder, &e.filename)).collect::<Vec<_>>());
            Ok::<_, String>(())
        }.await;

        // Модпак: маленькая сборка, ставится новым инстансом.
        let pack = async {
            let vs = versions("fabulously-optimized", &[], &["1.21.1".into()]).await?;
            let v = vs.first().ok_or("нет версии модпака")?;
            let inst = install_modpack(None, &v.id, "chest").await?;
            let mods = std::fs::read_dir(instances::game_dir(&inst.id)?.join("mods")).map(|d| d.count()).unwrap_or(0);
            println!("modpack instance {} {} {} mods={mods}", inst.name, inst.loader, inst.mc_version);
            let _ = instances::delete_instance(&inst.id);
            if mods == 0 { return Err("модпак без модов".to_string()); }
            Ok::<_, String>(())
        }.await;

        let _ = instances::delete_instance(&id);
        result.unwrap();
        pack.unwrap();
    }
}
