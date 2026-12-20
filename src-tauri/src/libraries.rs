//! Разбор Maven-координат, rules/os, загрузка библиотек и natives (порт Lib.cs).

use crate::constants::*;
use crate::net;
use crate::paths::{self, AppConfig};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Один безопасный компонент пути для id версии/профиля/индекса. Id из JSON
/// никогда не подставляются в путь без этой проверки.
pub(crate) fn valid_version_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 160
        && !id.contains("..")
        && !id.starts_with('.')
        && !id.ends_with('.')
        && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
}

pub(crate) fn validate_version_id(id: &str, what: &str) -> Result<(), String> {
    if valid_version_id(id) { Ok(()) } else { Err(format!("некорректный {what}: {id}")) }
}

pub fn maven_path_of(name: &str) -> String {
    let (name, ext) = match name.split_once('@') {
        Some((n, e)) => (n, e),
        None => (name, "jar"),
    };
    let parts: Vec<&str> = name.split(':').collect();
    if parts.len() < 3 { return String::new(); }
    let group = parts[0].replace('.', "/");
    let classifier = if parts.len() > 3 { format!("-{}", parts[3]) } else { String::new() };
    format!("{group}/{}/{}/{}-{}{classifier}.{ext}", parts[1], parts[2], parts[1], parts[2])
}

pub fn maven_default_base(name: &str) -> &'static str {
    if name.starts_with("net.fabricmc") { FABRIC_MAVEN }
    else if name.starts_with("net.minecraftforge") { FORGE_MAVEN_BASE }
    else if name.starts_with("net.neoforged") || name.starts_with("org.neoforged") { NEOFORGE_BASE }
    else { MAVEN_CENTRAL_BASE }
}

/// Имя ОС в терминах профилей Minecraft: windows / osx / linux.
pub fn current_os_name() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    }
}

fn generic_natives_key() -> &'static str {
    match current_os_name() {
        "windows" => "natives-windows",
        "osx" => "natives-osx",
        _ => "natives-linux",
    }
}

fn current_os_version() -> &'static str {
    static VERSION: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    VERSION.get_or_init(|| {
        if cfg!(target_os = "macos") {
            std::process::Command::new("sw_vers")
                .arg("-productVersion")
                .output()
                .ok()
                .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
                .unwrap_or_default()
        } else if cfg!(windows) {
            // Windows 10 и 11 обе сообщают версию ядра 10.0.x — именно её
            // и проверяют regex-ы в профилях Minecraft.
            "10.0".to_string()
        } else {
            String::new()
        }
    })
}

fn arch_matches(arch: &str) -> bool {
    match arch {
        "x86" | "i386" | "i686" | "x86_32" | "win32" => cfg!(target_arch = "x86"),
        "x86_64" | "x86-64" | "amd64" | "x64" => cfg!(target_arch = "x86_64"),
        "aarch64" | "arm64" => cfg!(target_arch = "aarch64"),
        _ => true,
    }
}

pub fn os_rule_matches(os: &Value) -> bool {
    let name = os.get("name").and_then(|v| v.as_str());
    let mut matched = name.is_none()
        || name == Some(current_os_name())
        || (current_os_name() == "osx" && name == Some("macos"));
    if matched {
        if let Some(arch) = os.get("arch").and_then(|v| v.as_str()) {
            matched = arch_matches(arch);
        }
    }
    if matched {
        if let Some(pattern) = os.get("version").and_then(|v| v.as_str()) {
            let version = current_os_version();
            matched = !version.is_empty()
                && regex::Regex::new(pattern).map(|re| re.is_match(version)).unwrap_or(false);
        }
    }
    matched
}

pub fn allowed_on_current_os(lib: &Value) -> bool {
    let Some(rules) = lib.get("rules").and_then(|v| v.as_array()) else { return true };
    let mut allowed = false;
    for rule in rules {
        let action = rule.get("action").and_then(|v| v.as_str()).unwrap_or("disallow");
        let matched = match rule.get("os") {
            None => true,
            Some(os) => os_rule_matches(os),
        };
        if matched { allowed = action == "allow"; }
    }
    allowed
}

/// Совместимость со старыми вызовами: теперь это проверка текущей ОС.
pub fn allowed_on_windows(lib: &Value) -> bool {
    allowed_on_current_os(lib)
}

fn natives_key() -> &'static str {
    match current_os_name() {
        "windows" => {
            if cfg!(target_arch = "aarch64") { "natives-windows-arm64" }
            else if cfg!(target_arch = "x86_64") { "natives-windows" }
            else { "natives-windows-32" }
        }
        "osx" => {
            if cfg!(target_arch = "aarch64") { "natives-osx-arm64" } else { "natives-osx" }
        }
        _ => {
            if cfg!(target_arch = "aarch64") { "natives-linux-arm64" }
            else if cfg!(target_arch = "x86_64") { "natives-linux" }
            else { "natives-linux-32" }
        }
    }
}

