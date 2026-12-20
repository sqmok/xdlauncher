//! Внешние каталоги контента: Minecraft Inside, RuMinecraft и CurseForge.
//!
//! Все три источника приводятся к тем же формам данных, что и Modrinth
//! (карточки поиска, проект, версии), поэтому существующий интерфейс каталога
//! работает с ними без отдельной ветки отображения. Установка файлов идёт
//! через тот же индекс установленного, что и у Modrinth.
//!
//! Как устроены источники:
//! - Minecraft Inside: HTML-поиск и страницы проектов, скачивание через
//!   `/download/{id}/` (нужен Referer страницы проекта, иначе редирект назад).
//! - RuMinecraft: HTML-поиск/категории; на странице статьи стоит виджет
//!   addon-repo с id проекта CurseForge, версии и файлы берутся из его API
//!   (`addonrepo.mcoffer.biz`), скачивание — `/releases/{id}/download`.
//! - CurseForge: официальный сайт/API закрыты Cloudflare, поэтому поиск идёт
//!   через Bing site-search + проверку slug, данные проекта и файлов — через
//!   `api.cfwidget.com`, а сами файлы качаются с `edge.forgecdn.net`.

use crate::instances;
use crate::modrinth::{self, InstallResult, InstalledProject};
use crate::paths;
use crate::services::{urlencoding, ModrinthFile, ModrinthVersion};
use futures_util::StreamExt;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};
use tauri::AppHandle;

const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const MI_BASE: &str = "https://minecraft-inside.ru";
const RU_BASE: &str = "https://ruminecraft.ru";
const ADDONREPO: &str = "https://addonrepo.mcoffer.biz";
const CFWIDGET: &str = "https://api.cfwidget.com";
// Minecraft Inside агрессивно режет частые запросы. Держим его страницы в
// одной очереди, не чаще одного запроса в интервал, а после блокировки
// уходим в cooldown и отдаём кэш вместо новых запросов.
const MI_MIN_INTERVAL: Duration = Duration::from_millis(1200);
const MI_COOLDOWN: Duration = Duration::from_secs(90);

pub fn source_name(source: &str) -> &'static str {
    match source {
        "minecraft-inside" => "Minecraft Inside",
        "ruminecraft" => "RuMinecraft",
        "curseforge" => "CurseForge",
        _ => "Каталог",
    }
}

fn check_source(source: &str) -> Result<(), String> {
    match source {
        "minecraft-inside" | "ruminecraft" | "curseforge" => Ok(()),
        _ => Err("неизвестный источник каталога".into()),
    }
}

fn check_type(project_type: &str) -> Result<(), String> {
    match project_type {
        "mod" | "resourcepack" | "datapack" | "map" | "shader" | "modpack" => Ok(()),
        _ => Err("неизвестный тип контента".into()),
    }
}

fn validate_project_locator(source: &str, project_type: &str, id: &str) -> Result<(), String> {
    check_source(source)?;
    check_type(project_type)?;
    match source {
        "minecraft-inside" => {
            let path = mi_path(id)?;
            if mi_type_of_path(&path) != project_type {
                return Err("тип проекта не совпадает с ссылкой Minecraft Inside".into());
            }
        }
        "ruminecraft" => {
            ru_path(id)?;
            if ru_category(project_type).is_none() {
                return Err("RuMinecraft не поддерживает этот тип контента".into());
            }
        }
        _ => {
            if project_type == "datapack" {
                return Err("CurseForge не поддерживает датапаки в этом каталоге".into());
            }
            let (category, _slug) = cf_locator(id)?;
            if category != cf_category(project_type) {
                return Err("тип проекта не совпадает с ссылкой CurseForge".into());
            }
        }
    }
    Ok(())
}

/// Frontend присылает объект версии целиком, но доверять ему нельзя:
/// заново читаем каталог и берём только точное совпадение по source,
/// типу, проекту и id версии. Название и иконка тоже берутся из каталога.
async fn trusted_external_version(
    source: &str,
    project_type: &str,
    project_id: &str,
    supplied: &ModrinthVersion,
) -> Result<(ModrinthVersion, String, String), String> {
    validate_project_locator(source, project_type, project_id)?;
    if supplied.id.is_empty() || supplied.id.len() > 200 {
        return Err("некорректная версия проекта".into());
    }
    let supplied_url = supplied
        .files
        .iter()
        .find(|f| f.primary)
        .or_else(|| supplied.files.first())
        .map(|f| f.url.clone())
        .unwrap_or_default();
    let list = versions(source, project_type, project_id, &[], &[]).await?;
    let version = list
        .into_iter()
        .find(|candidate| {
            candidate.id == supplied.id
                && (supplied_url.is_empty() || candidate.files.iter().any(|f| f.url == supplied_url))
        })
        .ok_or_else(|| "выбранная версия больше недоступна в каталоге — обнови список версий".to_string())?;
    let project_value = project(source, project_type, project_id).await?;
    let title = project_value["project"]["title"]
        .as_str()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| t.chars().take(120).collect::<String>())
        .ok_or_else(|| "каталог не вернул название проекта".to_string())?;
    let icon = project_value["project"]["icon_url"]
        .as_str()
        .and_then(|url| safe_catalog_url("", url))
        .unwrap_or_default();
    Ok((version, title, icon))
}

fn external_version_compatible(
    source: &str,
    project_type: &str,
    version: &ModrinthVersion,
    instance: &instances::Instance,
) -> Result<(), String> {
    if !version.game_versions.is_empty() {
        let direct = version
            .game_versions
            .iter()
            .any(|available| version_matches(&instance.mc_version, available));
        let range = source == "minecraft-inside"
            && version.game_versions.len() >= 2
            && (version.version_number.contains('-') || version.name.contains('-'))
            && {
                let mut sorted = version.game_versions.clone();
                sorted.sort_by(|a, b| version_cmp(a, b));
                version_cmp(&instance.mc_version, &sorted[0]) != std::cmp::Ordering::Less
                    && version_cmp(&instance.mc_version, sorted.last().unwrap()) != std::cmp::Ordering::Greater
            };
        if !direct && !range {
            return Err(format!(
                "версия {} не подходит для Minecraft {}",
                version.version_number, instance.mc_version
            ));
        }
    }
    let loaders: Vec<String> = version.loaders.iter().map(|l| l.to_ascii_lowercase()).collect();
    let loader_ok = match project_type {
        "mod" => loaders.is_empty() || loaders.iter().any(|l| l == &instance.loader),
        "datapack" => loaders.is_empty() || loaders.iter().any(|l| matches!(l.as_str(), "datapack" | "minecraft")),
        "resourcepack" => loaders.is_empty() || loaders.iter().any(|l| matches!(l.as_str(), "minecraft" | "optifine")),
        "shader" => {
            loaders.is_empty()
                || loaders.iter().any(|l| matches!(l.as_str(), "iris" | "optifine" | "canvas" | "vanilla"))
        }
        _ => true,
    };
    if !loader_ok {
        return Err(format!(
            "версия {} не подходит для загрузчика {}",
            version.version_number, instance.loader
        ));
    }
    Ok(())
}

fn normalize_external_filename(raw: &str, project_type: &str) -> Result<String, String> {
    let raw = modrinth::safe_name(raw)?;
    let lower = raw.to_ascii_lowercase();
    let stem = if lower.ends_with(".jar") || lower.ends_with(".zip") {
        &raw[..raw.len() - 4]
    } else if let Some(pos) = raw.rfind('.').filter(|&pos| {
        pos > 0
            && (2..=5).contains(&(raw.len() - pos - 1))
            && raw[pos + 1..].chars().all(|c| c.is_ascii_alphabetic())
    }) {
        return Err(format!("неподдерживаемое расширение файла: {}", &raw[pos..]));
    } else {
        raw.as_str()
    };
    if stem.trim().is_empty() {
        return Err("некорректное имя файла".into());
    }
    let wanted = if project_type == "mod" { "jar" } else { "zip" };
    modrinth::safe_name(&format!("{stem}.{wanted}"))
}

fn external_max_bytes(project_type: &str) -> u64 {
    match project_type {
        "map" => 8 * 1024 * 1024 * 1024,
        "modpack" => 4 * 1024 * 1024 * 1024,
        "resourcepack" | "shader" => 2 * 1024 * 1024 * 1024,
        _ => 1024 * 1024 * 1024,
    }
}

// ---------- HTTP с повторами и кэшем ----------

const MAX_CATALOG_TEXT_BYTES: usize = 16 * 1024 * 1024;
const MAX_TEXT_CACHE_ENTRIES: usize = 128;
const MAX_MI_DISK_CACHE_BYTES: u64 = 64 * 1024 * 1024;

struct CacheEntry {
    at: Instant,
    value: String,
}

fn text_cache() -> &'static Mutex<HashMap<String, CacheEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<String, CacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn headers(extra: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut out = vec![
        ("User-Agent".to_string(), BROWSER_UA.to_string()),
        ("Accept-Language".to_string(), "ru-RU,ru;q=0.9,en;q=0.8".to_string()),
        ("Accept".to_string(), "text/html,application/xhtml+xml,application/json;q=0.9,*/*;q=0.8".to_string()),
    ];
    for (k, v) in extra {
        out.push((k.to_string(), v.to_string()));
    }
    out
}

fn is_mi_url(url: &str) -> bool {
    url.starts_with(MI_BASE)
}

fn is_blocked_error(error: &str) -> bool {
    let e = error.to_ascii_lowercase();
    e.contains("(403")
        || e.contains("(429")
        || e.contains("403 forbidden")
        || e.contains("429 too many")
        || e.contains("cloudflare")
        || e.contains("just a moment")
}

fn mi_cache_key(url: &str) -> String {
    // FNV-1a: стабильный ключ файла кэша без внешних зависимостей.
    let mut hash = 0xcbf29ce484222325u64;
    for b in url.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

fn mi_cache_path(url: &str) -> PathBuf {
    paths::mc_dir().join("cache").join("minecraft-inside").join(format!("{}.html", mi_cache_key(url)))
}

fn read_mi_disk_cache(url: &str, ttl: Duration, allow_stale: bool) -> Option<(String, Duration)> {
    let path = mi_cache_path(url);
    let metadata = std::fs::symlink_metadata(&path).ok()?;
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() || metadata.len() > MAX_CATALOG_TEXT_BYTES as u64 {
        return None;
    }
    let modified = metadata.modified().ok()?;
    let age = SystemTime::now().duration_since(modified).unwrap_or(Duration::MAX);
    if age > ttl && !allow_stale {
        return None;
    }
    let mut file = std::fs::File::open(&path).ok()?;
    let bytes = instances::read_limited(&mut file, MAX_CATALOG_TEXT_BYTES as u64).ok()?;
    String::from_utf8(bytes)
        .ok()
        .filter(|s| !s.is_empty())
        .map(|text| (text, age))
}

fn cleanup_mi_disk_cache(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(SystemTime, PathBuf, u64)> = entries
        .flatten()
        .filter_map(|e| {
            let file_type = e.file_type().ok()?;
            if file_type.is_symlink() || !file_type.is_file() {
                return None;
            }
            let path = e.path();
            if path.extension().map(|ext| ext != "html").unwrap_or(true) {
                return None;
            }
            let metadata = e.metadata().ok()?;
            Some((metadata.modified().ok()?, path, metadata.len()))
        })
        .collect();
    files.sort_by_key(|(modified, _, _)| *modified);
    let mut total: u64 = files.iter().map(|(_, _, size)| *size).sum();
    let mut remove_count = 0usize;
    while files.len() - remove_count > 300 || total > MAX_MI_DISK_CACHE_BYTES {
        total = total.saturating_sub(files[remove_count].2);
        remove_count += 1;
    }
    for (_, path, _) in files.into_iter().take(remove_count) {
        let _ = std::fs::remove_file(path);
    }
}

fn cached_text(url: &str, ttl: Duration, allow_stale: bool) -> Option<String> {
    if let Ok(cache) = text_cache().lock() {
        if let Some(e) = cache.get(url) {
            if e.at.elapsed() <= ttl || allow_stale {
                return Some(e.value.clone());
            }
        }
    }
    if is_mi_url(url) {
        if let Some((text, age)) = read_mi_disk_cache(url, ttl, allow_stale) {
            if let Ok(mut cache) = text_cache().lock() {
                // Сохраняем реальный возраст дискового кэша: устаревшая копия
                // не должна становиться «свежей» только из-за чтения с диска.
                let at = Instant::now().checked_sub(age).unwrap_or_else(Instant::now);
                while cache.len() >= MAX_TEXT_CACHE_ENTRIES && !cache.contains_key(url) {
                    let Some(oldest) = cache.iter().min_by_key(|(_, e)| e.at).map(|(k, _)| k.clone()) else { break };
                    cache.remove(&oldest);
                }
                cache.insert(url.to_string(), CacheEntry { at, value: text.clone() });
            }
            return Some(text);
        }
    }
    None
}

fn store_cached_text(url: &str, text: &str) {
    if text.len() > MAX_CATALOG_TEXT_BYTES {
        return;
    }
    if let Ok(mut cache) = text_cache().lock() {
        cache.retain(|_, e| e.at.elapsed() < Duration::from_secs(7 * 24 * 3600));
        while cache.len() >= MAX_TEXT_CACHE_ENTRIES && !cache.contains_key(url) {
            let Some(oldest) = cache.iter().min_by_key(|(_, e)| e.at).map(|(k, _)| k.clone()) else { break };
            cache.remove(&oldest);
        }
        cache.insert(url.to_string(), CacheEntry { at: Instant::now(), value: text.to_string() });
    }
    if is_mi_url(url) {
        let path = mi_cache_path(url);
        if let Some(dir) = path.parent() {
            if std::fs::create_dir_all(dir).is_ok() && instances::write_file_atomic(&path, text.as_bytes()).is_ok() {
                cleanup_mi_disk_cache(dir);
            }
        }
    }
}

fn evict_cached_text(url: &str) {
    if let Ok(mut cache) = text_cache().lock() {
        cache.remove(url);
    }
    if is_mi_url(url) {
        let _ = std::fs::remove_file(mi_cache_path(url));
    }
}

fn text_locks() -> &'static Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    LOCKS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn text_lock(url: &str) -> Arc<tokio::sync::Mutex<()>> {
    let mut locks = text_locks().lock().unwrap_or_else(|e| e.into_inner());
    if locks.len() > 256 {
        locks.retain(|_, lock| Arc::strong_count(lock) > 1);
    }
    locks.entry(url.to_string()).or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))).clone()
}

fn catalog_retry_delay(error: &str, attempt: u32) -> Duration {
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
    Duration::from_millis(350 * (1u64 << attempt.min(3)))
}

async fn get_text_limited(url: &str, hs: &[(String, String)]) -> Result<String, String> {
    if !url.starts_with("https://") {
        return Err(format!("небезопасная ссылка каталога: {url}"));
    }
    let sensitive_headers = hs.iter().any(|(name, _)| crate::net::is_sensitive_header(name));
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(30))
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
    for (name, value) in hs {
        let name = reqwest::header::HeaderName::from_bytes(name.as_bytes()).map_err(|e| e.to_string())?;
        let value = reqwest::header::HeaderValue::from_str(value).map_err(|e| e.to_string())?;
        request = request.header(name, value);
    }
    let response = request.send().await.map_err(|e| e.to_string())?;
    if response.url().scheme() != "https" {
        return Err("каталог перенаправил запрос на небезопасный адрес".into());
    }
    let status = response.status();
    if !status.is_success() {
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        return Err(format!("({}) {} retry-after: {retry_after}", status.as_u16(), status.canonical_reason().unwrap_or("HTTP error")));
    }
    if response.content_length().map(|len| len > MAX_CATALOG_TEXT_BYTES as u64).unwrap_or(false) {
        return Err("ответ каталога слишком большой".into());
    }
    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| e.to_string())?;
        if bytes.len().saturating_add(chunk.len()) > MAX_CATALOG_TEXT_BYTES {
            return Err("ответ каталога слишком большой".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    String::from_utf8(bytes).map_err(|_| "каталог вернул текст не в UTF-8".to_string())
}

fn mi_gate() -> &'static tokio::sync::Mutex<()> {
    static GATE: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    GATE.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn mi_cooldown_until() -> &'static Mutex<Option<Instant>> {
    static UNTIL: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    UNTIL.get_or_init(|| Mutex::new(None))
}

fn mi_last_request() -> &'static Mutex<Option<Instant>> {
    static LAST: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    LAST.get_or_init(|| Mutex::new(None))
}

fn mark_mi_cooldown() {
    if let Ok(mut until) = mi_cooldown_until().lock() {
        *until = Some(Instant::now() + MI_COOLDOWN);
    }
}

fn mi_cooldown_remaining() -> Option<Duration> {
    let until = mi_cooldown_until().lock().ok()?;
    (*until).and_then(|t| t.checked_duration_since(Instant::now())).filter(|d| !d.is_zero())
}

async fn mi_space_requests() {
    let wait = {
        let Ok(last) = mi_last_request().lock() else { return };
        (*last).and_then(|t| MI_MIN_INTERVAL.checked_sub(t.elapsed())).unwrap_or(Duration::ZERO)
    };
    if !wait.is_zero() {
        tokio::time::sleep(wait).await;
    }
    if let Ok(mut last) = mi_last_request().lock() {
        *last = Some(Instant::now());
    }
}

async fn mi_before_download() -> Result<(), String> {
    let _guard = mi_gate().lock().await;
    if mi_cooldown_remaining().is_some() {
        return Err("(403) Minecraft Inside rate limit cooldown".into());
    }
    mi_space_requests().await;
    Ok(())
}