fn is_current_native_classifier(classifier: &str) -> bool {
    match current_os_name() {
        "windows" => {
            if cfg!(target_arch = "aarch64") {
                matches!(classifier, "natives-windows-arm64" | "natives-windows-aarch64")
            } else if cfg!(target_arch = "x86_64") {
                matches!(classifier, "natives-windows" | "natives-windows-x64" | "natives-windows-x86_64" | "natives-windows-x86-64" | "natives-windows-64" | "natives-windows-amd64")
            } else {
                matches!(classifier, "natives-windows-x86" | "natives-windows-32" | "natives-windows-win32" | "natives-windows-i386")
            }
        }
        "osx" => {
            if cfg!(target_arch = "aarch64") {
                matches!(classifier, "natives-osx-arm64" | "natives-osx-aarch64" | "natives-macos-arm64" | "natives-macos-aarch64")
            } else {
                matches!(classifier, "natives-osx" | "natives-osx-x64" | "natives-osx-x86_64" | "natives-macos" | "natives-macos-x64" | "natives-macos-x86_64")
            }
        }
        _ => {
            if cfg!(target_arch = "aarch64") {
                matches!(classifier, "natives-linux-arm64" | "natives-linux-aarch64")
            } else if cfg!(target_arch = "x86_64") {
                matches!(classifier, "natives-linux" | "natives-linux-x64" | "natives-linux-x86_64" | "natives-linux-x86-64" | "natives-linux-amd64")
            } else {
                matches!(classifier, "natives-linux-x86" | "natives-linux-32" | "natives-linux-i386")
            }
        }
    }
}

pub fn resolve_artifact(lib: &Value) -> (Option<&Value>, bool) {
    if let Some(name) = lib.get("name").and_then(|n| n.as_str()) {
        let parts: Vec<&str> = name.split(':').collect();
        if parts.len() > 3 {
            let classifier = parts[3].split('@').next().unwrap_or("");
            if classifier.starts_with("natives-") {
                if !is_current_native_classifier(classifier) { return (None, true); }
                return (Some(lib.get("downloads").and_then(|d| d.get("artifact")).unwrap_or(lib)), true);
            }
        }
    }
    if let Some(classifiers) = lib.get("classifiers").filter(|c| c.is_object()) {
        if let Some(c) = classifiers.get(natives_key()).or_else(|| classifiers.get(generic_natives_key())) {
            return (Some(c), true);
        }
        return (lib.get("downloads").and_then(|d| d.get("artifact")), false);
    }
    if let Some(natives) = lib.get("natives").filter(|n| n.is_object()) {
        let n = natives.get(current_os_name())
            .or_else(|| if current_os_name() == "osx" { natives.get("macos") } else { None })
            .and_then(|v| v.as_str());
        let dl = lib.get("downloads");
        let c = dl.and_then(|d| d.get("classifiers")).and_then(|cl| cl.get(n.unwrap_or_else(|| generic_natives_key())));
        if let Some(c) = c { return (Some(c), true); }
        return (dl.and_then(|d| d.get("artifact")), false);
    }
    if let Some(a) = lib.get("downloads").and_then(|d| d.get("artifact")) { return (Some(a), false); }
    if lib.get("name").is_some() { return (Some(lib), false); }
    (None, false)
}

pub fn resolve_artifacts(lib: &Value) -> Vec<(&Value, bool)> {
    let (artifact, is_natives) = resolve_artifact(lib);
    let modern_native = lib.get("name").and_then(|n| n.as_str()).map(|name| {
        let parts: Vec<&str> = name.split(':').collect();
        parts.len() > 3 && parts[3].split('@').next().unwrap_or("").starts_with("natives-")
    }).unwrap_or(false);
    let mut result = Vec::new();
    if is_natives && !modern_native {
        if let Some(main) = lib.get("downloads").and_then(|d| d.get("artifact")) {
            result.push((main, false));
        } else if lib.get("name").is_some() && (lib.get("path").is_some() || lib.get("url").is_some()) {
            result.push((lib, false));
        }
    }
    if let Some(artifact) = artifact {
        if !result.iter().any(|(a, _)| std::ptr::eq(*a, artifact)) { result.push((artifact, is_natives)); }
    }
    result
}

fn safe_relative_path(rel: &str) -> Option<String> {
    let rel = rel.replace('\\', "/");
    if rel.is_empty() || rel.starts_with('/') || rel.chars().any(|c| c.is_control())
        || rel.split('/').any(|p| p.is_empty() || p == "." || p == ".." || p.contains(':'))
    { return None; }
    Some(rel)
}

pub fn artifact_path(artifact: &Value, lib_name: Option<&str>) -> Option<String> {
    let rel = artifact.get("path").and_then(|v| v.as_str()).map(String::from)
        .or_else(|| lib_name.map(maven_path_of).filter(|p| !p.is_empty()))?;
    safe_relative_path(&rel)
}

/// URL из downloads.artifact — ссылка на файл. URL на самой библиотеке
/// (у неё есть name, формат Fabric/Forge) — база Maven-репозитория.
pub fn candidate_urls(cfg: &AppConfig, artifact: &Value, lib_name: Option<&str>) -> Vec<String> {
    fn push_url(urls: &mut Vec<String>, url: String) {
        // Исполняемые JAR и natives скачиваются только по HTTPS.
        if url.starts_with("https://") && !urls.contains(&url) { urls.push(url); }
    }
    let rel = artifact_path(artifact, lib_name);
    let explicit = artifact.get("url").and_then(|v| v.as_str()).filter(|u| !u.is_empty()).map(|u| {
        match &rel {
            Some(rel) if artifact.get("name").is_some() && !u.ends_with(rel.rsplit('/').next().unwrap_or(rel)) => {
                format!("{}/{rel}", u.trim_end_matches('/'))
            }
            _ => u.to_string(),
        }
    });
    let has_explicit = explicit.is_some();
    let mut urls = Vec::new();
    // Зеркало может подменить файл с тем же относительным путём, поэтому
    // без проверяемого хэша сторонняя библиотека идёт только с явного
    // HTTPS-адреса. Mojang-библиотеки с хэшем через зеркало работают.
    if net::is_ru(cfg) && expected_hash(artifact).map(valid_hash_value).unwrap_or(false) {
        if let Some(rel) = &rel { push_url(&mut urls, format!("{}{}", net::library_base(cfg), rel)); }
    }
    if let Some(url) = explicit { push_url(&mut urls, url); }
    if let Some(rel) = &rel {
        let known_group = lib_name.map(|name| {
            name.starts_with("net.fabricmc") || name.starts_with("net.minecraftforge")
                || name.starts_with("net.neoforged") || name.starts_with("org.neoforged")
        }).unwrap_or(false);
        if known_group {
            if let Some(name) = lib_name { push_url(&mut urls, format!("{}{}", maven_default_base(name), rel)); }
        }
        // Без хэша fallback на чужой репозиторий мог бы подменить артефакт
        // файлом с тем же относительным путём.
        if !has_explicit || expected_hash(artifact).is_some() {
            push_url(&mut urls, format!("{MOJANG_LIB_BASE}{rel}"));
            push_url(&mut urls, format!("{MAVEN_CENTRAL_BASE}{rel}"));
        }
    }
    urls
}

pub fn is_valid_zip_file(path: &Path) -> bool {
    std::fs::File::open(path).ok()
        .and_then(|f| zip::ZipArchive::new(f).ok())
        .map(|z| !z.is_empty())
        .unwrap_or(false)
}

fn valid_hash_value(hash: &str) -> bool {
    let hash = hash.trim();
    (hash.len() == 40 || hash.len() == 64) && hash.chars().all(|c| c.is_ascii_hexdigit())
}

pub(crate) fn expected_hash(v: &Value) -> Option<&str> {
    v.get("sha1").and_then(|h| h.as_str())
        .or_else(|| v.get("sha256").and_then(|h| h.as_str()))
        .or_else(|| v.get("hash").and_then(|h| h.as_str()))
        .filter(|h| !h.trim().is_empty())
}

pub(crate) fn downloaded_file_valid_hash(dest: &Path, expected_size: Option<u64>, hash: Option<&str>) -> bool {
    let Ok(metadata) = std::fs::metadata(dest) else { return false };
    if !metadata.is_file() { return false; }
    match expected_size {
        Some(size) if metadata.len() != size => return false,
        None if metadata.len() == 0 => return false,
        _ => {}
    }
    let ext = dest.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if matches!(ext.as_str(), "jar" | "zip") && !is_valid_zip_file(dest) { return false; }
    hash.map(|h| net::file_hash_matches(dest, h)).unwrap_or(true)
}

pub(crate) fn artifact_file_valid(dest: &Path, artifact: &Value) -> bool {
    downloaded_file_valid_hash(dest, artifact.get("size").and_then(|s| s.as_u64()), expected_hash(artifact))
}

/// Скачивает во временный файл и заменяет destination только после проверки
/// размера, ZIP-структуры и заданного хэша.
pub(crate) async fn download_verified(url: &str, dest: &Path, timeout_sec: u64, size: Option<u64>, hash: Option<&str>) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err(format!("отказ скачивать исполняемый файл по небезопасной ссылке: {url}"));
    }
    let tmp = net::temp_path_for(dest);
    let result = async {
        net::download_limited(url, &tmp, timeout_sec, size).await?;
        // Временное имя не заканчивается на .jar, поэтому ZIP проверяем явно.
        let ext = dest.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        if matches!(ext.as_str(), "jar" | "zip") && !is_valid_zip_file(&tmp) {
            return Err(format!("скачанный {} не является целым ZIP/JAR", dest.display()));
        }
        if !downloaded_file_valid_hash(&tmp, size, hash) {
            return Err(format!("скачанный {} повреждён: размер или хэш не совпали", dest.display()));
        }
        net::replace_file(&tmp, dest)
    }.await;
    if result.is_err() { let _ = std::fs::remove_file(&tmp); }
    result
}