async fn fetch_text(url: &str, ttl: Duration) -> Result<String, String> {
    if !url.starts_with("https://") {
        return Err(format!("небезопасная ссылка каталога: {url}"));
    }
    if ttl > Duration::ZERO {
        if let Some(text) = cached_text(url, ttl, false) {
            return Ok(text);
        }
    }
    let hs = headers(&[]);

    if is_mi_url(url) {
        // Одна очередь на все страницы Minecraft Inside: параллельные запросы
        // проекта и версий после первого попадут в кэш, а не пойдут на сайт.
        let _guard = mi_gate().lock().await;
        if ttl > Duration::ZERO {
            if let Some(text) = cached_text(url, ttl, false) {
                return Ok(text);
            }
        }
        if mi_cooldown_remaining().is_some() {
            if let Some(text) = cached_text(url, ttl, true) {
                return Ok(text);
            }
            return Err("(403) Minecraft Inside rate limit cooldown".into());
        }
        mi_space_requests().await;
        return match get_text_limited(url, &hs).await {
            Ok(text) if text.contains("Just a moment") && text.len() < 20000 => {
                mark_mi_cooldown();
                cached_text(url, ttl, true).ok_or_else(|| "сайт показал проверку Cloudflare (403)".into())
            }
            Ok(text) => {
                store_cached_text(url, &text);
                Ok(text)
            }
            Err(e) => {
                if is_blocked_error(&e) {
                    mark_mi_cooldown();
                }
                cached_text(url, ttl, true).ok_or(e)
            }
        };
    }

    // Single-flight для остальных каталогов и API.
    let lock = text_lock(url);
    let _guard = lock.lock().await;
    if ttl > Duration::ZERO {
        if let Some(text) = cached_text(url, ttl, false) {
            return Ok(text);
        }
    }
    let mut last = String::new();
    for attempt in 0..3u32 {
        if attempt > 0 {
            tokio::time::sleep(catalog_retry_delay(&last, attempt - 1)).await;
        }
        match get_text_limited(url, &hs).await {
            Ok(text) => {
                if text.contains("Just a moment") && text.len() < 20000 {
                    last = "сайт показал проверку Cloudflare".into();
                    break;
                }
                store_cached_text(url, &text);
                return Ok(text);
            }
            Err(e) => {
                last = e;
                if last.contains("(404") || is_blocked_error(&last) {
                    break;
                }
            }
        }
    }
    cached_text(url, ttl, true).ok_or(last)
}

async fn fetch_json(url: &str, ttl: Duration) -> Result<Value, String> {
    let text = fetch_text(url, ttl).await?;
    match serde_json::from_str(&text) {
        Ok(value) => Ok(value),
        Err(first_error) => {
            // Битый JSON не должен отравлять кэш на весь TTL.
            evict_cached_text(url);
            let fresh = fetch_text(url, Duration::ZERO).await?;
            match serde_json::from_str(&fresh) {
                Ok(value) => Ok(value),
                Err(_) => {
                    evict_cached_text(url);
                    Err(format!("json {url}: {first_error}"))
                }
            }
        }
    }
}

fn friendly(source: &str, error: &str) -> String {
    let name = source_name(source);
    let e = error.to_ascii_lowercase();
    if e.contains("404") {
        format!("{name}: проект не найден. Возможно, его удалили или ссылка устарела.")
    } else if e.contains("403") || e.contains("cloudflare") {
        format!("{name} временно ограничил доступ. Подожди минуту-две и повтори один раз.")
    } else if e.contains("timed out") || e.contains("timeout") {
        format!("{name} не ответил вовремя. Проверь интернет и попробуй ещё раз.")
    } else {
        let short: String = error.chars().take(160).collect();
        format!("Не удалось связаться с {name}. Проверь интернет/VPN и повтори. [{short}]")
    }
}

// ---------- мелкие помощники разбора HTML ----------

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("regex")
}

fn decode_entities(s: &str) -> String {
    let mut out = s
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
        .replace("&laquo;", "«")
        .replace("&raquo;", "»")
        .replace("&mdash;", "—")
        .replace("&ndash;", "–")
        .replace("&hellip;", "…");
    // Числовые сущности вида &#123; и &#x1F600;
    let numeric = re(r"&#(x[0-9a-fA-F]+|\d+);");
    loop {
        let Some(m) = numeric.find(&out) else { break };
        let raw = &out[m.start() + 2..m.end() - 1];
        let code = if let Some(hex) = raw.strip_prefix('x') {
            u32::from_str_radix(hex, 16).ok()
        } else {
            raw.parse::<u32>().ok()
        };
        let ch = code.and_then(char::from_u32).unwrap_or(' ');
        out.replace_range(m.start()..m.end(), &ch.to_string());
    }
    out
}

fn strip_tags(html: &str) -> String {
    let no_script = re(r"(?is)<(script|style)[^>]*>.*?</(script|style)>").replace_all(html, " ");
    let text = re(r"(?s)<[^>]+>").replace_all(&no_script, " ");
    decode_entities(&text).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn parse_html_attrs(raw: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = raw.chars().collect();
    let mut attrs = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        while i < chars.len() && (chars[i].is_whitespace() || chars[i] == '/') {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        let start = i;
        while i < chars.len() && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '-' | '_' | ':' | '.')) {
            i += 1;
        }
        if start == i {
            i += 1;
            continue;
        }
        let name: String = chars[start..i].iter().collect::<String>().to_ascii_lowercase();
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < chars.len() && chars[i] == '=' {
            i += 1;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            if i < chars.len() && (chars[i] == '"' || chars[i] == '\'') {
                let quote = chars[i];
                i += 1;
                let value_start = i;
                while i < chars.len() && chars[i] != quote {
                    i += 1;
                }
                value = chars[value_start..i].iter().collect();
                if i < chars.len() {
                    i += 1;
                }
            } else {
                let value_start = i;
                while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '/' {
                    i += 1;
                }
                value = chars[value_start..i].iter().collect();
            }
        }
        attrs.push((name, decode_entities(&value)));
    }
    attrs
}

fn attr(tag: &str, name: &str) -> String {
    let raw = tag.trim().trim_start_matches('<').trim_end_matches('>');
    parse_html_attrs(raw)
        .into_iter()
        .find(|(attr_name, _)| attr_name == name)
        .map(|(_, value)| value)
        .unwrap_or_default()
}

fn safe_catalog_url(base: &str, raw: &str) -> Option<String> {
    let decoded = decode_entities(raw.trim());
    if decoded.is_empty()
        || decoded.len() > 4096
        || decoded.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return None;
    }
    let url = if decoded.starts_with("https://") {
        decoded.clone()
    } else if let Some(rest) = decoded.strip_prefix("http://") {
        format!("https://{rest}")
    } else if let Some(rest) = decoded.strip_prefix("//") {
        format!("https://{rest}")
    } else if decoded.starts_with('/') {
        if base.is_empty() {
            return None;
        }
        format!("{base}{decoded}")
    } else if decoded.contains(':') {
        return None;
    } else {
        if base.is_empty() {
            return None;
        }
        format!("{base}/{decoded}")
    };
    let rest = url.strip_prefix("https://")?;
    let hostport = rest.split(['/', '?', '#']).next().unwrap_or("");
    if hostport.is_empty() || hostport.contains('@') {
        return None;
    }
    let host = match hostport.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => host,
        _ => hostport,
    };
    if host.is_empty()
        || host.starts_with('.')
        || host.ends_with('.')
        || host.contains("..")
        || !host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        || (host != "localhost" && !host.contains('.'))
    {
        return None;
    }
    Some(url)
}

fn abs_url(base: &str, url: &str) -> String {
    safe_catalog_url(base, url).unwrap_or_default()
}

fn escape_html_text(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn escape_html_attr(text: &str) -> String {
    escape_html_text(text).replace('"', "&quot;").replace('\'', "&#39;")
}

fn find_tag_end(text: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (index, ch) in text.char_indices().skip(1) {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => {}
            None if ch == '"' || ch == '\'' => quote = Some(ch),
            None if ch == '>' => return Some(index),
            None => {}
        }
    }
    None
}

/// Allowlist-санитайзер описаний каталогов. Чужие теги, обработчики событий,
/// style и опасные URL в интерфейс не попадают.
fn clean_body_html(base: &str, html: &str) -> String {
    const ALLOWED: &[&str] = &[
        "p", "br", "ul", "ol", "li", "strong", "b", "em", "i", "u", "s", "a", "img", "h1", "h2", "h3", "h4", "h5", "h6",
        "blockquote", "code", "pre", "table", "thead", "tbody", "tr", "td", "th", "div", "span", "hr", "sup", "sub", "small",
    ];
    const DANGEROUS: &[&str] = &[
        "script", "style", "iframe", "form", "object", "embed", "svg", "math", "base", "meta", "link", "title", "head",
        "template", "noscript", "button", "input", "select", "textarea", "video", "audio", "source", "track", "canvas",
        "frame", "frameset", "applet", "addon-repo",
    ];
    const VOID: &[&str] = &["br", "hr", "img", "meta", "link", "embed", "base", "input", "source", "track"];
    let html = if html.len() > 2_000_000 {
        let mut end = 2_000_000;
        while end > 0 && !html.is_char_boundary(end) {
            end -= 1;
        }
        &html[..end]
    } else {
        html
    };
    let mut out = String::new();
    let mut rest = html;
    let mut skip: Option<(String, usize)> = None;
    while let Some(pos) = rest.find('<') {
        if skip.is_none() {
            out.push_str(&escape_html_text(&decode_entities(&rest[..pos])));
        }
        rest = &rest[pos..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            match comment.find("-->") {
                Some(end) => {
                    rest = &comment[end + 3..];
                    continue;
                }
                None => break,
            }
        }
        let Some(end) = find_tag_end(rest) else {
            if skip.is_none() {
                out.push_str(&escape_html_text(&decode_entities(rest)));
            }
            break;
        };
        let raw_tag = &rest[1..end];
        rest = &rest[end + 1..];
        let trimmed = raw_tag.trim();
        let closing = trimmed.starts_with('/');
        let after_slash = trimmed.trim_start_matches('/').trim_start();
        let name_len = after_slash
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .unwrap_or(after_slash.len());
        if name_len == 0 {
            continue;
        }
        let name = after_slash[..name_len].to_ascii_lowercase();
        let attr_raw = &after_slash[name_len..];
        let self_closing = trimmed.ends_with('/');
        if let Some((skip_name, depth)) = &mut skip {
            if name == *skip_name {
                if closing {
                    *depth = depth.saturating_sub(1);
                    if *depth == 0 {
                        skip = None;
                    }
                } else if !self_closing && !VOID.contains(&name.as_str()) {
                    *depth += 1;
                }
            }
            continue;
        }
        if DANGEROUS.contains(&name.as_str()) {
            if !closing && !self_closing && !VOID.contains(&name.as_str()) {
                skip = Some((name, 1));
            }
            continue;
        }
        if !ALLOWED.contains(&name.as_str()) {
            continue;
        }
        if closing {
            if !VOID.contains(&name.as_str()) {
                out.push_str(&format!("</{name}>"));
            }
            continue;
        }
        let attrs = parse_html_attrs(attr_raw);
        let get_attr = |key: &str| attrs.iter().find(|(attr_name, _)| attr_name == key).map(|(_, value)| value.as_str());
        let mut rendered = format!("<{name}");
        match name.as_str() {
            "a" => {
                if let Some(href) = get_attr("href").and_then(|value| safe_catalog_url(base, value)) {
                    rendered.push_str(&format!(" href=\"{}\" rel=\"noopener noreferrer\"", escape_html_attr(&href)));
                }
                if let Some(title) = get_attr("title") {
                    rendered.push_str(&format!(" title=\"{}\"", escape_html_attr(title)));
                }
            }
            "img" => {
                let Some(src) = get_attr("src").or_else(|| get_attr("data-src")).and_then(|value| safe_catalog_url(base, value)) else {
                    continue;
                };
                rendered.push_str(&format!(" src=\"{}\"", escape_html_attr(&src)));
                for key in ["alt", "title"] {
                    if let Some(value) = get_attr(key) {
                        rendered.push_str(&format!(" {key}=\"{}\"", escape_html_attr(value)));
                    }
                }
                for key in ["width", "height"] {
                    if let Some(value) = get_attr(key).and_then(|value| value.parse::<u32>().ok()).filter(|value| (1..=4096).contains(value)) {
                        rendered.push_str(&format!(" {key}=\"{value}\""));
                    }
                }
            }
            "td" | "th" => {
                for key in ["colspan", "rowspan"] {
                    if let Some(value) = get_attr(key).and_then(|value| value.parse::<u32>().ok()).filter(|value| (1..=100).contains(value)) {
                        rendered.push_str(&format!(" {key}=\"{value}\""));
                    }
                }
            }
            "blockquote" => {
                if let Some(cite) = get_attr("cite").and_then(|value| safe_catalog_url(base, value)) {
                    rendered.push_str(&format!(" cite=\"{}\"", escape_html_attr(&cite)));
                }
            }
            _ => {}
        }
        rendered.push('>');
        out.push_str(&rendered);
        if self_closing && !VOID.contains(&name.as_str()) {
            out.push_str(&format!("</{name}>"));
        }
        if out.len() > 2_000_000 {
            break;
        }
    }
    if skip.is_none() && !rest.contains('<') {
        out.push_str(&escape_html_text(&decode_entities(rest)));
    }
    out
}

fn parse_count(s: &str) -> i64 {
    let t = s.trim().to_lowercase().replace([' ', '\u{a0}'], "");
    let (num, mult) = if let Some(v) = t.strip_suffix('м') {
        (v, 1_000_000f64)
    } else if let Some(v) = t.strip_suffix('к').or_else(|| t.strip_suffix('k')) {
        (v, 1_000f64)
    } else {
        (t.as_str(), 1f64)
    };
    num.replace(',', ".").parse::<f64>().map(|v| (v * mult) as i64).unwrap_or(0)
}

fn parse_size(s: &str) -> i64 {
    let t = s.trim().to_lowercase();
    let num: String = t.chars().take_while(|c| c.is_ascii_digit() || *c == ',' || *c == '.').collect();
    let value = num.replace(',', ".").parse::<f64>().unwrap_or(0.0);
    let mult = if t.contains("гб") || t.contains("gb") {
        1024.0 * 1024.0 * 1024.0
    } else if t.contains("мб") || t.contains("mb") {
        1024.0 * 1024.0
    } else if t.contains("кб") || t.contains("kb") {
        1024.0
    } else {
        1.0
    };
    (value * mult) as i64
}

const RU_MONTHS: [(&str, u32); 12] = [
    ("января", 1), ("февраля", 2), ("марта", 3), ("апреля", 4), ("мая", 5), ("июня", 6),
    ("июля", 7), ("августа", 8), ("сентября", 9), ("октября", 10), ("ноября", 11), ("декабря", 12),
];

fn russian_date_iso(s: &str) -> String {
    let text = s.trim();
    if let Some(c) = re(r"^(\d{1,2})-(\d{1,2})-(\d{4})").captures(text) {
        return format!("{}-{:0>2}-{:0>2}T00:00:00Z", &c[3], &c[2], &c[1]);
    }
    if let Some(c) = re(r"^(\d{1,2})\s+([а-яё]+)\s+(\d{4})").captures(&text.to_lowercase()) {
        if let Some((_, month)) = RU_MONTHS.iter().find(|(name, _)| *name == &c[2]) {
            return format!("{}-{:02}-{:0>2}T00:00:00Z", &c[3], month, &c[1]);
        }
    }
    String::new()
}

fn extract_mc_versions(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for m in re(r"\b(?:1\.\d+(?:\.\d+)?|2[6-9]\.\d+(?:\.\d+)?)\b").find_iter(s) {
        let v = m.as_str().to_string();
        if !out.contains(&v) {
            out.push(v);
        }
    }
    out
}

fn version_parts(v: &str) -> Vec<u64> {
    v.split('.').map(|p| p.parse::<u64>().unwrap_or(0)).collect()
}

fn version_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (a, b) = (version_parts(a), version_parts(b));
    for i in 0..a.len().max(b.len()) {
        match a.get(i).unwrap_or(&0).cmp(b.get(i).unwrap_or(&0)) {
            std::cmp::Ordering::Equal => continue,
            other => return other,
        }
    }
    std::cmp::Ordering::Equal
}

fn version_in_range(v: &str, lo: &str, hi: &str) -> bool {
    version_cmp(v, lo) != std::cmp::Ordering::Less && version_cmp(v, hi) != std::cmp::Ordering::Greater
}

/// Версия из карточки/строки скачивания может быть обобщённой: `1.21` подходит для `1.21.11`.
fn version_matches(requested: &str, available: &str) -> bool {
    requested == available
        || requested.strip_prefix(available).map(|rest| rest.starts_with('.')).unwrap_or(false)
}

fn extract_loaders(s: &str) -> Vec<String> {
    let lower = s.to_lowercase();
    ["neoforge", "fabric", "forge", "quilt", "optifine", "iris"]
        .iter()
        .filter(|l| lower.contains(**l))
        .map(|l| l.to_string())
        .collect()
}