pub async fn download_lib(cfg: &AppConfig, artifact: &Value, name: Option<&str>, timeout_sec: u64) -> Result<String, String> {
    download_lib_inner(cfg, artifact, name, timeout_sec, false).await
}

async fn download_lib_inner(cfg: &AppConfig, artifact: &Value, name: Option<&str>, timeout_sec: u64, allow_missing_generated: bool) -> Result<String, String> {
    let rel = artifact_path(artifact, name).ok_or("нет пути для библиотеки")?;
    let dest = paths::libraries_dir().join(&rel);
    if dest.is_file() && artifact_file_valid(&dest, artifact) { return Ok(rel); }
    if artifact.get("url").and_then(|u| u.as_str()) == Some("") {
        // Generated-артефакт Forge/NeoForge: до processors его может не быть,
        // после них отсутствие — настоящая ошибка, а не молчаливый пропуск.
        return if allow_missing_generated { Ok(rel) } else {
            Err(format!("отсутствует сгенерированная установщиком библиотека {rel} — переустановите загрузчик"))
        };
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(timeout_sec.max(1));
    let urls = candidate_urls(cfg, artifact, name);
    if urls.is_empty() { return Err(format!("нет URL для библиотеки {rel}")); }
    let mut last_err = String::new();
    for u in urls {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() { last_err = "исчерпан общий срок скачивания".into(); break; }
        let attempt = remaining.as_secs().clamp(1, 180);
        match download_verified(&u, &dest, attempt, artifact.get("size").and_then(|s| s.as_u64()), expected_hash(artifact)).await {
            Ok(()) => return Ok(rel),
            Err(e) => last_err = e,
        }
    }
    Err(format!("не удалось скачать библиотеку {rel} ({last_err})"))
}

pub async fn download_version_libraries(cfg: &AppConfig, vjson: &Value, log: &crate::installers::Log) -> Result<(), String> {
    download_version_libraries_inner(cfg, vjson, log, false).await
}

pub(crate) async fn download_version_libraries_inner(cfg: &AppConfig, vjson: &Value, log: &crate::installers::Log, allow_missing_generated: bool) -> Result<(), String> {
    let Some(libs) = vjson.get("libraries").and_then(|v| v.as_array()) else { return Ok(()) };
    let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(8));
    let mut handles = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut errors = Vec::new();
    for lib in libs {
        if !allowed_on_windows(lib) { continue; }
        let name = lib.get("name").and_then(|v| v.as_str()).map(String::from);
        for (artifact, _) in resolve_artifacts(lib) {
            let Some(rel) = artifact_path(artifact, name.as_deref()) else {
                errors.push(format!("некорректный путь библиотеки {}", name.as_deref().unwrap_or("?")));
                continue;
            };
            if !seen.insert(rel) { continue; }
            let (cfg, sem, artifact, name) = (cfg.clone(), sem.clone(), artifact.clone(), name.clone());
            handles.push(tokio::spawn(async move {
                let _permit = sem.acquire().await.map_err(|e| e.to_string())?;
                download_lib_inner(&cfg, &artifact, name.as_deref(), 600, allow_missing_generated).await.map(|_| ())
            }));
        }
    }
    for handle in handles {
        match handle.await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => errors.push(e),
            Err(e) => errors.push(e.to_string()),
        }
    }
    if errors.is_empty() { Ok(()) } else {
        for error in &errors { log(format!("библиотека не скачалась: {error}")); }
        Err(format!("не удалось скачать {} библиотек: {}", errors.len(), errors[0]))
    }
}

pub(crate) fn profile_libraries_present(vjson: &Value) -> bool {
    let Some(libs) = vjson.get("libraries").and_then(|v| v.as_array()) else { return true };
    libs.iter().filter(|l| allowed_on_windows(l)).all(|lib| {
        let name = lib.get("name").and_then(|v| v.as_str());
        resolve_artifacts(lib).into_iter().all(|(artifact, _)| {
            artifact_path(artifact, name)
                .map(|rel| artifact_file_valid(&paths::libraries_dir().join(rel), artifact))
                .unwrap_or(false)
        })
    })
}

pub async fn ensure_launch_libraries(cfg: &AppConfig, launch_id: &str, log: &crate::installers::Log) -> Result<(), String> {
    let mut chain: Vec<(String, Value)> = Vec::new();
    let mut current = Some(launch_id.to_string());
    let mut visited = std::collections::HashSet::new();
    while let Some(id) = current {
        validate_version_id(&id, "id версии в цепочке inheritsFrom")?;
        if !visited.insert(id.clone()) { return Err(format!("цикл в цепочке версий Minecraft: {id}")); }
        let text = std::fs::read_to_string(paths::version_json_path(&id))
            .map_err(|e| format!("профиль версии {id} отсутствует или повреждён: {e}"))?;
        let profile: Value = serde_json::from_str(&text).map_err(|e| format!("профиль версии {id} повреждён: {e}"))?;
        if let Some(pid) = profile.get("id").and_then(|v| v.as_str()) {
            if pid != id { return Err(format!("профиль {id} содержит чужой id {pid} — переустановите версию")); }
        }
        current = profile.get("inheritsFrom").and_then(|v| v.as_str()).map(String::from);
        chain.push((id, profile));
    }
    for (_, profile) in chain.iter().rev() { download_version_libraries(cfg, profile, log).await?; }
    for (id, profile) in &chain {
        if let Some(client) = profile.get("downloads").and_then(|d| d.get("client")) {
            let url = client.get("url").and_then(|u| u.as_str()).unwrap_or("");
            if url.is_empty() { continue; }
            let dest = paths::version_jar_path(id);
            let (size, hash) = (client.get("size").and_then(|s| s.as_u64()), expected_hash(client));
            if !downloaded_file_valid_hash(&dest, size, hash) {
                log(format!("восстанавливаю jar версии {id}..."));
                // BMCLAPI /version/<id>/client знает только vanilla id.
                let url = if profile.get("inheritsFrom").is_none() { net::client_jar_url(cfg, id, url) } else { url.to_string() };
                download_verified(&url, &dest, 600, size, hash).await?;
            }
        }
    }
    let mut asset_indexes = std::collections::HashSet::new();
    for (_, profile) in chain.iter().rev() {
        if let Some(index_id) = profile.get("assetIndex").and_then(|i| i.get("id")).and_then(|i| i.as_str()) {
            if asset_indexes.insert(index_id.to_string()) { install_assets(cfg, profile, log).await?; }
        }
    }
    extract_natives(&chain[0].1, launch_id)
}

pub fn extract_natives(vjson: &Value, launch_id: &str) -> Result<(), String> {
    validate_version_id(launch_id, "id версии")?;
    let mut chain = vec![vjson.clone()];
    let mut visited = std::collections::HashSet::from([launch_id.to_string()]);
    let mut cur = vjson.get("inheritsFrom").and_then(|v| v.as_str()).map(String::from);
    while let Some(id) = cur {
        validate_version_id(&id, "id родительской версии")?;
        if !visited.insert(id.clone()) { return Err(format!("цикл в цепочке версий Minecraft: {id}")); }
        let text = std::fs::read_to_string(paths::version_json_path(&id))
            .map_err(|e| format!("родительская версия {id} не установлена: {e}"))?;
        let parent: Value = serde_json::from_str(&text).map_err(|e| format!("профиль версии {id} повреждён: {e}"))?;
        cur = parent.get("inheritsFrom").and_then(|v| v.as_str()).map(String::from);
        chain.push(parent);
    }
    let mut desired = BTreeMap::new();
    for v in chain.iter().rev() {
        let Some(libs) = v.get("libraries").and_then(|l| l.as_array()) else { continue };
        for lib in libs {
            if !allowed_on_windows(lib) { continue; }
            for (artifact, is_natives) in resolve_artifacts(lib) {
                if !is_natives { continue; }
                let rel = artifact_path(artifact, lib.get("name").and_then(|n| n.as_str()))
                    .ok_or("некорректный путь natives-библиотеки")?;
                let jar = paths::libraries_dir().join(&rel);
                if !jar.is_file() { return Err(format!("нет natives-библиотеки {rel} — переустановите версию")); }
                collect_jar_natives(&jar, &mut desired)?;
            }
        }
    }
    sync_natives(&paths::natives_dir(launch_id), &desired)
}

fn native_file_name(name: &str) -> Option<String> {
    if name.contains(':') || name.chars().any(|c| c.is_control()) { return None; }
    let normalized = name.replace('\\', "/");
    let mut parts = normalized.split('/');
    let file = parts.next_back()?;
    if file.is_empty() || file == "." || file == ".."
        || parts.any(|p| p.is_empty() || p == "." || p == "..")
    { return None; }
    Some(file.to_string())
}

fn wrong_native_arch(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let dirs = lower.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    let has = |needles: &[&str]| dirs.split('/').any(|s| needles.iter().any(|n| s == *n || s.contains(n)));
    if has(&["arm64", "aarch64"]) { return !cfg!(target_arch = "aarch64"); }
    if has(&["x86-64", "x86_64", "amd64", "x64"]) { return !cfg!(target_arch = "x86_64"); }
    if has(&["i386", "i686", "win32", "x86"]) { return !cfg!(target_arch = "x86"); }
    false
}