fn slugify(s: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in s.trim().to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            dash = false;
        } else if !out.is_empty() && !dash {
            out.push('-');
            dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

fn truncate(s: &str, max: usize) -> String {
    let t = s.trim();
    if t.chars().count() <= max {
        t.to_string()
    } else {
        format!("{}…", t.chars().take(max).collect::<String>().trim_end())
    }
}

fn hit(
    project_id: &str,
    name: &str,
    summary: &str,
    author: &str,
    icon_url: &str,
    categories: Vec<String>,
    downloads: i64,
    follows: i64,
    date_modified: &str,
    versions: Vec<String>,
) -> Value {
    let mut seen_categories = HashSet::new();
    let categories: Vec<String> = categories
        .into_iter()
        .filter(|c| !c.trim().is_empty() && seen_categories.insert(c.to_ascii_lowercase()))
        .take(20)
        .collect();
    let mut seen_versions = HashSet::new();
    let versions: Vec<String> = versions
        .into_iter()
        .filter(|v| instances::validate_mc_version(v).is_ok() && seen_versions.insert(v.clone()))
        .take(50)
        .collect();
    json!({
        "project_id": project_id,
        "slug": project_id,
        "name": truncate(name, 200),
        "summary": truncate(summary, 220),
        "author": truncate(author, 80),
        "organization": "",
        "icon_url": safe_catalog_url("", icon_url).unwrap_or_default(),
        "featured_gallery": "",
        "gallery": [],
        "categories": categories,
        "display_categories": categories,
        "downloads": downloads.max(0),
        "follows": follows.max(0),
        "date_modified": date_modified,
        "environment": [],
        "color": null,
        "versions": versions,
    })
}

fn sort_hits(hits: &mut [Value], sort: &str) {
    match sort {
        "downloads" => hits.sort_by(|a, b| b["downloads"].as_i64().unwrap_or(0).cmp(&a["downloads"].as_i64().unwrap_or(0))),
        "follows" => hits.sort_by(|a, b| b["follows"].as_i64().unwrap_or(0).cmp(&a["follows"].as_i64().unwrap_or(0))),
        "newest" | "updated" => hits.sort_by(|a, b| {
            b["date_modified"].as_str().unwrap_or("").cmp(a["date_modified"].as_str().unwrap_or(""))
        }),
        _ => {}
    }
}

fn dedup_hits(hits: Vec<Value>) -> Vec<Value> {
    let mut seen = HashSet::new();
    hits.into_iter()
        .filter(|h| {
            let id = h["project_id"].as_str().unwrap_or("");
            id.is_empty() || seen.insert(id.to_string())
        })
        .collect()
}

fn hit_matches_filters(hit: &Value, project_type: &str, game_version: &str, loader: &str) -> bool {
    if !game_version.is_empty() {
        let versions = hit["versions"].as_array().cloned().unwrap_or_default();
        if !versions.is_empty()
            && !versions.iter().any(|v| v.as_str().map(|available| version_matches(game_version, available)).unwrap_or(false))
        {
            return false;
        }
    }
    if project_type == "mod" && !loader.is_empty() {
        let categories = hit["categories"].as_array().cloned().unwrap_or_default();
        if !categories.is_empty()
            && !categories.iter().any(|c| c.as_str().map(|s| s.eq_ignore_ascii_case(loader)).unwrap_or(false))
        {
            return false;
        }
    }
    true
}

fn page_slice(hits: Vec<Value>, page: u32, per_page: u32, total: i64) -> Value {
    let hits = dedup_hits(hits);
    let per_page = per_page.clamp(1, 50) as usize;
    let offset = (page.clamp(1, 50) as usize - 1).saturating_mul(per_page);
    let slice: Vec<Value> = hits.into_iter().skip(offset).take(per_page).collect();
    let total = if slice.is_empty() {
        total.max(0)
    } else {
        total.max((offset + slice.len()) as i64)
    };
    json!({ "hits": slice, "total_hits": total })
}

// ---------- Minecraft Inside ----------

fn mi_category(project_type: &str) -> (&'static str, &'static str) {
    match project_type {
        "resourcepack" => ("resource-packs", "15"),
        "shader" => ("shaders", ""),
        "datapack" => ("data-packs", "26"),
        "map" => ("maps", "4"),
        "modpack" => ("modpacks", "20"),
        _ => ("mods", "1"),
    }
}

fn mi_type_of_path(path: &str) -> &'static str {
    if path.starts_with("resource-packs/") {
        "resourcepack"
    } else if path.starts_with("shaders/") {
        "shader"
    } else if path.starts_with("data-packs/") {
        "datapack"
    } else if path.starts_with("maps/") {
        "map"
    } else if path.starts_with("modpacks/") {
        "modpack"
    } else {
        "mod"
    }
}

fn mi_clean_title(title: &str) -> String {
    re(r"\s*\[[^\]]+\]").replace_all(title, "").trim().to_string()
}

fn mi_parse_cards(html: &str, project_type: &str) -> Vec<Value> {
    let marker = "box box_grass post";
    let starts: Vec<usize> = html.match_indices(marker).map(|(i, _)| i).collect();
    let mut out = Vec::new();
    for (idx, start) in starts.iter().enumerate() {
        let end = starts.get(idx + 1).copied().unwrap_or(html.len());
        let chunk = &html[*start..end];
        let Some(title_cap) = re(r#"(?s)<h2 class="box__title"><a href="([^"]+)">(.*?)</a>"#).captures(chunk) else { continue };
        let href = decode_entities(&title_cap[1]);
        let path = href.trim_start_matches('/').trim_end_matches(".html").trim_end_matches('/').to_string();
        if mi_type_of_path(&path) != project_type {
            continue;
        }
        let raw_title = strip_tags(&title_cap[2]);
        let versions = extract_mc_versions(&raw_title);
        let icon = re(r#"(?s)class="post__cover"[^>]*>\s*<img[^>]+src="([^"]+)""#)
            .captures(chunk)
            .map(|c| abs_url(MI_BASE, &c[1]))
            .unwrap_or_default();
        let summary = re(r#"(?s)<div class="box__body">(.*?)<div class="info info_short">"#)
            .captures(chunk)
            .map(|c| strip_tags(&c[1]))
            .unwrap_or_default();
        let mut categories = extract_loaders(chunk);
        // Иконки загрузчиков в карточке точнее, чем случайные упоминания в тексте.
        let icon_loaders: Vec<String> = re(r#"icon_(neoforge|fabric|forge|quilt|optifine|iris)"#)
            .captures_iter(chunk)
            .map(|c| c[1].to_string())
            .collect();
        if !icon_loaders.is_empty() {
            categories = icon_loaders;
        }
        let date = re(r#"(?s)post__time">([^<]+)<"#)
            .captures(chunk)
            .map(|c| russian_date_iso(&strip_tags(&c[1])))
            .unwrap_or_default();
        let views = re(r#"post__views" title="Просмотров: ([^"]+)""#)
            .captures(chunk)
            .map(|c| parse_count(&c[1]))
            .unwrap_or(0);
        let comments = re(r#"(?s)post__comments"[^>]*>([^<]+)<"#)
            .captures(chunk)
            .map(|c| parse_count(&strip_tags(&c[1])))
            .unwrap_or(0);
        out.push(hit(
            &format!("minecraft-inside:{path}"),
            &mi_clean_title(&raw_title),
            &summary,
            "",
            &icon,
            categories,
            views,
            comments,
            &date,
            versions,
        ));
    }
    out
}

async fn mi_browse(project_type: &str, query: &str, page: u32, per_page: u32, sort: &str, game_version: &str, loader: &str) -> Result<Value, String> {
    let (category, code) = mi_category(project_type);
    let query = query.trim();
    let (mut hits, total) = if query.is_empty() {
        let offset = (page.clamp(1, 50) as usize - 1) * per_page.clamp(1, 50) as usize;
        let lookahead = if matches!(sort, "downloads" | "follows") {
            per_page.clamp(1, 50) as usize * 4
        } else {
            1
        };
        let need = offset + per_page.clamp(1, 50) as usize + lookahead;
        let mut all: Vec<Value> = Vec::new();
        let mut max_page = 1u32;
        let mut current = 1u32;
        let mut page_size = 18i64;
        let mut exhausted = false;
        loop {
            let url = if current == 1 {
                format!("{MI_BASE}/{category}/")
            } else {
                format!("{MI_BASE}/{category}/page/{current}/")
            };
            let html = fetch_text(&url, Duration::from_secs(600)).await?;
            if current == 1 {
                let pages: Vec<u32> = re(&format!(r"/{category}/page/(\d+)/"))
                    .captures_iter(&html)
                    .filter_map(|c| c[1].parse().ok())
                    .collect();
                max_page = pages.into_iter().max().unwrap_or(1);
            }
            let cards = mi_parse_cards(&html, project_type);
            if cards.is_empty() {
                exhausted = true;
                break;
            }
            if current == 1 {
                page_size = cards.len() as i64;
            }
            all.extend(cards.into_iter().filter(|h| hit_matches_filters(h, project_type, game_version, loader)));
            all = dedup_hits(all);
            if all.len() >= need || current >= max_page || current >= 40 {
                exhausted = current >= max_page;
                break;
            }
            current += 1;
        }
        let total = if exhausted || current >= 40 || !game_version.is_empty() || !loader.is_empty() {
            all.len() as i64
        } else {
            ((max_page as i64) * page_size).max(all.len() as i64)
        };
        (all, total)
    } else {
        let mut url = format!("{MI_BASE}/search/?q={}", urlencoding(query));
        if !code.is_empty() {
            url.push_str(&format!("&c={code}"));
        }
        let html = fetch_text(&url, Duration::from_secs(300)).await?;
        let cards = dedup_hits(mi_parse_cards(&html, project_type));
        let total = cards.len() as i64;
        (cards, total)
    };
    hits.retain(|h| hit_matches_filters(h, project_type, game_version, loader));
    sort_hits(&mut hits, sort);
    let total = if query.is_empty() { total } else { hits.len() as i64 };
    Ok(page_slice(hits, page, per_page, total))
}

fn mi_path(id: &str) -> Result<String, String> {
    let path = id.strip_prefix("minecraft-inside:").unwrap_or(id).trim_matches('/');
    if !re(r"^(mods|resource-packs|shaders|data-packs|maps|modpacks)/\d+-[a-zA-Z0-9_-]+$").is_match(path) {
        return Err("некорректная ссылка на проект Minecraft Inside".into());
    }
    Ok(path.to_string())
}

async fn mi_page(id: &str) -> Result<(String, String), String> {
    let path = mi_path(id)?;
    let url = format!("{MI_BASE}/{path}.html");
    let html = fetch_text(&url, Duration::from_secs(900)).await?;
    Ok((path, html))
}

struct MiDownload {
    id: String,
    href: String,
    name: String,
    game_versions: Vec<String>,
    range: Option<(String, String)>,
    loaders: Vec<String>,
    size: i64,
    date: String,
    downloads: i64,
}

fn mi_parse_downloads(html: &str) -> Vec<MiDownload> {
    let mut out = Vec::new();
    for row in re(r#"(?s)<tr class="dl__row">(.*?)</tr>"#).captures_iter(html) {
        let chunk = &row[1];
        let Some(link) = re(r#"(?s)<td class="dl__info"[^>]*>\s*<a href="([^"]+)""#).captures(chunk) else { continue };
        let href = abs_url(MI_BASE, &link[1]);
        let name = re(r#"(?s)<span class="dl__name">(.*?)</span>"#)
            .captures(chunk)
            .map(|c| strip_tags(&c[1]))
            .unwrap_or_default();
        let loaders = re(r#"dl__loader ([a-z]+)"#)
            .captures_iter(chunk)
            .map(|c| c[1].to_string())
            .collect::<Vec<_>>();
        let versions = extract_mc_versions(&name);
        let range = if versions.len() >= 2 && name.contains('-') {
            let (a, b) = (versions[0].clone(), versions[1].clone());
            if version_cmp(&a, &b) == std::cmp::Ordering::Greater { Some((b, a)) } else { Some((a, b)) }
        } else {
            None
        };
        let size = re(r#"(?s)<td class="dl__size">(.*?)</td>"#)
            .captures(chunk)
            .map(|c| parse_size(&strip_tags(&c[1])))
            .unwrap_or(0);
        let date = re(r#"(?s)<td class="dl__date">(.*?)</td>"#)
            .captures(chunk)
            .map(|c| russian_date_iso(&strip_tags(&c[1])))
            .unwrap_or_default();
        let downloads = re(r#"title="Скачиваний: ([^"]+)""#)
            .captures(chunk)
            .map(|c| parse_count(&c[1]))
            .unwrap_or(0);
        let id = re(r"/download/(\d+)/?")
            .captures(&href)
            .map(|c| c[1].to_string())
            .unwrap_or_else(|| format!("ext-{:x}", href.bytes().fold(0u64, |a, b| a.wrapping_mul(31).wrapping_add(b as u64))));
        out.push(MiDownload { id, href, name, game_versions: versions, range, loaders, size, date, downloads });
    }
    out
}

fn mi_file_url(href: &str) -> String {
    // Сборки на Minecraft Inside часто лежат на Google Drive.
    if let Some(c) = re(r"drive\.google\.com/file/d/([a-zA-Z0-9_-]+)").captures(href) {
        return format!("https://drive.usercontent.google.com/download?id={}&export=download&confirm=t", &c[1]);
    }
    href.to_string()
}

async fn mi_versions(project_type: &str, id: &str, loaders: &[String], game_versions: &[String]) -> Result<Vec<ModrinthVersion>, String> {
    let (path, html) = mi_page(id).await?;
    let slug = path.rsplit('/').next().unwrap_or("project").splitn(2, '-').nth(1).unwrap_or("project");
    let ext = if project_type == "mod" { "jar" } else { "zip" };
    let raw_title = re(r"(?s)<h1[^>]*>(.*?)</h1>")
        .captures(&html)
        .map(|c| strip_tags(&c[1]))
        .unwrap_or_default();
    let page_versions = extract_mc_versions(&raw_title);
    let page_loaders = extract_loaders(&raw_title);
    let mut out: Vec<(bool, ModrinthVersion)> = Vec::new();
    for mut d in mi_parse_downloads(&html) {
        if d.game_versions.is_empty() {
            d.game_versions = page_versions.clone();
        }
        if d.loaders.is_empty() {
            d.loaders = page_loaders.clone();
        }
        let exact_loader = loaders.is_empty() || d.loaders.iter().any(|l| loaders.contains(l));
        let unknown_loader = d.loaders.is_empty();
        if project_type == "mod" && !loaders.is_empty() && !exact_loader && !unknown_loader {
            continue;
        }
        if !game_versions.is_empty() {
            let ok = game_versions.iter().any(|gv| {
                d.game_versions.iter().any(|available| version_matches(gv, available))
                    || d.range.as_ref().map(|(lo, hi)| version_in_range(gv, lo, hi)).unwrap_or(false)
            });
            if !ok {
                continue;
            }
        }
        let version_number = d.name.trim_start_matches("Для ").split(" http").next().unwrap_or("").trim().to_string();
        let version_slug = slugify(&version_number);
        let version_slug = if version_slug.is_empty() { "version".to_string() } else { version_slug };
        let filename = format!(
            "{}-{}{}.{}",
            slug,
            version_slug,
            if d.loaders.is_empty() { String::new() } else { format!("-{}", d.loaders.join("-")) },
            ext
        );
        let filename = modrinth::safe_name(&filename).unwrap_or_else(|_| format!("project-{}.{ext}", d.id));
        out.push((exact_loader, ModrinthVersion {
            id: format!("minecraft-inside:{}", d.id),
            project_id: format!("minecraft-inside:{path}"),
            name: if version_number.is_empty() { d.name.clone() } else { format!("Для {version_number}") },
            version_number,
            version_type: "release".into(),
            changelog: None,
            date_published: d.date,
            downloads: d.downloads,
            game_versions: d.game_versions,
            loaders: d.loaders,
            files: vec![ModrinthFile { url: mi_file_url(&d.href), filename, primary: true, size: d.size, sha512: String::new() }],
            dependencies: vec![],
        }));
    }
    out.sort_by_key(|(exact, _)| !*exact);
    let mut seen_ids = HashSet::new();
    out.retain(|(_, v)| seen_ids.insert(v.id.clone()));
    let mut filename_counts: HashMap<String, usize> = HashMap::new();
    for (_, v) in &out {
        *filename_counts.entry(v.files[0].filename.to_ascii_lowercase()).or_insert(0) += 1;
    }
    for (_, v) in &mut out {
        if filename_counts.get(&v.files[0].filename.to_ascii_lowercase()).copied().unwrap_or(0) > 1 {
            let filename = v.files[0].filename.clone();
            let suffix = v.id.rsplit(':').next().unwrap_or("file").to_string();
            v.files[0].filename = match filename.rsplit_once('.') {
                Some((stem, ext)) => format!("{stem}-{suffix}.{ext}"),
                None => format!("{filename}-{suffix}"),
            };
        }
    }
    Ok(out.into_iter().map(|(_, v)| v).collect())
}

async fn mi_project(project_type: &str, id: &str) -> Result<Value, String> {
    let (path, html) = mi_page(id).await?;
    let raw_title = re(r"(?s)<h1[^>]*>(.*?)</h1>")
        .captures(&html)
        .map(|c| strip_tags(&c[1]))
        .unwrap_or_else(|| "Проект".into());
    let title = mi_clean_title(&raw_title);
    let body_start = html.find("<div class=\"box__body\">").map(|i| i + "<div class=\"box__body\">".len()).unwrap_or(0);
    let mut body = html[body_start..].to_string();
    if let Some(pos) = body.find("<div class=\"dl-filter\"") {
        body.truncate(pos);
    }
    if let Some(pos) = body.find("<h2>Скачать") {
        body.truncate(pos);
    }
    let icon = re(r#"<img[^>]+src="(/uploads/files/[^"]+)""#)
        .captures(&body)
        .map(|c| abs_url(MI_BASE, &c[1]))
        .unwrap_or_default();
    let description = {
        let text = strip_tags(&body);
        let text = text.strip_prefix("Описание").map(|t| t.trim()).unwrap_or(&text);
        truncate(text, 240)
    };
    let mut gallery = Vec::new();
    let mut seen = HashSet::new();
    for c in re(r#"data-big="([^"]+)""#).captures_iter(&body) {
        let url = abs_url(MI_BASE, &c[1]);
        if !url.is_empty() && seen.insert(url.clone()) {
            gallery.push(json!({ "url": url, "raw_url": url, "title": "", "description": "", "featured": gallery.is_empty(), "ordering": gallery.len() }));
            if gallery.len() >= 12 {
                break;
            }
        }
    }
    let downloads_list = mi_parse_downloads(&html);
    let mut game_versions: Vec<String> = Vec::new();
    let mut loaders: Vec<String> = Vec::new();
    let mut downloads = 0i64;
    for d in &downloads_list {
        downloads += d.downloads;
        for v in &d.game_versions {
            if !game_versions.contains(v) {
                game_versions.push(v.clone());
            }
        }
        for l in &d.loaders {
            if !loaders.contains(l) {
                loaders.push(l.clone());
            }
        }
    }
    if game_versions.is_empty() {
        game_versions = extract_mc_versions(&raw_title);
    }
    let published = re(r#"(?s)post__time">([^<]+)<"#)
        .captures(&html)
        .map(|c| russian_date_iso(&strip_tags(&c[1])))
        .unwrap_or_default();
    let updated = downloads_list.first().map(|d| d.date.clone()).unwrap_or_else(|| published.clone());
    let author = re(r"(?s)Автор:\s*([^<\n]{1,60})")
        .captures(&body)
        .map(|c| strip_tags(&c[1]))
        .unwrap_or_default();
    let members = if author.is_empty() {
        vec![]
    } else {
        vec![json!({ "user": { "id": author, "username": author, "avatar_url": "" }, "role": "Автор" })]
    };
    Ok(json!({
        "project": {
            "id": format!("minecraft-inside:{path}"),
            "slug": path,
            "title": title,
            "description": description,
            "body": clean_body_html(MI_BASE, &body),
            "icon_url": icon,
            "downloads": downloads,
            "followers": 0,
            "categories": loaders,
            "project_type": project_type,
            "gallery": gallery,
            "game_versions": game_versions,
            "loaders": loaders,
            "client_side": "optional",
            "server_side": "optional",
            "license": { "id": "", "name": "" },
            "published": published,
            "updated": updated,
            "external_url": format!("{MI_BASE}/{path}.html"),
            "external_name": "Minecraft Inside",
        },
        "members": members,
    }))
}

// ---------- RuMinecraft ----------

fn ru_category(project_type: &str) -> Option<&'static str> {
    match project_type {
        "mod" => Some("mods"),
        "resourcepack" => Some("resourcepacks"),
        "map" => Some("maps"),
        "shader" => Some("shaders"),
        _ => None,
    }
}

fn ru_clean_title(raw: &str) -> (String, Vec<String>, &'static str) {
    let versions = extract_mc_versions(raw);
    let mut title = raw.trim().to_string();
    let mut kind = "";
    for (prefix, k) in [("Мод ", "mod"), ("Ресурспак ", "resourcepack"), ("Шейдер ", "shader"), ("Шейдеры ", "shader"), ("Карта ", "map"), ("Сборка ", "modpack")] {
        if let Some(rest) = title.strip_prefix(prefix) {
            title = rest.to_string();
            kind = k;
            break;
        }
    }
    for marker in [" для Майнкрафт", " для Minecraft", " для Mineсraft"] {
        if let Some(pos) = title.find(marker) {
            title.truncate(pos);
            break;
        }
    }
    (title.trim().to_string(), versions, kind)
}

fn ru_parse_cards(html: &str, project_type: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let anchor = re(r#"<a class="news-item[^"]*" href="([^"]+)" title="([^"]+)"[^>]*>"#);
    let matches: Vec<_> = anchor.captures_iter(html).collect();
    for (idx, c) in matches.iter().enumerate() {
        let chunk_start = c.get(0).map(|m| m.end()).unwrap_or(0);
        let chunk_end = matches.get(idx + 1).and_then(|next| next.get(0)).map(|m| m.start()).unwrap_or(html.len());
        let chunk = &html[chunk_start..chunk_end];
        let href = decode_entities(&c[1]);
        let Some(path_cap) = re(r"ruminecraft\.ru/(\d+-[a-zA-Z0-9_-]+)\.html").captures(&href) else { continue };
        let path = path_cap[1].to_string();
        let raw_title = decode_entities(&c[2]);
        let (title, versions, kind) = ru_clean_title(&raw_title);
        if !kind.is_empty() && kind != project_type {
            continue;
        }
        let icon = re(r#"data-src="([^"]+)""#)
            .captures(chunk)
            .map(|m| abs_url(RU_BASE, &m[1]))
            .unwrap_or_default();
        let summary = re(r"(?s)<p[^>]*>(.*?)</p>")
            .captures(chunk)
            .map(|m| strip_tags(&m[1]))
            .unwrap_or_default();
        let date = re(r"(\d{1,2}-\d{1,2}-\d{4})")
            .captures(chunk)
            .map(|m| russian_date_iso(&m[1]))
            .unwrap_or_default();
        let views = re(r#"(?s)class="icon views"></span>\s*<span[^>]*>([^<]+)</span>"#)
            .captures(chunk)
            .map(|m| parse_count(&strip_tags(&m[1])))
            .unwrap_or(0);
        let categories = extract_loaders(&format!("{raw_title} {summary}"));
        out.push(hit(&format!("ruminecraft:{path}"), &title, &summary, "", &icon, categories, views, 0, &date, versions));
    }
    out
}

async fn ru_browse(project_type: &str, query: &str, page: u32, per_page: u32, sort: &str, game_version: &str, loader: &str) -> Result<Value, String> {
    let Some(category) = ru_category(project_type) else {
        return Ok(json!({ "hits": [], "total_hits": 0 }));
    };
    let query = query.trim();
    let (mut hits, total) = if query.is_empty() {
        let offset = (page.clamp(1, 50) as usize - 1) * per_page.clamp(1, 50) as usize;
        let lookahead = if matches!(sort, "downloads" | "follows") {
            per_page.clamp(1, 50) as usize * 4
        } else {
            1
        };
        let need = offset + per_page.clamp(1, 50) as usize + lookahead;
        let mut all: Vec<Value> = Vec::new();
        let mut max_page = 1u32;
        let mut current = 1u32;
        let mut page_size = 12i64;
        let mut exhausted = false;
        loop {
            let url = if current == 1 {
                format!("{RU_BASE}/{category}/")
            } else {
                format!("{RU_BASE}/{category}/page/{current}/")
            };
            let html = fetch_text(&url, Duration::from_secs(120)).await?;
            if current == 1 {
                let pages: Vec<u32> = re(&format!(r"/{category}/page/(\d+)/"))
                    .captures_iter(&html)
                    .filter_map(|c| c[1].parse().ok())
                    .collect();
                max_page = pages.into_iter().max().unwrap_or(1);
            }
            let cards = ru_parse_cards(&html, project_type);
            if cards.is_empty() {
                exhausted = true;
                break;
            }
            if current == 1 {
                page_size = cards.len() as i64;
            }
            all.extend(cards.into_iter().filter(|h| hit_matches_filters(h, project_type, game_version, loader)));
            all = dedup_hits(all);
            if all.len() >= need || current >= max_page || current >= 40 {
                exhausted = current >= max_page;
                break;
            }
            current += 1;
        }
        let total = if exhausted || current >= 40 || !game_version.is_empty() || !loader.is_empty() {
            all.len() as i64
        } else {
            (max_page as i64 * page_size).max(all.len() as i64)
        };
        (all, total)
    } else {
        // Поиск RuMinecraft отдаёт первую страницу результатов; дальше
        // пагинация у сайта не работает, поэтому честно показываем её одну.
        let url = format!("{RU_BASE}/?story={}&do=search&subaction=search", urlencoding(query));
        let html = fetch_text(&url, Duration::from_secs(60)).await?;
        let cards = dedup_hits(ru_parse_cards(&html, project_type));
        let total = cards.len() as i64;
        (cards, total)
    };
    hits.retain(|h| hit_matches_filters(h, project_type, game_version, loader));
    sort_hits(&mut hits, sort);
    let total = if query.is_empty() { total } else { hits.len() as i64 };
    Ok(page_slice(hits, page, per_page, total))
}

fn ru_path(id: &str) -> Result<String, String> {
    let path = id.strip_prefix("ruminecraft:").unwrap_or(id).trim_matches('/');
    if !re(r"^\d+-[a-zA-Z0-9_-]+$").is_match(path) {
        return Err("некорректная ссылка на проект RuMinecraft".into());
    }
    Ok(path.to_string())
}

async fn ru_article(id: &str) -> Result<(String, String), String> {
    let path = ru_path(id)?;
    let url = format!("{RU_BASE}/{path}.html");
    let html = fetch_text(&url, Duration::from_secs(300)).await?;
    Ok((path, html))
}

fn valid_addonrepo(provider: &str, id: &str) -> bool {
    matches!(provider, "curseforge" | "modrinth")
        && !id.is_empty()
        && id.len() <= 12
        && id.chars().all(|c| c.is_ascii_digit())
        && id.parse::<i64>().map(|value| value > 0).unwrap_or(false)
}

fn ru_addon(html: &str) -> Option<(String, String)> {
    let tag = re(r"<addon-repo[^>]+>").find(html)?.as_str().to_string();
    let provider = attr(&tag, "provider").to_ascii_lowercase();
    let id = attr(&tag, "id");
    if valid_addonrepo(&provider, &id) {
        Some((provider, id))
    } else {
        None
    }
}

fn meta_content(html: &str, key: &str) -> String {
    for tag in re(r"(?is)<meta\b[^>]*>").find_iter(html) {
        let tag = tag.as_str();
        if attr(tag, "property").eq_ignore_ascii_case(key) || attr(tag, "name").eq_ignore_ascii_case(key) {
            return attr(tag, "content");
        }
    }
    String::new()
}

async fn addonrepo_info(provider: &str, id: &str) -> Result<Value, String> {
    if !valid_addonrepo(provider, id) {
        return Err("некорректная ссылка addon-repo".into());
    }
    fetch_json(
        &format!("{ADDONREPO}/addons/{}/{}?releasesToLoad=3", urlencoding(provider), urlencoding(id)),
        Duration::from_secs(300),
    )
    .await
}

async fn ru_project(project_type: &str, id: &str) -> Result<Value, String> {
    let (path, html) = ru_article(id).await?;
    let raw_title = {
        let og = meta_content(&html, "og:title");
        if og.is_empty() {
            re(r"(?s)<h1[^>]*>(.*?)</h1>").captures(&html).map(|c| strip_tags(&c[1])).unwrap_or_else(|| "Проект".into())
        } else {
            og
        }
    };
    let (title, title_versions, kind) = ru_clean_title(&raw_title);
    if !kind.is_empty() && kind != project_type {
        return Err("тип проекта не совпадает со страницей RuMinecraft".into());
    }
    let description = meta_content(&html, "og:description");
    let icon = abs_url(RU_BASE, &meta_content(&html, "og:image"));
    let body = re(r#"(?s)<div class="fullstory-content[^"]*">(.*?)</div>\s*</div>"#)
        .captures(&html)
        .map(|c| c[1].to_string())
        .unwrap_or_else(|| description.clone());
    let mut gallery = Vec::new();
    let mut seen = HashSet::new();
    for c in re(r#"<img[^>]+(?:data-src|src)="([^"]+/uploads/posts/[^"]+)""#).captures_iter(&body) {
        let url = abs_url(RU_BASE, &c[1]);
        if url.is_empty() || url.contains("/thumbs/") || !seen.insert(url.clone()) {
            continue;
        }
        gallery.push(json!({ "url": url, "raw_url": url, "title": "", "description": "", "featured": gallery.is_empty(), "ordering": gallery.len() }));
        if gallery.len() >= 12 {
            break;
        }
    }
    let mut game_versions = title_versions;
    let mut loaders: Vec<String> = Vec::new();
    if let Some((provider, addon_id)) = ru_addon(&html) {
        if let Ok(info) = addonrepo_info(&provider, &addon_id).await {
            let versions: Vec<String> = info["minecraftVersions"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v["id"].as_str().map(String::from)).collect())
                .unwrap_or_default();
            if !versions.is_empty() {
                game_versions = versions;
            }
            loaders = info["loaders"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_lowercase())).collect())
                .unwrap_or_default();
        }
    }
    let author = re(r#"(?s)fullstory-author-info[^"]*">(.*?)</div>"#)
        .captures(&html)
        .map(|c| strip_tags(&c[1]))
        .unwrap_or_default();
    let members = if author.is_empty() {
        vec![]
    } else {
        vec![json!({ "user": { "id": author, "username": truncate(&author, 40), "avatar_url": "" }, "role": "" })]
    };
    Ok(json!({
        "project": {
            "id": format!("ruminecraft:{path}"),
            "slug": path,
            "title": title,
            "description": truncate(&description, 240),
            "body": clean_body_html(RU_BASE, &body),
            "icon_url": icon,
            "downloads": 0,
            "followers": 0,
            "categories": loaders,
            "project_type": project_type,
            "gallery": gallery,
            "game_versions": game_versions,
            "loaders": loaders,
            "client_side": "optional",
            "server_side": "optional",
            "license": { "id": "", "name": "" },
            "published": "",
            "updated": "",
            "external_url": format!("{RU_BASE}/{path}.html"),
            "external_name": "RuMinecraft",
        },
        "members": members,
    }))
}

fn addonrepo_release_version(project_id: &str, r: &Value) -> Option<ModrinthVersion> {
    let file_id = r["id"].as_i64().unwrap_or(0);
    if file_id <= 0 {
        return None;
    }
    let filename = modrinth::safe_name(r["fileName"].as_str().unwrap_or("file.jar")).ok()?;
    let version_type = r["releaseType"].as_str().unwrap_or("release").to_ascii_lowercase();
    let version_type = if matches!(version_type.as_str(), "release" | "beta" | "alpha") { version_type } else { "release".into() };
    let mut loaders: Vec<String> = Vec::new();
    if let Some(values) = r["loaders"].as_array() {
        for loader in values.iter().filter_map(|v| v.as_str()).map(|s| s.to_ascii_lowercase()) {
            if matches!(loader.as_str(), "fabric" | "forge" | "neoforge" | "quilt" | "optifine" | "iris") && !loaders.contains(&loader) {
                loaders.push(loader);
            }
        }
    }
    Some(ModrinthVersion {
        id: format!("ruminecraft:{file_id}"),
        project_id: project_id.to_string(),
        name: r["name"].as_str().unwrap_or(&filename).chars().take(200).collect(),
        version_number: r["name"].as_str().unwrap_or(&filename).chars().take(200).collect(),
        version_type,
        changelog: None,
        date_published: r["publishedAt"].as_str().unwrap_or("").to_string(),
        downloads: r["downloadCount"].as_i64().unwrap_or(0).max(0),
        game_versions: r["minecraftVersions"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str())
                    .filter(|v| instances::validate_mc_version(v).is_ok())
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default(),
        loaders,
        files: vec![ModrinthFile {
            url: format!("{ADDONREPO}/releases/{file_id}/download"),
            filename,
            primary: true,
            size: r["size"].as_i64().unwrap_or(0).max(0),
            sha512: String::new(),
        }],
        dependencies: vec![],
    })
}

async fn ru_versions(project_type: &str, id: &str, loaders: &[String], game_versions: &[String]) -> Result<Vec<ModrinthVersion>, String> {
    let (path, html) = ru_article(id).await?;
    let raw_title = {
        let og = meta_content(&html, "og:title");
        if og.is_empty() {
            re(r"(?s)<h1[^>]*>(.*?)</h1>").captures(&html).map(|c| strip_tags(&c[1])).unwrap_or_default()
        } else {
            og
        }
    };
    let (_, _, kind) = ru_clean_title(&raw_title);
    if !kind.is_empty() && kind != project_type {
        return Err("тип проекта не совпадает со страницей RuMinecraft".into());
    }
    let project_id = format!("ruminecraft:{path}");
    let Some((provider, addon_id)) = ru_addon(&html) else {
        return Err("на странице RuMinecraft нет ссылки на файлы проекта".into());
    };
    let mut params = vec!["page=0".to_string(), "size=100".to_string()];
    if !game_versions.is_empty() {
        params.push(format!("minecraftVersion={}", urlencoding(&game_versions.join(","))));
    }
    if project_type == "mod" && loaders.len() == 1 {
        params.push(format!("loader={}", urlencoding(&loaders[0].to_uppercase())));
    }
    let url = format!("{ADDONREPO}/addons/{provider}/{addon_id}/releases?{}", params.join("&"));
    match fetch_json(&url, Duration::from_secs(180)).await {
        Ok(data) => {
            let mut out: Vec<ModrinthVersion> = data["content"]
                .as_array()
                .map(|a| a.iter().filter_map(|r| addonrepo_release_version(&project_id, r)).collect())
                .unwrap_or_default();
            // Догружаем остальные страницы и при фильтрах: иначе старые
            // релизы пропадают из списка и точная установка их не находит.
            let total_pages = data["totalPages"].as_i64().unwrap_or(1).clamp(1, 50);
            for page in 1..total_pages {
                let mut page_params = vec![format!("page={page}")];
                page_params.extend(params.iter().skip(1).cloned());
                let page_url = format!("{ADDONREPO}/addons/{provider}/{addon_id}/releases?{}", page_params.join("&"));
                match fetch_json(&page_url, Duration::from_secs(180)).await {
                    Ok(more) => {
                        let Some(arr) = more["content"].as_array() else { break };
                        if arr.is_empty() {
                            break;
                        }
                        out.extend(arr.iter().filter_map(|r| addonrepo_release_version(&project_id, r)));
                    }
                    Err(_) => break,
                }
            }
            let filtered = filter_versions(out, project_type, loaders, game_versions);
            if filtered.is_empty() && provider == "curseforge" {
                if let Ok(list) = cf_versions_by_id(project_type, &addon_id, loaders, game_versions).await {
                    if !list.is_empty() {
                        return Ok(list.into_iter().map(|mut v| { v.project_id = project_id.clone(); v }).collect());
                    }
                }
            }
            Ok(filtered)
        }
        Err(e) => {
            // Для части ресурсспаков/шейдеров addon-repo отдаёт ошибку —
            // тогда берём файлы того же проекта CurseForge через CFWidget.
            if provider == "curseforge" {
                if let Ok(list) = cf_versions_by_id(project_type, &addon_id, loaders, game_versions).await {
                    if !list.is_empty() {
                        return Ok(list.into_iter().map(|mut v| { v.project_id = project_id.clone(); v }).collect());
                    }
                }
            }
            Err(e)
        }
    }
}

fn filter_versions(list: Vec<ModrinthVersion>, project_type: &str, loaders: &[String], game_versions: &[String]) -> Vec<ModrinthVersion> {
    let mut seen = HashSet::new();
    list.into_iter()
        .filter(|v| seen.insert(v.id.clone()))
        .filter(|v| {
            let game_ok = game_versions.is_empty()
                || v.game_versions.is_empty()
                || v.game_versions
                    .iter()
                    .any(|available| game_versions.iter().any(|requested| version_matches(requested, available)));
            let loader_ok = project_type != "mod"
                || loaders.is_empty()
                || v.loaders.is_empty()
                || v.loaders.iter().any(|l| loaders.iter().any(|requested| l.eq_ignore_ascii_case(requested)));
            game_ok && loader_ok
        })
        .collect()
}

// ---------- CurseForge ----------

fn cf_category(project_type: &str) -> &'static str {
    match project_type {
        "resourcepack" => "texture-packs",
        "map" => "worlds",
        "shader" => "shaders",
        "modpack" => "modpacks",
        _ => "mc-mods",
    }
}

fn cf_curated(project_type: &str) -> Vec<&'static str> {
    match project_type {
        "resourcepack" => vec!["faithful-32x", "faithful-64x", "bare-bones", "fresh-animations", "default-dark-mode", "xalis-enchanted-books"],
        "shader" => vec!["complementary-reimagined", "complementary-unbound", "bsl-shaders", "sildurs-vibrant-shaders", "makeup-ultra-fast-shaders"],
        "map" => vec!["doze-off", "diversity", "diversity-2", "the-building-game", "escape-the-room", "the-escape", "five-nights-at-freddys", "parkour-map"],
        "modpack" => vec!["all-the-mods-10", "all-the-mods-9", "better-mc-forge-bmc4", "prominence-2-rpg", "cottage-witch"],
        _ => vec!["sodium", "jei", "create", "appleskin", "jade", "journeymap", "waystones", "iron-chests", "xaeros-minimap", "lithium", "ferrite-core", "entityculling"],
    }
}

fn cf_semaphore() -> &'static tokio::sync::Semaphore {
    static SEMAPHORE: OnceLock<tokio::sync::Semaphore> = OnceLock::new();
    SEMAPHORE.get_or_init(|| tokio::sync::Semaphore::new(4))
}

async fn cf_project_json(category: &str, slug: &str) -> Result<Value, String> {
    if !matches!(category, "mc-mods" | "texture-packs" | "worlds" | "shaders" | "modpacks")
        || slug.is_empty()
        || slug.len() > 128
        || !slug.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("некорректная ссылка на проект CurseForge".into());
    }
    let _permit = cf_semaphore().acquire().await.map_err(|e| e.to_string())?;
    fetch_json(&format!("{CFWIDGET}/minecraft/{category}/{}", urlencoding(slug)), Duration::from_secs(300)).await
}

fn cf_categories(p: &Value) -> Vec<String> {
    match &p["categories"] {
        Value::Array(a) => a.iter().filter_map(|v| v.as_str().map(String::from)).collect(),
        Value::String(s) if !s.is_empty() => vec![s.clone()],
        _ => vec![],
    }
}

fn cf_game_versions(p: &Value) -> Vec<String> {
    let mut versions: Vec<String> = p["versions"]
        .as_object()
        .map(|o| o.keys().filter(|k| !extract_mc_versions(k).is_empty()).cloned().collect())
        .unwrap_or_default();
    versions.sort_by(|a, b| version_cmp(b, a));
    versions
}

fn cf_loaders(p: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Some(files) = p["files"].as_array() {
        for f in files {
            if let Some(tags) = f["versions"].as_array() {
                for t in tags.iter().filter_map(|v| v.as_str()) {
                    let lower = t.to_lowercase();
                    if ["fabric", "forge", "neoforge", "quilt", "optifine", "iris"].contains(&lower.as_str()) && !out.contains(&lower) {
                        out.push(lower);
                    }
                }
            }
        }
    }
    out
}

fn cf_hit(category: &str, slug: &str, p: &Value) -> Value {
    let author = p["members"]
        .as_array()
        .and_then(|a| a.first())
        .and_then(|m| m["username"].as_str())
        .unwrap_or("");
    let updated = p["files"]
        .as_array()
        .and_then(|a| a.first())
        .and_then(|f| f["uploaded_at"].as_str())
        .unwrap_or_else(|| p["created_at"].as_str().unwrap_or(""));
    let mut categories = cf_categories(p);
    for loader in cf_loaders(p) {
        if !categories.contains(&loader) {
            categories.push(loader);
        }
    }
    hit(
        &format!("curseforge:{category}/{slug}"),
        p["title"].as_str().unwrap_or(slug),
        p["summary"].as_str().unwrap_or(""),
        author,
        p["thumbnail"].as_str().unwrap_or(""),
        categories,
        p["downloads"]["total"].as_i64().unwrap_or(0),
        0,
        updated,
        cf_game_versions(p),
    )
}

async fn cf_browse(project_type: &str, query: &str, page: u32, per_page: u32, sort: &str, game_version: &str, loader: &str) -> Result<Value, String> {
    if project_type == "datapack" {
        return Ok(json!({ "hits": [], "total_hits": 0 }));
    }
    let category = cf_category(project_type);
    let query = query.trim();
    let slugs: Vec<String> = if query.is_empty() {
        cf_curated(project_type).into_iter().map(String::from).collect()
    } else {
        let mut candidates: Vec<String> = Vec::new();
        let exact = slugify(query);
        if !exact.is_empty() {
            candidates.push(exact);
        }
        let bing_query = format!("site:curseforge.com/minecraft/{category}/ {query}");
        let rss_url = format!("https://www.bing.com/search?format=rss&count=20&q={}", urlencoding(&bing_query));
        if let Ok(rss) = fetch_text(&rss_url, Duration::from_secs(120)).await {
            let pattern = format!(r"curseforge\.com/minecraft/{category}/([a-z0-9][a-z0-9_-]*)");
            for c in re(&pattern).captures_iter(&decode_entities(&rss)) {
                let slug = c[1].to_string();
                if slug != "search" && !candidates.contains(&slug) {
                    candidates.push(slug);
                }
            }
        }
        candidates.truncate(12);
        candidates
    };
    let fetched = futures_util::future::join_all(slugs.iter().map(|slug| async move {
        let result = cf_project_json(category, slug).await;
        (slug.clone(), result)
    }))
    .await;
    let mut hits: Vec<Value> = Vec::new();
    for (slug, result) in fetched {
        if let Ok(p) = result {
            if p["title"].as_str().map(|t| !t.is_empty()).unwrap_or(false) {
                hits.push(cf_hit(category, &slug, &p));
            }
        }
    }
    hits.retain(|h| hit_matches_filters(h, project_type, game_version, loader));
    if sort == "relevance" && !query.is_empty() {
        let q = query.to_lowercase();
        hits.sort_by(|a, b| {
            let score = |h: &Value| {
                let name = h["name"].as_str().unwrap_or("").to_lowercase();
                if name == q { 0 } else if name.starts_with(&q) { 1 } else if name.contains(&q) { 2 } else { 3 }
            };
            score(a).cmp(&score(b)).then_with(|| b["downloads"].as_i64().unwrap_or(0).cmp(&a["downloads"].as_i64().unwrap_or(0)))
        });
    } else {
        sort_hits(&mut hits, sort);
    }
    let total = hits.len() as i64;
    Ok(page_slice(hits, page, per_page, total))
}

fn cf_locator(id: &str) -> Result<(String, String), String> {
    let rest = id.strip_prefix("curseforge:").unwrap_or(id).trim_matches('/');
    let mut parts = rest.splitn(2, '/');
    let category = parts.next().unwrap_or("");
    let slug = parts.next().unwrap_or("");
    if !matches!(category, "mc-mods" | "texture-packs" | "worlds" | "shaders" | "modpacks")
        || slug.is_empty()
        || !slug.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("некорректная ссылка на проект CurseForge".into());
    }
    Ok((category.to_string(), slug.to_string()))
}

async fn cf_project(project_type: &str, id: &str) -> Result<Value, String> {
    let (category, slug) = cf_locator(id)?;
    let p = cf_project_json(&category, &slug).await?;
    let members: Vec<Value> = p["members"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|m| json!({
                    "user": { "id": m["id"].clone(), "username": m["username"].as_str().unwrap_or(""), "avatar_url": "" },
                    "role": m["title"].as_str().unwrap_or(""),
                }))
                .collect()
        })
        .unwrap_or_default();
    let updated = p["files"]
        .as_array()
        .and_then(|a| a.first())
        .and_then(|f| f["uploaded_at"].as_str())
        .unwrap_or("");
    let license = match &p["license"] {
        Value::String(s) => s.clone(),
        Value::Object(o) => o.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        _ => String::new(),
    };
    Ok(json!({
        "project": {
            "id": format!("curseforge:{category}/{slug}"),
            "slug": slug,
            "title": p["title"].as_str().unwrap_or(&slug),
            "description": p["summary"].as_str().unwrap_or(""),
            "body": clean_body_html("https://www.curseforge.com", p["description"].as_str().unwrap_or("")),
            "icon_url": safe_catalog_url("", p["thumbnail"].as_str().unwrap_or("")).unwrap_or_default(),
            "downloads": p["downloads"]["total"].as_i64().unwrap_or(0),
            "followers": 0,
            "categories": cf_categories(&p),
            "project_type": project_type,
            "gallery": [],
            "game_versions": cf_game_versions(&p),
            "loaders": cf_loaders(&p),
            "client_side": "optional",
            "server_side": "optional",
            "license": { "id": "", "name": license },
            "published": p["created_at"].as_str().unwrap_or(""),
            "updated": updated,
            "external_url": safe_catalog_url("", p["urls"]["curseforge"].as_str().unwrap_or(""))
                .filter(|url| url.starts_with("https://www.curseforge.com/") || url.starts_with("https://curseforge.com/"))
                .unwrap_or_else(|| format!("https://www.curseforge.com/minecraft/{category}/{slug}")),
            "external_name": "CurseForge",
        },
        "members": members,
    }))
}

fn cf_file_version(project_id: &str, f: &Value) -> Option<ModrinthVersion> {
    let file_id = f["id"].as_i64().unwrap_or(0);
    if file_id <= 0 {
        return None;
    }
    let filename = modrinth::safe_name(f["name"].as_str().unwrap_or("file.jar")).ok()?;
    let tags: Vec<String> = f["versions"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
    let mut game_versions: Vec<String> = Vec::new();
    for tag in &tags {
        for version in extract_mc_versions(tag) {
            if !game_versions.contains(&version) {
                game_versions.push(version);
            }
        }
    }
    if game_versions.is_empty() {
        if let Some(v) = f["version"].as_str() {
            game_versions = extract_mc_versions(v);
        }
    }
    let mut loaders: Vec<String> = Vec::new();
    for loader in tags.iter().map(|t| t.to_ascii_lowercase()) {
        if matches!(loader.as_str(), "fabric" | "forge" | "neoforge" | "quilt" | "optifine" | "iris") && !loaders.contains(&loader) {
            loaders.push(loader);
        }
    }
    let version_type = f["type"].as_str().unwrap_or("release").to_ascii_lowercase();
    let version_type = if matches!(version_type.as_str(), "release" | "beta" | "alpha") { version_type } else { "release".into() };
    Some(ModrinthVersion {
        id: format!("curseforge:{file_id}"),
        project_id: project_id.to_string(),
        name: f["display"].as_str().unwrap_or(&filename).chars().take(200).collect(),
        version_number: f["display"].as_str().unwrap_or(&filename).chars().take(200).collect(),
        version_type,
        changelog: None,
        date_published: f["uploaded_at"].as_str().unwrap_or("").to_string(),
        downloads: f["downloads"].as_i64().unwrap_or(0).max(0),
        game_versions,
        loaders,
        files: vec![ModrinthFile {
            url: format!("https://edge.forgecdn.net/files/{}/{}/{}", file_id / 1000, file_id % 1000, urlencoding(&filename)),
            filename,
            primary: true,
            size: f["filesize"].as_i64().unwrap_or(0).max(0),
            sha512: String::new(),
        }],
        dependencies: vec![],
    })
}

async fn cf_versions(project_type: &str, id: &str, loaders: &[String], game_versions: &[String]) -> Result<Vec<ModrinthVersion>, String> {
    let (category, slug) = cf_locator(id)?;
    let p = cf_project_json(&category, &slug).await?;
    let project_id = format!("curseforge:{category}/{slug}");
    let list: Vec<ModrinthVersion> = p["files"]
        .as_array()
        .map(|a| a.iter().filter_map(|f| cf_file_version(&project_id, f)).collect())
        .unwrap_or_default();
    if list.is_empty() {
        // Часть авторов запрещает распространение через сторонние лаунчеры:
        // список файлов тогда пуст и скачать проект нельзя.
        if let Some(numeric) = p["id"].as_i64() {
            if let Ok(fallback) = cf_versions_by_id(project_type, &numeric.to_string(), loaders, game_versions).await {
                if !fallback.is_empty() {
                    return Ok(fallback);
                }
            }
        }
        return Err("у проекта CurseForge нет доступных для скачивания файлов (автор мог запретить распространение через лаунчеры)".into());
    }
    Ok(filter_versions(list, project_type, loaders, game_versions))
}

async fn cf_versions_by_id(project_type: &str, numeric_id: &str, loaders: &[String], game_versions: &[String]) -> Result<Vec<ModrinthVersion>, String> {
    let category = cf_category(project_type);
    let p = cf_project_json(category, numeric_id).await?;
    let project_id = format!("curseforge:{category}/{numeric_id}");
    let list: Vec<ModrinthVersion> = p["files"]
        .as_array()
        .map(|a| a.iter().filter_map(|f| cf_file_version(&project_id, f)).collect())
        .unwrap_or_default();
    Ok(filter_versions(list, project_type, loaders, game_versions))
}

// ---------- публичный интерфейс каталога ----------

pub async fn browse(
    source: &str,
    project_type: &str,
    query: &str,
    page: u32,
    per_page: u32,
    sort: &str,
    game_version: &str,
    loader: &str,
) -> Result<Value, String> {
    check_source(source)?;
    check_type(project_type)?;
    let query = query.trim();
    if query.chars().count() > 200 {
        return Err("слишком длинный поисковый запрос".into());
    }
    if !matches!(sort, "" | "relevance" | "downloads" | "follows" | "newest" | "updated") {
        return Err("неизвестная сортировка каталога".into());
    }
    if !game_version.is_empty() {
        instances::validate_mc_version(game_version)?;
    }
    if !loader.is_empty()
        && !matches!(loader, "fabric" | "forge" | "neoforge" | "quilt" | "optifine" | "iris" | "vanilla")
    {
        return Err("неизвестный загрузчик".into());
    }
    let page = page.clamp(1, 50);
    let per_page = per_page.clamp(1, 50);
    let result = match source {
        "minecraft-inside" => mi_browse(project_type, query, page, per_page, sort, game_version, loader).await,
        "ruminecraft" => ru_browse(project_type, query, page, per_page, sort, game_version, loader).await,
        _ => cf_browse(project_type, query, page, per_page, sort, game_version, loader).await,
    };
    result.map_err(|e| friendly(source, &e))
}

pub async fn project(source: &str, project_type: &str, id: &str) -> Result<Value, String> {
    validate_project_locator(source, project_type, id)?;
    let result = match source {
        "minecraft-inside" => mi_project(project_type, id).await,
        "ruminecraft" => ru_project(project_type, id).await,
        _ => cf_project(project_type, id).await,
    };
    result.map_err(|e| friendly(source, &e))
}

pub async fn versions(
    source: &str,
    project_type: &str,
    id: &str,
    loaders: &[String],
    game_versions: &[String],
) -> Result<Vec<ModrinthVersion>, String> {
    validate_project_locator(source, project_type, id)?;
    if loaders.len() > 8 || game_versions.len() > 16 {
        return Err("слишком много фильтров версий".into());
    }
    let mut seen_loaders = HashSet::new();
    let mut normalized_loaders: Vec<String> = Vec::new();
    for loader in loaders {
        let loader = loader.trim().to_ascii_lowercase();
        if loader.is_empty() {
            continue;
        }
        if !matches!(
            loader.as_str(),
            "fabric" | "forge" | "neoforge" | "quilt" | "optifine" | "iris" | "canvas" | "vanilla" | "datapack" | "minecraft"
        ) {
            return Err("неизвестный загрузчик".into());
        }
        if seen_loaders.insert(loader.clone()) {
            normalized_loaders.push(loader);
        }
    }
    for game_version in game_versions {
        if !game_version.trim().is_empty() {
            instances::validate_mc_version(game_version)?;
        }
    }
    let result = match source {
        "minecraft-inside" => mi_versions(project_type, id, &normalized_loaders, game_versions).await,
        "ruminecraft" => ru_versions(project_type, id, &normalized_loaders, game_versions).await,
        _ => cf_versions(project_type, id, &normalized_loaders, game_versions).await,
    };
    result.map_err(|e| friendly(source, &e))
}

// ---------- установка ----------

fn referer_for(source: &str, project_id: &str) -> String {
    match source {
        "minecraft-inside" => mi_path(project_id).map(|p| format!("{MI_BASE}/{p}.html")).unwrap_or_else(|_| MI_BASE.into()),
        "ruminecraft" => ru_path(project_id).map(|p| format!("{RU_BASE}/{p}.html")).unwrap_or_else(|_| RU_BASE.into()),
        _ => cf_locator(project_id)
            .map(|(c, s)| format!("https://www.curseforge.com/minecraft/{c}/{s}"))
            .unwrap_or_else(|_| "https://www.curseforge.com/minecraft".into()),
    }
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn filename_from_download(info: &modrinth::DownloadedFile, fallback: &str) -> String {
    let disposition = &info.content_disposition;
    if let Some(c) = re(r#"(?i)filename\*=UTF-8''([^;]+)"#).captures(disposition) {
        let name = percent_decode(c[1].trim().trim_matches('"'));
        if modrinth::safe_name(&name).is_ok() {
            return name;
        }
    }
    if let Some(c) = re(r#"(?i)filename="([^"]+)""#).captures(disposition) {
        let name = percent_decode(&c[1]);
        if modrinth::safe_name(&name).is_ok() {
            return name;
        }
    }
    let path = info.final_url.split(['?', '#']).next().unwrap_or("");
    if let Some(last) = path.rsplit('/').next() {
        let name = percent_decode(last);
        if name.contains('.') && modrinth::safe_name(&name).is_ok() {
            return name;
        }
    }
    fallback.to_string()
}

fn is_zip_file(path: &Path) -> bool {
    let mut buf = [0u8; 4];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut buf))
        .map(|_| buf == [b'P', b'K', 3, 4] || buf == [b'P', b'K', 5, 6] || buf == [b'P', b'K', 7, 8])
        .unwrap_or(false)
}

async fn download_external(
    source: &str,
    project_id: &str,
    url: &str,
    dest: &Path,
    max_bytes: u64,
    expected_size: u64,
) -> Result<modrinth::DownloadedFile, String> {
    if safe_catalog_url("", url).is_none() {
        return Err(format!("небезопасная ссылка скачивания: {url}"));
    }
    let referer = referer_for(source, project_id);
    let hs = headers(&[("Referer", &referer)]);
    // Скачивание с самого Minecraft Inside идёт в той же очереди, что и
    // страницы каталога. Внешние ссылки сборок (например, Google Drive)
    // этим ограничением не затрагиваются.
    let mi_download = source == "minecraft-inside" && is_mi_url(url);
    let mut last = String::new();
    for attempt in 0..3u32 {
        if mi_download {
            if let Err(e) = mi_before_download().await {
                last = e;
                break;
            }
        } else if attempt > 0 {
            tokio::time::sleep(catalog_retry_delay(&last, attempt - 1)).await;
        }
        match modrinth::download_https_limited_expected(url, dest, max_bytes, expected_size, &hs).await {
            Ok(info) => {
                if info.size == 0 {
                    last = "источник отдал пустой файл".into();
                    continue;
                }
                if info.content_type.contains("text/html") && !is_zip_file(dest) {
                    last = "источник вместо файла отдал страницу (возможно, нужна проверка на сайте)".into();
                    if mi_download {
                        // Проверка/блокировка вместо файла: повтор сразу только
                        // продлит ограничение, поэтому уходим в cooldown.
                        mark_mi_cooldown();
                        break;
                    }
                    continue;
                }
                return Ok(info);
            }
            Err(e) => {
                last = e;
                if mi_download && is_blocked_error(&last) {
                    mark_mi_cooldown();
                    break;
                }
            }
        }
    }
    let _ = std::fs::remove_file(dest);
    Err(friendly(source, &last))
}

fn map_world_name(raw: &str, title: &str) -> String {
    let candidate = if raw.trim().is_empty() { title } else { raw };
    let cleaned: String = candidate
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() { ' ' } else { c })
        .collect();
    let mut name = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    name = name.trim_matches(|c| c == '.' || c == ' ').chars().take(80).collect::<String>().trim_end().to_string();
    if name.is_empty() {
        return "Карта".into();
    }
    if matches!(
        name.to_uppercase().as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9" | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
    ) {
        name.push_str(" map");
    }
    name
}

fn unique_world_dir(saves: &Path, base: &str) -> PathBuf {
    let first = saves.join(base);
    if !first.exists() {
        return first;
    }
    for n in 2..10_000 {
        let candidate = saves.join(format!("{base} ({n})"));
        if !candidate.exists() {
            return candidate;
        }
    }
    saves.join(format!("{base} ({})", std::process::id()))
}

/// Распаковывает ZIP-карту в `saves`. Поддерживает `level.dat` в корне архива,
/// `НазваниеМира/level.dat`, `saves/НазваниеМира/level.dat` и несколько миров в одном архиве.
/// Существующий мир никогда не перезаписывается: повторная установка создаёт копию с суффиксом.
fn extract_map_archive(path: &Path, saves: &Path, title: &str) -> Result<Vec<String>, String> {
    modrinth::validate_zip_archive(path, "map")?;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    if zip.len() > 200_000 {
        return Err("в архиве карты слишком много записей".into());
    }
    let mut names = Vec::new();
    let mut seen_names = HashSet::new();
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(|e| e.to_string())?;
        if entry.unix_mode().map(|mode| mode & 0o170000 == 0o120000).unwrap_or(false) {
            return Err("в архиве карты есть symlink-запись".into());
        }
        let name = entry.name().replace('\\', "/");
        if name.len() > 4096 || !seen_names.insert(name.to_ascii_lowercase()) {
            return Err("в архиве карты есть дублирующиеся или слишком длинные имена".into());
        }
        names.push(name);
    }
    let mut roots: Vec<String> = Vec::new();
    for name in &names {
        let clean = name.trim_start_matches("./");
        if clean.starts_with("__MACOSX/") {
            continue;
        }
        let lower = clean.to_lowercase();
        if lower == "level.dat" {
            roots.push(String::new());
        } else if lower.ends_with("/level.dat") {
            roots.push(clean[..clean.len() - "/level.dat".len()].to_string());
        }
    }
    roots.sort();
    roots.dedup();
    let all_roots = roots.clone();
    roots.retain(|root| !all_roots.iter().any(|other| other != root && (other.is_empty() || root.starts_with(&format!("{other}/")))));
    if roots.is_empty() {
        return Err("в архиве карты нет level.dat — это не мир Minecraft".into());
    }
    if let Ok(metadata) = std::fs::symlink_metadata(saves) {
        if metadata.file_type().is_symlink() || !metadata.file_type().is_dir() {
            return Err("папка saves недоступна для установки карты".into());
        }
    }
    std::fs::create_dir_all(saves).map_err(|e| e.to_string())?;
    let mut installed = Vec::new();
    let mut created: Vec<PathBuf> = Vec::new();
    let mut total_size = 0u64;
    let mut total_files = 0usize;
    for root in roots.iter() {
        let raw_name = if root.is_empty() { title } else { root.rsplit('/').next().unwrap_or(title) };
        let raw_name = if matches!(raw_name.to_lowercase().as_str(), "saves" | ".minecraft") { title } else { raw_name };
        let base = map_world_name(raw_name, title);
        let tmp = saves.join(format!(".xdmap-{}", instances::unique_suffix()));
        let prefix = if root.is_empty() { String::new() } else { format!("{root}/") };
        let one = (|| -> Result<PathBuf, String> {
            std::fs::create_dir(&tmp).map_err(|e| e.to_string())?;
            let mut has_level = false;
            let mut destinations = HashSet::new();
            for i in 0..zip.len() {
                let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
                if entry.is_dir() {
                    continue;
                }
                let name = entry.name().replace('\\', "/");
                let clean = name.trim_start_matches("./");
                if clean.starts_with("__MACOSX/") {
                    continue;
                }
                let Some(rest) = clean.strip_prefix(prefix.as_str()) else { continue };
                if rest.is_empty() || (root.is_empty() && (rest.starts_with("saves/") || rest.starts_with(".minecraft/"))) {
                    continue;
                }
                let Ok(rel) = modrinth::safe_relative(rest) else { continue };
                if !destinations.insert(rel.to_string_lossy().replace('\\', "/").to_ascii_lowercase()) {
                    return Err("в архиве карты дублируется файл".into());
                }
                total_files += 1;
                if total_files > 200_000 {
                    return Err("в архиве карты слишком много файлов".into());
                }
                if rest.eq_ignore_ascii_case("level.dat") {
                    has_level = true;
                }
                let dest = tmp.join(rel);
                let declared_size = entry.size();
                instances::extract_zip_entry_limited(&mut entry, declared_size, &dest, &mut total_size, false)?;
                if total_size > 20 * 1024 * 1024 * 1024 {
                    return Err("карта после распаковки слишком большая".into());
                }
            }
            if !has_level {
                return Err("в архиве карты нет level.dat — это не мир Minecraft".into());
            }
            for _ in 0..100 {
                let dest = unique_world_dir(saves, &base);
                if dest.exists() {
                    continue;
                }
                match std::fs::rename(&tmp, &dest) {
                    Ok(()) => return Ok(dest),
                    Err(_) if dest.exists() => continue,
                    Err(e) => return Err(e.to_string()),
                }
            }
            Err("не удалось подобрать свободное имя мира".into())
        })();
        match one {
            Ok(dest) => {
                installed.push(dest.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| base.clone()));
                created.push(dest);
            }
            Err(e) => {
                let _ = std::fs::remove_dir_all(&tmp);
                for dir in created {
                    let _ = std::fs::remove_dir_all(dir);
                }
                return Err(e);
            }
        }
    }
    Ok(installed)
}

pub async fn install_version(
    app: Option<&AppHandle>,
    source: &str,
    project_type: &str,
    project_id: &str,
    version: &ModrinthVersion,
    title: &str,
    instance_id: &str,
    world: Option<&str>,
) -> Result<InstallResult, String> {
    check_source(source)?;
    check_type(project_type)?;
    if project_type == "modpack" {
        return Err("модпак ставится как новый инстанс".into());
    }
    let (trusted_version, trusted_title, _trusted_icon) =
        trusted_external_version(source, project_type, project_id, version).await?;
    let version = &trusted_version;
    let title: &str = &trusted_title;
    let _install_guard = instances::lock_instance_install(instance_id).await;
    let _operation = instances::try_begin_instance_operation(instance_id)?;
    let instance = instances::load_instance(instance_id)?;
    if project_type == "mod" && !matches!(instance.loader.as_str(), "fabric" | "forge" | "neoforge") {
        return Err(format!(
            "в инстансе «{}» загрузчик {} — моды нужны Fabric, Forge или NeoForge",
            instance.name, instance.loader
        ));
    }
    external_version_compatible(source, project_type, version, &instance)?;
    let game = instances::ensure_dirs(instance_id)?;
    let folder = if project_type == "map" {
        "saves".to_string()
    } else if project_type == "datapack" {
        let world = modrinth::validate_world(&game, world)?;
        modrinth::folder_for(project_type, Some(&world))?
    } else {
        modrinth::folder_for(project_type, None)?
    };
    let file = version.files.iter().find(|f| f.primary).or_else(|| version.files.first()).ok_or("у версии нет файлов")?;
    if safe_catalog_url("", &file.url).is_none() {
        return Err("каталог вернул небезопасную ссылку скачивания".into());
    }
    let max_bytes = external_max_bytes(project_type);
    if file.size > 0 && file.size as u64 > max_bytes {
        return Err("файл проекта слишком большой".into());
    }
    let dir = game.join(&folder);
    let tmp = modrinth::staging_path(&game, &file.filename);
    if project_type == "map" {
        modrinth::progress(app, -1, -1, &format!("Скачиваю карту {title}"));
    } else {
        modrinth::progress(app, -1, -1, &format!("Скачиваю {title} {}", version.version_number));
    }
    let info = download_external(source, project_id, &file.url, &tmp, max_bytes, file.size.max(0) as u64).await?;
    if let Err(e) = modrinth::validate_zip_archive(&tmp, project_type) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{} отдал некорректный архив: {e}", source_name(source)));
    }
    let (filename, filenames) = if project_type == "map" {
        modrinth::progress(app, -1, -1, &format!("Распаковываю карту {title} в saves"));
        let worlds = match extract_map_archive(&tmp, &dir, title) {
            Ok(worlds) => worlds,
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
        };
        let _ = std::fs::remove_file(&tmp);
        let first = worlds.first().cloned().ok_or_else(|| "карта не распаковалась".to_string())?;
        (first, worlds)
    } else {
        let downloaded_name = filename_from_download(&info, &file.filename);
        let filename = match normalize_external_filename(&downloaded_name, project_type) {
            Ok(filename) => filename,
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
        };
        (filename.clone(), vec![filename])
    };

    let entry = InstalledProject {
        project_id: project_id.to_string(),
        version_id: version.id.clone(),
        version_number: version.version_number.clone(),
        project_type: project_type.to_string(),
        title: title.to_string(),
        filename: filename.clone(),
        filenames: filenames.clone(),
        folder: folder.clone(),
    };
    let commit_result = if project_type == "map" {
        modrinth::commit_installed_entry(instance_id, entry)
    } else {
        match modrinth::installed(instance_id) {
            Ok(mut index) => modrinth::commit_installed_file(instance_id, &game, &mut index, entry, &tmp),
            Err(e) => Err(e),
        }
    };
    let _ = std::fs::remove_file(&tmp);
    if let Err(e) = commit_result {
        if project_type == "map" {
            for world_name in &filenames {
                let _ = std::fs::remove_dir_all(game.join("saves").join(world_name));
            }
        }
        return Err(e);
    }
    modrinth::progress(app, -1, -1, "готов");
    Ok(InstallResult { installed: vec![title.to_string()], skipped: vec![] })
}

// ---------- модпаки внешних источников ----------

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
    let extension = parts
        .last()
        .and_then(|name| name.rsplit_once('.'))
        .map(|(_, ext)| ext.to_string())
        .unwrap_or_default();
    parts.len() == 1
        && (matches!(
            parts[0].as_str(),
            ".xdlauncher-projects.json"
                | "instance.json"
                | "servers.dat"
                | "usercache.json"
                | "usernamecache.json"
                | "launcher_profiles.json"
                | "launcher_accounts.json"
                | "accounts.json"
        ) || matches!(extension.as_str(), "bat" | "cmd" | "ps1" | "exe" | "com" | "scr" | "msi"))
}

fn zip_entry_names(path: &Path) -> Result<Vec<String>, String> {
    modrinth::validate_zip_archive(path, "archive")?;
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    if zip.len() > instances::MAX_ZIP_ENTRIES {
        return Err("в архиве модпака слишком много записей".into());
    }
    let mut names = Vec::new();
    let mut seen = HashSet::new();
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(|e| e.to_string())?;
        if entry.unix_mode().map(|mode| mode & 0o170000 == 0o120000).unwrap_or(false) {
            return Err("в архиве модпака есть symlink-запись".into());
        }
        let name = entry.name().replace('\\', "/");
        if name.len() > 4096 || !seen.insert(name.to_ascii_lowercase()) {
            return Err("в архиве модпака есть дублирующиеся или слишком длинные имена".into());
        }
        names.push(name);
    }
    Ok(names)
}

fn read_zip_text(path: &Path, name: &str) -> Result<String, String> {
    modrinth::validate_zip_archive(path, "archive")?;
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    let mut entry = zip.by_name(name).map_err(|_| format!("в архиве нет {name}"))?;
    if entry.unix_mode().map(|mode| mode & 0o170000 == 0o120000).unwrap_or(false) {
        return Err(format!("{name} в архиве является symlink-записью"));
    }
    if entry.size() > instances::MAX_INSTANCE_JSON_BYTES {
        return Err(format!("{name} в архиве слишком большой"));
    }
    let bytes = instances::read_limited(&mut entry, instances::MAX_INSTANCE_JSON_BYTES)?;
    String::from_utf8(bytes).map_err(|_| format!("{name} в архиве не в UTF-8"))
}

fn extract_zip_prefix(path: &Path, prefix: &str, game: &Path, allow_overwrite: bool) -> Result<usize, String> {
    modrinth::validate_zip_archive(path, "archive")?;
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    if zip.len() > instances::MAX_ZIP_ENTRIES {
        return Err("в архиве модпака слишком много записей".into());
    }
    // Сначала проверяем весь выбранный префикс: дубли, symlink и служебные
    // пути не должны обнаруживаться уже после частичной распаковки.
    let mut destinations = HashSet::new();
    let mut selected = 0usize;
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(|e| e.to_string())?;
        if entry.unix_mode().map(|mode| mode & 0o170000 == 0o120000).unwrap_or(false) {
            return Err("в архиве модпака есть symlink-запись".into());
        }
        let name = entry.name().replace('\\', "/");
        if name.len() > 4096 {
            return Err("в архиве модпака слишком длинное имя записи".into());
        }
        let Some(rest) = name
            .get(..prefix.len())
            .filter(|head| head.eq_ignore_ascii_case(prefix))
            .and_then(|_| name.get(prefix.len()..))
        else {
            continue;
        };
        if rest.is_empty() || entry.is_dir() {
            continue;
        }
        let rel = modrinth::safe_relative(rest)?;
        if pack_path_forbidden(&rel) {
            return Err(format!("модпак пытается записать служебный файл {rest}"));
        }
        let key = rel.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
        if !destinations.insert(key) {
            return Err(format!("в архиве модпака дублируется путь {rest}"));
        }
        selected += 1;
        if selected > 200_000 {
            return Err("в архиве модпака слишком много файлов".into());
        }
    }
    let mut total_bytes = 0u64;
    let mut extracted = 0usize;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name().replace('\\', "/");
        let Some(rest) = name
            .get(..prefix.len())
            .filter(|head| head.eq_ignore_ascii_case(prefix))
            .and_then(|_| name.get(prefix.len()..))
        else {
            continue;
        };
        if rest.is_empty() || entry.is_dir() {
            continue;
        }
        let rel = modrinth::safe_relative(rest)?;
        let dest = game.join(&rel);
        let declared_size = entry.size();
        instances::extract_zip_entry_limited(&mut entry, declared_size, &dest, &mut total_bytes, allow_overwrite)?;
        extracted += 1;
    }
    Ok(extracted)
}

async fn cf_resolve_file(project_id: i64, file_id: i64) -> Result<(String, String, String, u64), String> {
    if project_id <= 0 || file_id <= 0 {
        return Err("в manifest.json некорректный идентификатор файла CurseForge".into());
    }
    // Возвращает (имя файла, папка, url, заявленный размер). Категория
    // проекта заранее неизвестна, но миры и вложенные модпаки сюда не входят:
    // их нельзя просто положить ZIP-файлом в mods.
    for category in ["mc-mods", "texture-packs", "shaders"] {
        let Ok(p) = cf_project_json(category, &project_id.to_string()).await else { continue };
        if p["id"].as_i64().map(|id| id != project_id).unwrap_or(false) {
            continue;
        }
        if let Some(files) = p["files"].as_array() {
            if let Some(f) = files.iter().find(|f| f["id"].as_i64() == Some(file_id)) {
                let filename = modrinth::safe_name(f["name"].as_str().unwrap_or(""))?;
                let folder = match category {
                    "texture-packs" => "resourcepacks",
                    "shaders" => "shaderpacks",
                    _ => "mods",
                };
                let declared_size = u64::try_from(f["filesize"].as_i64().unwrap_or(0).max(0)).unwrap_or(0);
                let url = format!("https://edge.forgecdn.net/files/{}/{}/{}", file_id / 1000, file_id % 1000, urlencoding(&filename));
                return Ok((filename, folder.to_string(), url, declared_size));
            }
        }
    }
    Err(format!("файл {file_id} проекта {project_id} недоступен для скачивания"))
}

async fn install_cf_manifest_pack(
    app: Option<&AppHandle>,
    pack_path: &Path,
    title: &str,
    icon: &str,
) -> Result<instances::Instance, String> {
    let manifest: Value = serde_json::from_str(&read_zip_text(pack_path, "manifest.json")?)
        .map_err(|e| format!("manifest.json: {e}"))?;
    let mc = manifest["minecraft"]["version"].as_str().ok_or("в manifest.json не указана версия Minecraft")?.to_string();
    instances::validate_mc_version(&mc)?;
    if let Some(loaders) = manifest["minecraft"]["modLoaders"].as_array() {
        if loaders.len() > 8 {
            return Err("в manifest.json слишком много загрузчиков".into());
        }
        if loaders.iter().filter(|l| l["primary"].as_bool().unwrap_or(false)).count() > 1 {
            return Err("в manifest.json несколько основных загрузчиков".into());
        }
        if loaders.iter().any(|l| l["id"].as_str().map(|id| id.trim().is_empty()).unwrap_or(true)) {
            return Err("в manifest.json некорректный загрузчик".into());
        }
    } else if !manifest["minecraft"]["modLoaders"].is_null() {
        return Err("в manifest.json некорректный список загрузчиков".into());
    }
    let loader_id = manifest["minecraft"]["modLoaders"]
        .as_array()
        .and_then(|a| a.iter().find(|l| l["primary"].as_bool().unwrap_or(false)).or_else(|| a.first()))
        .and_then(|l| l["id"].as_str())
        .unwrap_or("")
        .to_string();
    let (loader, loader_version) = if let Some(v) = loader_id.strip_prefix("fabric-") {
        ("fabric", v.to_string())
    } else if let Some(v) = loader_id.strip_prefix("neoforge-") {
        ("neoforge", v.to_string())
    } else if let Some(v) = loader_id.strip_prefix("forge-") {
        ("forge", if v.starts_with(&mc) { v.to_string() } else { format!("{mc}-{v}") })
    } else if loader_id.starts_with("quilt-") {
        return Err("модпаки на Quilt пока не поддерживаются".into());
    } else if loader_id.trim().is_empty() {
        ("vanilla", String::new())
    } else {
        return Err(format!("неподдерживаемый загрузчик модпака: {loader_id}"));
    };
    if (loader != "vanilla" && loader_version.is_empty())
        || loader_version.len() > 80
        || loader_version.contains("..")
        || !loader_version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
    {
        return Err("в manifest.json некорректная версия загрузчика".into());
    }
    let name = manifest["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(title);
    // Полностью проверяем manifest до создания инстанса: битый обязательный
    // файл не должен молча превращаться в частично установленный модпак.
    let files_array = manifest["files"].as_array().ok_or("в manifest.json нет списка файлов")?;
    if files_array.len() > 5000 {
        return Err("в manifest.json слишком много файлов".into());
    }
    let mut manifest_files: Vec<(i64, i64)> = Vec::new();
    let mut seen_files = HashSet::new();
    let mut seen_projects: HashMap<i64, i64> = HashMap::new();
    for file in files_array {
        if !file["required"].as_bool().unwrap_or(true) {
            continue;
        }
        let project_id = file["projectID"]
            .as_i64()
            .filter(|id| *id > 0)
            .ok_or("в manifest.json некорректный projectID обязательного файла")?;
        let file_id = file["fileID"]
            .as_i64()
            .filter(|id| *id > 0)
            .ok_or("в manifest.json некорректный fileID обязательного файла")?;
        if let Some(existing) = seen_projects.insert(project_id, file_id) {
            if existing != file_id {
                return Err(format!("в manifest.json проект {project_id} указан с разными файлами"));
            }
            continue;
        }
        if seen_files.insert((project_id, file_id)) {
            manifest_files.push((project_id, file_id));
        }
    }
    let overrides = manifest["overrides"].as_str().unwrap_or("overrides").trim().trim_matches('/');
    if overrides.is_empty() {
        return Err("в manifest.json некорректная папка overrides".into());
    }
    let overrides_rel = modrinth::safe_relative(overrides)?;
    let overrides_first = overrides_rel
        .components()
        .next()
        .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(
        overrides_first.as_str(),
        ".xdlauncher-tmp" | "mods" | "config" | "resourcepacks" | "shaderpacks" | "saves" | "logs" | "crash-reports" | "screenshots" | "instance.json" | ".xdlauncher-projects.json"
    ) {
        return Err("в manifest.json некорректная папка overrides".into());
    }
    let overrides_prefix = format!("{}/", overrides_rel.to_string_lossy().replace('\\', "/"));
    let instance = instances::create_instance(name, &mc, loader, &loader_version, "Модпаки", icon, &format!("CurseForge: {title}"))?;
    let _operation = instances::try_begin_instance_operation(&instance.id)?;
    let result = async {
        let game = instances::ensure_dirs(&instance.id)?;
        let files = manifest_files;
        let total = files.len() as i64;
        let mut done = 0i64;
        let mut errors: Vec<String> = Vec::new();
        let mut stream = futures_util::stream::iter(files.into_iter().map(|(project_id, file_id)| {
            let game = game.clone();
            async move {
                let (filename, folder, url, declared_size) = cf_resolve_file(project_id, file_id).await?;
                let project_type = match folder.as_str() {
                    "resourcepacks" => "resourcepack",
                    "shaderpacks" => "shader",
                    _ => "mod",
                };
                let filename = normalize_external_filename(&filename, project_type)?;
                let max_bytes = external_max_bytes(project_type);
                if declared_size > max_bytes {
                    return Err(format!("файл {filename} слишком большой"));
                }
                let dir = game.join(&folder);
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let staged = modrinth::staging_path(&game, &filename);
                let hs = headers(&[("Referer", "https://www.curseforge.com/minecraft")]);
                let result = async {
                    let info = modrinth::download_https_limited(&url, &staged, max_bytes, &hs).await?;
                    modrinth::validate_zip_archive(&staged, project_type)?;
                    let dest = dir.join(&filename);
                    std::fs::hard_link(&staged, &dest)
                        .map_err(|e| format!("файл {filename} уже существует или не может быть установлен: {e}"))?;
                    Ok::<u64, String>(info.size)
                }
                .await;
                let _ = std::fs::remove_file(&staged);
                result
            }
        }))
        .buffer_unordered(6);
        let mut total_bytes = 0u64;
        while let Some(r) = stream.next().await {
            done += 1;
            match r {
                Ok(size) => total_bytes = total_bytes.saturating_add(size),
                Err(e) => errors.push(e),
            }
            modrinth::progress(app, done, total, &format!("Файлы модпака: {done}/{total}"));
            if total_bytes > instances::MAX_ZIP_TOTAL_BYTES {
                return Err("модпак после установки слишком большой".into());
            }
        }
        if !errors.is_empty() {
            let shown = errors.iter().take(3).cloned().collect::<Vec<_>>().join("; ");
            return Err(format!(
                "не удалось скачать {} из {total} обязательных файлов модпака: {shown}",
                errors.len()
            ));
        }
        extract_zip_prefix(pack_path, &overrides_prefix, &game, true)?;
        Ok::<(), String>(())
    }
    .await;
    match result {
        Ok(()) => {
            modrinth::progress(app, -1, -1, "готов");
            Ok(instance)
        }
        Err(e) => {
            let _ = instances::delete_instance_force(&instance.id);
            modrinth::progress(app, -1, -1, "ошибка установки модпака");
            Err(e)
        }
    }
}

async fn install_plain_zip_pack(
    app: Option<&AppHandle>,
    pack_path: &Path,
    version: &ModrinthVersion,
    title: &str,
    icon: &str,
    source: &str,
) -> Result<instances::Instance, String> {
    let names = zip_entry_names(pack_path)?;
    let lower_names: Vec<String> = names.iter().map(|n| n.to_ascii_lowercase()).collect();
    let prefix = if lower_names.iter().any(|n| n.starts_with(".minecraft/")) {
        ".minecraft/"
    } else if lower_names.iter().any(|n| n.starts_with("overrides/")) {
        "overrides/"
    } else if lower_names.iter().any(|n| {
        n.starts_with("mods/")
            || n.starts_with("config/")
            || n.starts_with("resourcepacks/")
            || n.starts_with("shaderpacks/")
            || n.starts_with("saves/")
    }) {
        ""
    } else {
        return Err("архив модпака не похож на сборку Minecraft (нет mods/config/overrides)".into());
    };
    let mc = version.game_versions.first().cloned().unwrap_or_default();
    if mc.is_empty() {
        return Err("у сборки не указана версия Minecraft".into());
    }
    instances::validate_mc_version(&mc)?;
    let mut loaders: Vec<String> = version.loaders.iter().map(|l| l.trim().to_ascii_lowercase()).filter(|l| !l.is_empty()).collect();
    loaders.sort();
    loaders.dedup();
    if loaders.len() > 1 {
        return Err("у сборки указано несколько загрузчиков".into());
    }
    let loader = match loaders.first().map(String::as_str) {
        None | Some("vanilla") => "vanilla",
        Some("fabric") => "fabric",
        Some("forge") => "forge",
        Some("neoforge") => "neoforge",
        Some("quilt") => return Err("модпаки на Quilt пока не поддерживаются".into()),
        Some(other) => return Err(format!("неподдерживаемый загрузчик сборки: {other}")),
    };
    let instance = instances::create_instance(title, &mc, loader, "", "Модпаки", icon, &format!("{}: {title}", source_name(source)))?;
    let _operation = instances::try_begin_instance_operation(&instance.id)?;
    let result = (|| -> Result<(), String> {
        let game = instances::ensure_dirs(&instance.id)?;
        modrinth::progress(app, -1, -1, &format!("Распаковываю сборку {title}"));
        let extracted = extract_zip_prefix(pack_path, prefix, &game, false)?;
        if extracted == 0 {
            return Err("в архиве модпака нет файлов сборки".into());
        }
        Ok(())
    })();
    match result {
        Ok(()) => {
            modrinth::progress(app, -1, -1, "готов");
            Ok(instance)
        }
        Err(e) => {
            let _ = instances::delete_instance_force(&instance.id);
            Err(e)
        }
    }
}

pub async fn install_modpack(
    app: Option<&AppHandle>,
    source: &str,
    project_id: &str,
    version: &ModrinthVersion,
    title: &str,
    icon: &str,
) -> Result<instances::Instance, String> {
    check_source(source)?;
    if source == "ruminecraft" {
        return Err("на RuMinecraft нет раздела модпаков".into());
    }
    let (trusted_version, trusted_title, trusted_icon) =
        trusted_external_version(source, "modpack", project_id, version).await?;
    let version = &trusted_version;
    let title: &str = &trusted_title;
    let icon: &str = if trusted_icon.is_empty() { icon } else { &trusted_icon };
    let file = version.files.iter().find(|f| f.primary).or_else(|| version.files.first()).ok_or("у версии нет файлов")?;
    if safe_catalog_url("", &file.url).is_none() {
        return Err("каталог вернул небезопасную ссылку скачивания".into());
    }
    let max_bytes = external_max_bytes("modpack");
    if file.size > 0 && file.size as u64 > max_bytes {
        return Err("модпак слишком большой".into());
    }
    let tmp_dir = std::env::temp_dir().join(format!("xdlauncher-external-pack-{}", instances::unique_suffix()));
    std::fs::create_dir(&tmp_dir).map_err(|e| e.to_string())?;
    let extension = if file.filename.to_ascii_lowercase().ends_with(".mrpack") { "mrpack" } else { "zip" };
    let pack_path: PathBuf = tmp_dir.join(format!("pack-{}.{}", instances::unique_suffix(), extension));
    modrinth::progress(app, -1, -1, &format!("Скачиваю модпак {title}"));
    let downloaded = download_external(source, project_id, &file.url, &pack_path, max_bytes, file.size.max(0) as u64).await;
    let result = match downloaded {
        Ok(_) => match zip_entry_names(&pack_path) {
            Ok(names) => {
                if names.iter().any(|n| n == "modrinth.index.json") {
                    modrinth::install_modpack_from_path(app, &pack_path, Some(title), Some(&version.version_number), None, icon).await
                } else if names.iter().any(|n| n == "manifest.json") {
                    install_cf_manifest_pack(app, &pack_path, title, icon).await
                } else {
                    install_plain_zip_pack(app, &pack_path, version, title, icon, source).await
                }
            }
            Err(e) => Err(format!("{} отдал некорректный архив модпака: {e}", source_name(source))),
        },
        Err(e) => Err(e),
    };
    let _ = std::fs::remove_file(&pack_path);
    let _ = std::fs::remove_dir_all(&tmp_dir);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mi_rate_limit_helpers() {
        assert!(is_blocked_error("https://minecraft-inside.ru/mods/: HTTP status client error (403 Forbidden)"));
        assert!(is_blocked_error("(429) too many requests"));
        assert!(is_blocked_error("сайт показал проверку Cloudflare"));
        assert!(!is_blocked_error("(404 Not Found)"));
        assert_eq!(mi_cache_key("https://minecraft-inside.ru/mods/"), mi_cache_key("https://minecraft-inside.ru/mods/"));
        assert_ne!(mi_cache_key("https://minecraft-inside.ru/mods/"), mi_cache_key("https://minecraft-inside.ru/shaders/"));
    }

    #[test]
    fn parses_mi_card_and_download_row() {
        let html = r#"<div class="box box_grass post "><div class="box__heading"><h2 class="box__title"><a href="/mods/137408-sodium.html">Sodium [26.2] [1.21.11]</a></h2></div><div class="box__body"><div><a href="/mods/137408-sodium.html" class="post__cover"><img src="/uploads/files/x.png"></a><br/>Описание мода.</div><div class="info info_short"><div class="info__item post__category"><i class="icon icon_fabric" title="fabric"></i></div><div class="info__item post__time">20 июля 2020, 13:37</div><div class="info__item post__views" title="Просмотров: 7 036 831">7м</div><div class="info__item post__comments" title="Комментариев">268</div></div></div></div>"#;
        let cards = mi_parse_cards(html, "mod");
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0]["name"], "Sodium");
        assert_eq!(cards[0]["downloads"], 7036831);
        assert_eq!(cards[0]["date_modified"], "2020-07-20T00:00:00Z");

        let row = r#"<tr class="dl__row"><td class="dl__info" ><a href="https://minecraft-inside.ru/download/569452/"><span class="dl__name">Для 26.3 <span class="dl__loader fabric">fabric</span></span><br><span class="dl__link" title="Скачиваний: 6 117">x</span></a></td><td class="dl__size">1,91 МБ</td><td class="dl__date">8 декабря 2026</td></tr>"#;
        let downloads = mi_parse_downloads(row);
        assert_eq!(downloads.len(), 1);
        assert_eq!(downloads[0].id, "569452");
        assert_eq!(downloads[0].game_versions, vec!["26.3"]);
        assert_eq!(downloads[0].loaders, vec!["fabric"]);
        assert!(downloads[0].size > 1_900_000);
    }

    #[test]
    fn parses_ru_card_and_title() {
        let (title, versions, kind) = ru_clean_title("Мод Create Radars для Майнкрафт 1.20.1");
        assert_eq!(title, "Create Radars");
        assert_eq!(versions, vec!["1.20.1"]);
        assert_eq!(kind, "mod");
        let html = r#"<article><a class="news-item border-radius" href="https://ruminecraft.ru/2434-create-radars.html" title="Мод Create Radars для Майнкрафт 1.20.1" data-id="2434"><div class="news-image"><img data-src="/uploads/posts/x.webp"></div><div class="news-item-info"><h2>Мод Create Radars</h2><p>Описание.</p><span>31-07-2025, 17:14</span><span class="icon views"></span><span style="padding-left: 0">172</span></div></a></article>"#;
        let cards = ru_parse_cards(html, "mod");
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0]["project_id"], "ruminecraft:2434-create-radars");
        assert_eq!(cards[0]["downloads"], 172);
    }

    #[test]
    fn cf_file_url_uses_edge_cdn() {
        let f = json!({ "id": 10150780, "name": "sodium-neoforge-0.9.4-mc26.4.jar", "display": "Sodium", "type": "release", "version": "26.4", "filesize": 10, "versions": ["Client", "NeoForge", "26.4"], "downloads": 1, "uploaded_at": "2026-12-08T00:00:00Z" });
        let v = cf_file_version("curseforge:mc-mods/sodium", &f).unwrap();
        assert_eq!(v.files[0].url, "https://edge.forgecdn.net/files/10150/780/sodium-neoforge-0.9.4-mc26.4.jar");
        assert_eq!(v.loaders, vec!["neoforge"]);
        assert_eq!(v.game_versions, vec!["26.4"]);
    }

    #[test]
    fn external_catalog_helpers_are_strict() {
        assert_eq!(attr("<addon-repo data-id=\"7\" id=\"42\">", "id"), "42");
        let cleaned = clean_body_html(
            "https://example.com",
            "<p onclick=\"x\">Hi<script>alert(1)</script><a href=\"javascript:alert(1)\">bad</a><img src=\"/a.png\" onerror=\"x\"></p>",
        );
        assert!(!cleaned.contains("script"));
        assert!(!cleaned.contains("onclick"));
        assert!(!cleaned.contains("onerror"));
        assert!(!cleaned.contains("javascript:"));
        assert!(cleaned.contains("https://example.com/a.png"));
        assert!(safe_catalog_url("", "javascript:alert(1)").is_none());
        assert!(safe_catalog_url("", "https://user@example.com/file.zip").is_none());
        assert_eq!(safe_catalog_url("https://example.com", "/a.png").as_deref(), Some("https://example.com/a.png"));
        assert_eq!(normalize_external_filename("Mod.ZIP", "mod").unwrap(), "Mod.jar");
        assert_eq!(normalize_external_filename("Pack.JAR", "resourcepack").unwrap(), "Pack.zip");
        assert_eq!(normalize_external_filename("mod-1.20.1", "mod").unwrap(), "mod-1.20.1.jar");
        assert!(normalize_external_filename("file.rar", "mod").is_err());
        assert!(normalize_external_filename("CON.jar", "mod").is_err());
        assert!(validate_project_locator("minecraft-inside", "resourcepack", "minecraft-inside:mods/123-test").is_err());
        assert!(validate_project_locator("curseforge", "shader", "curseforge:mc-mods/sodium").is_err());
        assert!(validate_project_locator("ruminecraft", "modpack", "ruminecraft:123-test").is_err());
        let hit = json!({ "project_id": "x", "versions": ["1.20.1"], "categories": ["fabric"] });
        assert!(hit_matches_filters(&hit, "mod", "1.20.1", "fabric"));
        assert!(!hit_matches_filters(&hit, "mod", "1.20.1", "forge"));
        let page = page_slice(
            vec![json!({ "project_id": "a" }), json!({ "project_id": "b" }), json!({ "project_id": "c" })],
            2,
            2,
            3,
        );
        assert_eq!(page["hits"].as_array().unwrap().len(), 1);
        assert_eq!(page["total_hits"], 3);
    }

    #[test]
    fn external_pack_paths_are_strict() {
        assert!(pack_path_forbidden(Path::new("instance.json")));
        assert!(pack_path_forbidden(Path::new(".xdlauncher-projects.json")));
        assert!(pack_path_forbidden(Path::new("servers.dat")));
        assert!(pack_path_forbidden(Path::new("run.bat")));
        assert!(pack_path_forbidden(Path::new(".xdlauncher-tmp/file.jar")));
        assert!(!pack_path_forbidden(Path::new("config/example.toml")));
        assert!(!pack_path_forbidden(Path::new("mods/example.jar")));

        use std::io::Write;
        let base = std::env::temp_dir().join(format!("xdpack-test-{}", instances::unique_suffix()));
        std::fs::create_dir_all(base.join("game")).unwrap();
        let archive = base.join("pack.zip");
        {
            let file = std::fs::File::create(&archive).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file("overrides/config/example.toml", options).unwrap();
            zip.write_all(b"a").unwrap();
            zip.start_file("overrides/config/EXAMPLE.toml", options).unwrap();
            zip.write_all(b"b").unwrap();
            zip.finish().unwrap();
        }
        assert!(extract_zip_prefix(&archive, "overrides/", &base.join("game"), true).is_err());
        assert!(!base.join("game/config/example.toml").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn map_categories_are_supported() {
        assert_eq!(mi_category("map"), ("maps", "4"));
        assert_eq!(mi_type_of_path("maps/123-test-map"), "map");
        assert!(mi_path("minecraft-inside:maps/123-test-map").is_ok());
        assert_eq!(ru_category("map"), Some("maps"));
        assert_eq!(cf_category("map"), "worlds");
        assert!(cf_locator("curseforge:worlds/doze-off").is_ok());
        let (_, _, kind) = ru_clean_title("Карта Doze Off для Майнкрафт 1.20.2");
        assert_eq!(kind, "map");
    }

    #[test]
    fn extracts_map_archive_without_overwriting() {
        use std::io::Write;
        let base = std::env::temp_dir().join(format!("xdmap-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let saves = base.join("saves");
        std::fs::create_dir_all(saves.join("Fantasy World")).unwrap();
        std::fs::write(saves.join("Fantasy World").join("marker.txt"), "keep").unwrap();

        let archive = base.join("map.zip");
        {
            let file = std::fs::File::create(&archive).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file("saves/Fantasy World/level.dat", options).unwrap();
            zip.write_all(b"level").unwrap();
            zip.start_file("saves/Fantasy World/region/r.0.0.mca", options).unwrap();
            zip.write_all(b"region").unwrap();
            zip.start_file("../evil.txt", options).unwrap();
            zip.write_all(b"evil").unwrap();
            zip.finish().unwrap();
        }
        let worlds = extract_map_archive(&archive, &saves, "Fantasy World").unwrap();
        assert_eq!(worlds, vec!["Fantasy World (2)".to_string()]);
        assert!(saves.join("Fantasy World (2)").join("level.dat").is_file());
        assert!(saves.join("Fantasy World").join("marker.txt").is_file());
        assert!(!base.join("evil.txt").exists());

        let root_archive = base.join("root-map.zip");
        {
            let file = std::fs::File::create(&root_archive).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file("level.dat", options).unwrap();
            zip.write_all(b"level").unwrap();
            zip.finish().unwrap();
        }
        let worlds = extract_map_archive(&root_archive, &saves, "Root Map").unwrap();
        assert_eq!(worlds, vec!["Root Map".to_string()]);
        assert!(saves.join("Root Map").join("level.dat").is_file());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Живой тест карт: `cargo test maps_live -- --ignored --nocapture`.
    /// Minecraft Inside может быть под ограничением — тогда его каталог пропускается,
    /// а установка карты RuMinecraft и файлы CurseForge проверяются в любом случае.
    #[tokio::test]
    #[ignore]
    async fn maps_live() {
        let inst = instances::create_instance("zz-maps-test", "1.20.2", "vanilla", "", "", "grass-block", "").unwrap();
        let id = inst.id.clone();
        let result = async {
            let r = browse("ruminecraft", "map", "Doze Off", 1, 20, "relevance", "", "").await?;
            if r["hits"].as_array().map(|a| a.is_empty()).unwrap_or(true) {
                return Err("RuMinecraft: поиск карт Doze Off пуст".into());
            }
            let map_id = "ruminecraft:1480-doze-off";
            let vs = versions("ruminecraft", "map", map_id, &[], &[]).await?;
            let v = vs
                .iter()
                .find(|v| v.game_versions.iter().any(|g| g == "1.20.2"))
                .cloned()
                .or_else(|| vs.first().cloned())
                .ok_or_else(|| "RuMinecraft: у карты Doze Off нет файлов".to_string())?;
            println!("Ru map Doze Off: {} -> {}", v.name, v.files[0].url);
            install_version(None, "ruminecraft", "map", map_id, &v, "Doze Off", &id, None).await?;
            let idx = modrinth::installed(&id)?;
            let entry = idx.get(map_id).ok_or_else(|| "RuMinecraft: карта не попала в индекс установленного".to_string())?;
            let level = instances::ensure_dirs(&id)?.join("saves").join(&entry.filename).join("level.dat");
            println!("Ru map installed world: {}", entry.filename);
            if !level.is_file() {
                return Err(format!("RuMinecraft: после установки карты нет {}", level.display()));
            }

            let vs = versions("curseforge", "map", "curseforge:worlds/doze-off", &[], &[]).await?;
            if vs.is_empty() || !vs[0].files[0].filename.to_lowercase().ends_with(".zip") {
                return Err("CurseForge: у карты Doze Off нет zip-файла".into());
            }
            println!("CF map Doze Off: {} версий", vs.len());

            match browse("minecraft-inside", "map", "", 1, 20, "relevance", "", "").await {
                Ok(r) if !r["hits"].as_array().map(|a| a.is_empty()).unwrap_or(true) => {
                    println!("MI maps: {} карточек", r["hits"].as_array().map(|a| a.len()).unwrap_or(0));
                }
                Ok(_) => return Err("Minecraft Inside: каталог карт пуст".into()),
                Err(e) => println!("MI maps skipped: {e}"),
            }
            Ok::<_, String>(())
        }
        .await;
        let _ = instances::delete_instance(&id);
        result.unwrap();
    }

    /// Живой тест трёх внешних каталогов: `cargo test sources_live -- --ignored --nocapture`.
    /// Создаёт временный инстанс, ставит в него файлы из каждого источника и удаляет инстанс.
    #[tokio::test]
    #[ignore]
    async fn sources_live() {
        let inst = instances::create_instance("zz-sources-test", "1.21.11", "fabric", "", "", "grass-block", "").unwrap();
        let id = inst.id.clone();
        let result = async {
            let loaders = vec!["fabric".to_string()];
            let game = vec!["1.21.11".to_string()];
            let find_hit = |r: &Value, name: &str| -> Result<String, String> {
                r["hits"]
                    .as_array()
                    .and_then(|hits| hits.iter().find(|h| h["name"].as_str().unwrap_or("").eq_ignore_ascii_case(name)))
                    .and_then(|h| h["project_id"].as_str())
                    .map(String::from)
                    .ok_or_else(|| format!("не нашёл {name} в выдаче: {}", r["hits"]))
            };

            // Minecraft Inside: поиск, страница, версии и установка мода.
            let r = browse("minecraft-inside", "mod", "Sodium", 1, 20, "relevance", "1.21.11", "fabric").await?;
            let project_id = find_hit(&r, "Sodium")?;
            let p = project("minecraft-inside", "mod", &project_id).await?;
            assert_eq!(p["project"]["title"], "Sodium");
            let vs = versions("minecraft-inside", "mod", &project_id, &loaders, &game).await?;
            let v = vs.first().cloned().ok_or_else(|| "Minecraft Inside: нет Sodium для fabric 1.21.11".to_string())?;
            println!("MI Sodium: {} -> {}", v.name, v.files[0].url);
            install_version(None, "minecraft-inside", "mod", &project_id, &v, "Sodium", &id, None).await?;

            // Minecraft Inside: ресурспак ставится в resourcepacks.
            let rp_id = "minecraft-inside:resource-packs/189404-classic-faithful-32x";
            let vs = versions("minecraft-inside", "resourcepack", rp_id, &[], &game).await?;
            let v = vs.first().cloned().ok_or_else(|| "Minecraft Inside: нет Faithful для 1.21.11".to_string())?;
            println!("MI Faithful: {} -> {}", v.name, v.files[0].url);
            install_version(None, "minecraft-inside", "resourcepack", rp_id, &v, "Classic Faithful 32x", &id, None).await?;

            // Minecraft Inside: датапаки и модпаки видны в каталоге.
            let r = browse("minecraft-inside", "datapack", "Terralith", 1, 20, "relevance", "", "").await?;
            if r["hits"].as_array().map(|a| a.is_empty()).unwrap_or(true) {
                return Err("Minecraft Inside: поиск датапаков пуст".into());
            }
            let r = browse("minecraft-inside", "modpack", "", 1, 20, "relevance", "", "").await?;
            if r["hits"].as_array().map(|a| a.is_empty()).unwrap_or(true) {
                return Err("Minecraft Inside: каталог модпаков пуст".into());
            }
            let r = browse("minecraft-inside", "map", "", 1, 20, "relevance", "", "").await?;
            if r["hits"].as_array().map(|a| a.is_empty()).unwrap_or(true) {
                return Err("Minecraft Inside: каталог карт пуст".into());
            }

            // RuMinecraft: поиск работает, а известный проект ставится через addon-repo/CurseForge.
            let r = browse("ruminecraft", "mod", "Create", 1, 20, "relevance", "", "").await?;
            if r["hits"].as_array().map(|a| a.is_empty()).unwrap_or(true) {
                return Err("RuMinecraft: поиск Create пуст".into());
            }
            let project_id = "ruminecraft:2431-wooden-hopper";
            let p = project("ruminecraft", "mod", project_id).await?;
            println!("RuMinecraft project: {}", p["project"]["title"]);
            let vs = versions("ruminecraft", "mod", project_id, &loaders, &game).await?;
            let v = vs.first().cloned().ok_or_else(|| "RuMinecraft: нет Wooden Hopper для fabric 1.21.11".to_string())?;
            println!("Ru Wooden Hopper: {} -> {}", v.name, v.files[0].url);
            install_version(None, "ruminecraft", "mod", project_id, &v, "Wooden Hopper", &id, None).await?;

            // RuMinecraft: карта ставится миром в saves, а не zip-файлом.
            let r = browse("ruminecraft", "map", "Doze Off", 1, 20, "relevance", "", "").await?;
            if r["hits"].as_array().map(|a| a.is_empty()).unwrap_or(true) {
                return Err("RuMinecraft: поиск карт Doze Off пуст".into());
            }
            let map_id = "ruminecraft:1480-doze-off";
            let vs = versions("ruminecraft", "map", map_id, &[], &[]).await?;
            let v = vs.first().cloned().ok_or_else(|| "RuMinecraft: у карты Doze Off нет файлов".to_string())?;
            println!("Ru map Doze Off: {} -> {}", v.name, v.files[0].url);
            install_version(None, "ruminecraft", "map", map_id, &v, "Doze Off", &id, None).await?;
            let idx = modrinth::installed(&id)?;
            let entry = idx.get(map_id).ok_or_else(|| "RuMinecraft: карта не попала в индекс установленного".to_string())?;
            let level = instances::ensure_dirs(&id)?.join("saves").join(&entry.filename).join("level.dat");
            if !level.is_file() {
                return Err(format!("RuMinecraft: после установки карты нет {}", level.display()));
            }

            // CurseForge: поиск, страница, версии и установка мода.
            let r = browse("curseforge", "mod", "Sodium", 1, 20, "relevance", "1.21.11", "fabric").await?;
            let project_id = find_hit(&r, "Sodium")?;
            let p = project("curseforge", "mod", &project_id).await?;
            assert_eq!(p["project"]["title"], "Sodium");
            let vs = versions("curseforge", "mod", &project_id, &loaders, &game).await?;
            let v = vs.first().cloned().ok_or_else(|| "CurseForge: нет Sodium для fabric 1.21.11".to_string())?;
            println!("CF Sodium: {} -> {}", v.name, v.files[0].url);
            install_version(None, "curseforge", "mod", &project_id, &v, "Sodium", &id, None).await?;

            // CurseForge: шейдер ставится в shaderpacks, у модпаков есть файлы.
            let shader_id = "curseforge:shaders/complementary-reimagined";
            let vs = versions("curseforge", "shader", shader_id, &[], &game).await?;
            let v = vs.first().cloned().ok_or_else(|| "CurseForge: нет Complementary для 1.21.11".to_string())?;
            println!("CF Complementary: {} -> {}", v.name, v.files[0].url);
            install_version(None, "curseforge", "shader", shader_id, &v, "Complementary Reimagined", &id, None).await?;
            let r = browse("curseforge", "modpack", "", 1, 20, "relevance", "", "").await?;
            let pack_id = r["hits"][0]["project_id"].as_str().ok_or_else(|| "CurseForge: каталог модпаков пуст".to_string())?.to_string();
            let vs = versions("curseforge", "modpack", &pack_id, &[], &[]).await?;
            if vs.is_empty() {
                return Err(format!("CurseForge: у модпака {pack_id} нет файлов"));
            }
            println!("CF modpack {pack_id}: {} версий", vs.len());
            let vs = versions("curseforge", "map", "curseforge:worlds/doze-off", &[], &[]).await?;
            if vs.is_empty() || !vs[0].files[0].filename.to_lowercase().ends_with(".zip") {
                return Err("CurseForge: у карты Doze Off нет zip-файла".into());
            }

            let idx = modrinth::installed(&id)?;
            println!("installed index: {:?}", idx.values().map(|e| (&e.project_id, &e.folder, &e.filename)).collect::<Vec<_>>());
            if idx.len() < 6 {
                return Err(format!("в индексе только {} записей: {idx:?}", idx.len()));
            }
            Ok::<_, String>(())
        }
        .await;
        let _ = instances::delete_instance(&id);
        result.unwrap();
    }
}