fn collect_jar_natives(jar: &Path, desired: &mut BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    use std::io::Read as _;
    let file = std::fs::File::open(jar).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name().replace('\\', "/");
        if name.ends_with('/') || name.contains("META-INF") || wrong_native_arch(&name) { continue; }
        // Универсальные natives-jar могут содержать библиотеки сразу для
        // нескольких ОС: в папку natives кладём только текущую платформу.
        let lower = name.to_ascii_lowercase();
        let is_current_native_file = if cfg!(windows) {
            lower.ends_with(".dll")
        } else if cfg!(target_os = "macos") {
            lower.ends_with(".dylib") || lower.ends_with(".jnilib")
        } else {
            lower.ends_with(".so") || lower.contains(".so.")
        };
        if !is_current_native_file { continue; }
        let Some(file_name) = native_file_name(&name) else { continue };
        if entry.size() > 256 * 1024 * 1024 { return Err(format!("natives-файл {file_name} слишком большой")); }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        desired.insert(file_name, bytes);
    }
    Ok(())
}

fn sync_natives(dest: &Path, desired: &BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    // 26.2+ ждёт DLL в natives/java, старые версии — прямо в natives.
    let java_dir = dest.join("java");
    std::fs::create_dir_all(&java_dir).map_err(|e| e.to_string())?;
    for (name, bytes) in desired {
        for target in [dest.join(name), java_dir.join(name)] {
            if std::fs::read(&target).map(|b| &b == bytes).unwrap_or(false) { continue; }
            let tmp = net::temp_path_for(&target);
            let result = std::fs::write(&tmp, bytes).map_err(|e| e.to_string())
                .and_then(|_| net::replace_file(&tmp, &target));
            if result.is_err() { let _ = std::fs::remove_file(&tmp); }
            result?;
        }
    }
    for dir in [dest.to_path_buf(), java_dir] {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if e.path().is_file() && !desired.contains_key(&name) {
                    // Залоченная работающей игрой DLL останется до следующего запуска.
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }
    Ok(())
}

fn extract_jar_natives(jar: &Path, dest: &Path) -> Result<(), String> {
    let mut desired = BTreeMap::new();
    collect_jar_natives(jar, &mut desired)?;
    sync_natives(dest, &desired)
}

pub(crate) fn virtual_assets_dir(idx_id: &str) -> PathBuf {
    paths::assets_dir().join("virtual").join(idx_id)
}

pub(crate) fn asset_index_is_virtual(idx_id: &str) -> bool {
    if !valid_version_id(idx_id) { return false; }
    std::fs::read_to_string(paths::assets_dir().join("indexes").join(format!("{idx_id}.json"))).ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .map(|v| v.get("virtual").and_then(|b| b.as_bool()).unwrap_or(false)
            || v.get("map_to_resources").and_then(|b| b.as_bool()).unwrap_or(false))
        .unwrap_or(false)
}

pub async fn install_assets(cfg: &AppConfig, vjson: &Value, log: &crate::installers::Log) -> Result<(), String> {
    let Some(idx) = vjson.get("assetIndex").or_else(|| vjson.get("assets")) else { return Ok(()) };
    let idx_id = idx.get("id").and_then(|v| v.as_str()).unwrap_or("legacy").to_string();
    validate_version_id(&idx_id, "id индекса ассетов")?;
    let idx_url = idx.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let (idx_size, idx_hash) = (idx.get("size").and_then(|s| s.as_u64()), expected_hash(idx).map(String::from));
    let index_file = paths::assets_dir().join("indexes").join(format!("{idx_id}.json"));
    if let Some(parent) = index_file.parent() { std::fs::create_dir_all(parent).map_err(|e| e.to_string())?; }
    let read_index = |path: &Path| -> Option<Value> {
        if !downloaded_file_valid_hash(path, idx_size, idx_hash.as_deref()) { return None; }
        std::fs::read_to_string(path).ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .filter(|v: &Value| v.get("objects").map(|o| o.is_object()).unwrap_or(false))
    };
    let mut index = read_index(&index_file);
    if index.is_none() {
        if idx_url.is_empty() { return Err(format!("индекс ассетов {idx_id} отсутствует или повреждён")); }
        download_verified(&net::meta_url(cfg, &idx_url), &index_file, 300, idx_size, idx_hash.as_deref()).await
            .map_err(|e| format!("не удалось скачать индекс ассетов: {e}"))?;
        index = read_index(&index_file);
    }
    let index = index.ok_or_else(|| format!("индекс ассетов {idx_id} повреждён"))?;
    let objects = index.get("objects").and_then(|o| o.as_object())
        .ok_or_else(|| format!("индекс ассетов {idx_id} повреждён"))?;
    let mut by_hash: std::collections::HashMap<String, Option<u64>> = std::collections::HashMap::new();
    let mut object_paths: Vec<(String, String)> = Vec::new();
    for (rel, value) in objects {
        let Some(hash) = value.get("hash").and_then(|h| h.as_str()) else { continue };
        if hash.len() != 40 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("индекс ассетов {idx_id} повреждён: некорректный hash"));
        }
        let size = value.get("size").and_then(|s| s.as_u64());
        let entry = by_hash.entry(hash.to_string()).or_insert(size);
        if entry.is_none() { *entry = size; }
        if let Some(rel) = safe_relative_path(rel) { object_paths.push((rel, hash.to_string())); }
    }
    let missing: Vec<(String, Option<u64>)> = by_hash.into_iter().filter(|(hash, size)| {
        let dest = paths::assets_dir().join("objects").join(&hash[..2]).join(hash);
        !downloaded_file_valid_hash(&dest, *size, Some(hash))
    }).collect();
    if !missing.is_empty() {
        log(format!("скачиваю ассеты: {} файлов...", missing.len()));
        let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(16));
        let cfg = std::sync::Arc::new(cfg.clone());
        let mut handles = Vec::new();
        for (hash, size) in missing {
            let (sem, cfg) = (sem.clone(), cfg.clone());
            handles.push(tokio::spawn(async move {
                let _permit = sem.acquire().await.map_err(|e| e.to_string())?;
                let prefix = &hash[..2];
                let dest = paths::assets_dir().join("objects").join(prefix).join(&hash);
                download_verified(&net::asset_url(&cfg, prefix, &hash), &dest, 300, size, Some(&hash)).await
            }));
        }
        let mut errors = Vec::new();
        for handle in handles {
            match handle.await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => errors.push(e),
                Err(e) => errors.push(e.to_string()),
            }
        }
        if !errors.is_empty() {
            return Err(format!("не удалось скачать {} ассетов: {}", errors.len(), errors[0]));
        }
        log("ассеты загружены".into());
    }
    if index.get("virtual").and_then(|b| b.as_bool()).unwrap_or(false)
        || index.get("map_to_resources").and_then(|b| b.as_bool()).unwrap_or(false)
    {
        for (rel, hash) in object_paths {
            let src = paths::assets_dir().join("objects").join(&hash[..2]).join(&hash);
            let dest = virtual_assets_dir(&idx_id).join(&rel);
            if downloaded_file_valid_hash(&dest, None, Some(&hash)) { continue; }
            if let Some(parent) = dest.parent() { std::fs::create_dir_all(parent).map_err(|e| e.to_string())?; }
            let tmp = net::temp_path_for(&dest);
            let result = std::fs::copy(&src, &tmp).map_err(|e| e.to_string())
                .and_then(|_| net::replace_file(&tmp, &dest));
            if result.is_err() { let _ = std::fs::remove_file(&tmp); }
            result?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn natives_are_also_extracted_to_java_subdir_and_stale_removed() {
        let (dir, file) = if cfg!(windows) {
            ("windows/x64", "lwjgl.dll")
        } else if cfg!(target_os = "macos") {
            ("macos/x64", "liblwjgl.dylib")
        } else {
            ("linux/x64", "liblwjgl.so")
        };
        let base = std::env::temp_dir().join(format!("xd-natives-test-{}", net::unique_suffix()));
        std::fs::create_dir_all(&base).unwrap();
        let jar = base.join("natives.jar");
        {
            let f = std::fs::File::create(&jar).unwrap();
            let mut zip = zip::ZipWriter::new(f);
            zip.start_file(format!("{dir}/org/lwjgl/{file}"), zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(b"native").unwrap();
            zip.finish().unwrap();
        }
        let dest = base.join("natives");
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(dest.join("stale.native"), b"old").unwrap();
        std::fs::write(dest.join(file), b"bad").unwrap();
        extract_jar_natives(&jar, &dest).unwrap();
        assert_eq!(std::fs::read(dest.join(file)).unwrap(), b"native");
        assert!(dest.join("java").join(file).is_file());
        assert!(!dest.join("stale.native").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn native_names_and_arch_aliases() {
        assert!(native_file_name("..\\..\\evil.dll").is_none());
        assert!(native_file_name("C:/evil.dll").is_none());
        assert_eq!(native_file_name("windows/x64/lwjgl.dll").as_deref(), Some("lwjgl.dll"));
        assert_eq!(native_file_name("windows\\x64\\lwjgl.dll").as_deref(), Some("lwjgl.dll"));
        #[cfg(target_arch = "x86_64")]
        {
            assert!(!wrong_native_arch("win32-x86-64/lwjgl.dll"));
            assert!(wrong_native_arch("windows/arm64/lwjgl.dll"));
            assert!(is_current_native_classifier(natives_key()));
        }
    }

    #[test]
    fn version_ids_reject_traversal() {
        assert!(valid_version_id("1.20.1-forge-47.2.0"));
        assert!(valid_version_id("1.21.1-OptiFine_HD_U_J1"));
        for bad in ["../x", "a/b", "a\\b", "..", "", "a:b"] { assert!(!valid_version_id(bad), "{bad}"); }
    }

    #[test]
    fn old_library_format_keeps_main_and_natives_artifacts() {
        let classifier = generic_natives_key();
        let mut classifiers = serde_json::Map::new();
        classifiers.insert(
            classifier.to_string(),
            serde_json::json!({
                "path": format!("org/lwjgl/lwjgl/3.3.1/lwjgl-3.3.1-{classifier}.jar"),
                "url": format!("https://libraries.minecraft.net/org/lwjgl/lwjgl/3.3.1/lwjgl-3.3.1-{classifier}.jar")
            }),
        );
        let mut natives = serde_json::Map::new();
        natives.insert(current_os_name().to_string(), serde_json::json!(classifier));
        let lib = serde_json::json!({
            "name": "org.lwjgl:lwjgl:3.3.1",
            "downloads": {
                "artifact": {"path": "org/lwjgl/lwjgl/3.3.1/lwjgl-3.3.1.jar", "url": "https://libraries.minecraft.net/org/lwjgl/lwjgl/3.3.1/lwjgl-3.3.1.jar"},
                "classifiers": classifiers
            },
            "natives": natives
        });
        let artifacts = resolve_artifacts(&lib);
        assert_eq!(artifacts.len(), 2);
        assert!(!artifacts[0].1 && artifacts[1].1);
    }

    #[test]
    fn candidate_urls_distinguish_repo_base_from_file() {
        let cfg = AppConfig::default();
        let repo = serde_json::json!({"name": "net.fabricmc:example:1.0", "url": "https://maven.example.com/maven2.0"});
        assert!(candidate_urls(&cfg, &repo, Some("net.fabricmc:example:1.0"))
            .contains(&"https://maven.example.com/maven2.0/net/fabricmc/example/1.0/example-1.0.jar".to_string()));
        let file = serde_json::json!({"path": "a/b.jar", "url": "https://cdn.example.com/download?id=1"});
        let file_urls = candidate_urls(&cfg, &file, Some("a:b:1"));
        assert!(file_urls.contains(&"https://cdn.example.com/download?id=1".to_string()));
        assert!(!file_urls.iter().any(|u| u.contains("repo1.maven.org")));
        let hashed = serde_json::json!({"path": "a/b.jar", "url": "https://cdn.example.com/b.jar", "sha1": "a".repeat(40)});
        assert!(candidate_urls(&cfg, &hashed, Some("a:b:1")).iter().any(|u| u.contains("repo1.maven.org")));
    }

    #[test]
    fn candidate_urls_reject_http_and_unhashed_mirror() {
        let mut cfg = AppConfig::default();
        cfg.mirror = "ru".into();
        let third_party = serde_json::json!({
            "path": "com/example/lib/1/lib-1.jar",
            "url": "https://maven.example.com/com/example/lib/1/lib-1.jar"
        });
        let urls = candidate_urls(&cfg, &third_party, Some("com.example:lib:1"));
        assert!(urls.iter().all(|u| !u.contains("bmclapi")));
        assert!(urls.iter().any(|u| u.starts_with("https://maven.example.com/")));

        let hashed = serde_json::json!({
            "path": "org/lwjgl/lwjgl/3/lwjgl-3.jar",
            "url": "https://libraries.minecraft.net/org/lwjgl/lwjgl/3/lwjgl-3.jar",
            "sha1": "a".repeat(40)
        });
        let urls = candidate_urls(&cfg, &hashed, Some("org.lwjgl:lwjgl:3"));
        assert!(urls.first().map(|u| u.contains("bmclapi")).unwrap_or(false));

        let http = serde_json::json!({
            "path": "com/example/lib/1/lib-1.jar",
            "url": "http://maven.example.com/lib-1.jar"
        });
        assert!(candidate_urls(&cfg, &http, Some("com.example:lib:1")).is_empty());
    }

    #[test]
    fn artifact_path_rejects_traversal() {
        assert!(artifact_path(&serde_json::json!({"path": "../evil.jar"}), None).is_none());
        assert!(artifact_path(&serde_json::json!({"path": "..\\evil.jar"}), None).is_none());
    }

    #[test]
    #[ignore]
    fn live_26_4_natives() {
        let text = std::fs::read_to_string(r"C:\Users\sqmok\.xdlauncher\versions\26.4\26.4.json").unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        let id = "26.4-native-test";
        let natives = paths::natives_dir(id);
        let _ = std::fs::remove_dir_all(paths::versions_dir().join(id));
        extract_natives(&v, id).unwrap();
        assert!(natives.join("lwjgl.dll").is_file());
        assert!(natives.join("java").join("lwjgl.dll").is_file());
        let _ = std::fs::remove_dir_all(paths::versions_dir().join(id));
    }
}
