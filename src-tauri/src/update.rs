//! Проверка и установка обновлений лаунчера.
//!
//! Манифест `/version.json` на сайте: `{ version, notes, url, sha256, size }`,
//! где верхний уровень — Windows-артефакт для старых клиентов, а необязательный
//! `platforms` содержит отдельные `{ url, sha256, size }` для windows/linux/macos.
//! Артефакт скачивается только по HTTPS с основного сайта и сверяется по SHA-256.
//! Windows ставит NSIS в тихом режиме, Linux заменяет текущий AppImage,
//! macOS открывает проверенный DMG.

use crate::constants::*;
use crate::net;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::path::PathBuf;
use std::sync::OnceLock;
use tauri::{AppHandle, Emitter};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub current: String,
    pub notes: String,
    pub urls: Vec<String>,
    /// HTTPS-ссылка на установщик (пусто, если манифест пришёл не с HTTPS-сайта).
    pub url: String,
    pub sha256: String,
    pub size: i64,
    /// Версия на сайте новее текущей.
    pub available: bool,
    /// Можно ставить автоматически: есть HTTPS-ссылка и контрольная сумма.
    pub installable: bool,
    pub error: Option<String>,
}

const OFFICIAL_UPDATE_BASE: &str = "https://xdlaunch.fun";
const MAX_UPDATE_BYTES: u64 = 1024 * 1024 * 1024;

fn is_official_update_base(base: &str) -> bool {
    base.trim_end_matches('/') == OFFICIAL_UPDATE_BASE
}

fn update_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

pub async fn check() -> UpdateInfo {
    let mut candidates: Vec<UpdateInfo> = Vec::new();
    let mut errors = Vec::new();
    // HTTP-зеркало больше не участвует даже в проверке: его манифест мог
    // показать фальшивую версию, notes и ручную ссылку.
    for base in UPDATE_BASES.iter().copied().filter(|base| is_official_update_base(base)) {
        let url = format!("{}{}", base.trim_end_matches('/'), UPDATE_MANIFEST_PATH);
        match net::get_string(&url, 12).await {
            Ok(raw) => {
                let raw = raw.trim_start_matches('\u{feff}');
                match serde_json::from_str::<serde_json::Value>(raw) {
                    Ok(data) if data.is_object() => {
                        let info = parse_manifest(base, &data);
                        if parse_version(&info.version).is_some() {
                            candidates.push(info);
                        } else {
                            errors.push(format!("{base}: в version.json некорректная версия"));
                        }
                    }
                    _ => errors.push(format!("{base}: некорректный version.json")),
                }
            }
            Err(e) => errors.push(format!("{base}: {e}")),
        }
    }
    // Первый ответивший манифест не блокирует остальные: выбираем самую новую
    // автоматически устанавливаемую версию, а если таких нет — самую новую доступную.
    if let Some(best) = candidates.into_iter().max_by(compare_candidates) {
        return best;
    }
    UpdateInfo {
        current: LAUNCHER_VERSION.into(),
        error: Some(format!("не удалось проверить обновления:\n{}", errors.join("\n"))),
        ..Default::default()
    }
}

fn compare_candidates(a: &UpdateInfo, b: &UpdateInfo) -> Ordering {
    a.installable.cmp(&b.installable)
        .then_with(|| compare_versions_str(&a.version, &b.version))
        .then_with(|| a.available.cmp(&b.available))
        .then_with(|| a.url.starts_with("https://").cmp(&b.url.starts_with("https://")))
}

fn platform_key() -> &'static str {
    match std::env::consts::OS {
        "windows" => "windows",
        "linux" => "linux",
        "macos" => "macos",
        _ => "",
    }
}

fn update_extension() -> &'static str {
    match platform_key() {
        "windows" => ".exe",
        "linux" => ".appimage",
        "macos" => ".dmg",
        _ => ".bin",
    }
}

fn manifest_path(raw_url: &str) -> String {
    if raw_url.is_empty() {
        match platform_key() {
            "linux" => "/update/xd_launcher.AppImage".to_string(),
            _ => format!("/update/xd_launcher{}", update_extension()),
        }
    } else if raw_url.starts_with("http://") || raw_url.starts_with("https://") {
        raw_url.split_once("//").and_then(|(_, rest)| rest.split_once('/').map(|(_, p)| format!("/{p}"))).unwrap_or_default()
    } else if raw_url.starts_with('/') {
        raw_url.to_string()
    } else {
        format!("/{raw_url}")
    }
}

fn valid_manifest_path(path: &str) -> bool {
    path.starts_with('/')
        && path.len() > 1
        && path.len() <= 512
        && path.to_ascii_lowercase().ends_with(update_extension())
        && !path.contains(['\\', '?', '#', '%'])
        && !path.chars().any(|c| c.is_control())
        && path.split('/').skip(1).all(|s| {
            !s.is_empty()
                && s != ".."
                && s != "."
                && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '~'))
        })
}

fn sanitize_notes(notes: &str) -> String {
    notes
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .take(4000)
        .collect::<String>()
        .trim()
        .to_string()
}

fn parse_manifest(base: &str, data: &serde_json::Value) -> UpdateInfo {
    if !is_official_update_base(base) {
        return UpdateInfo {
            current: LAUNCHER_VERSION.into(),
            error: Some("манифест обновлений получен не с официального HTTPS-сайта".into()),
            ..Default::default()
        };
    }
    let s = |obj: &serde_json::Value, k: &str| {
        obj.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string()
    };
    let version = s(data, "version");
    let version_ok = version.len() <= 32 && parse_version(&version).is_some();
    // Если манифест уже платформенный, но артефакта для этой ОС нет, не
    // подставляем чужой установщик с верхнего уровня.
    let platforms = data.get("platforms").and_then(|v| v.as_object());
    let platform_entry = platforms.and_then(|entries| entries.get(platform_key()));
    let entry_ok = platforms.is_none() || platform_entry.is_some();
    let source = platform_entry.unwrap_or(data);
    let path = manifest_path(&s(source, "url"));
    let path_ok = entry_ok && valid_manifest_path(&path);
    // И автообновление, и ручная ссылка — только официальный HTTPS. Хост
    // никогда не берётся из манифеста, из него используется только путь.
    let url = if path_ok { format!("{OFFICIAL_UPDATE_BASE}{path}") } else { String::new() };
    let urls = if url.is_empty() { Vec::new() } else { vec![url.clone()] };
    let sha256 = s(source, "sha256").to_lowercase();
    let sha_ok = entry_ok && sha256.len() == 64 && sha256.chars().all(|c| c.is_ascii_hexdigit());
    let size_raw = source.get("size").and_then(|v| v.as_i64()).unwrap_or(0);
    let size_ok = entry_ok && size_raw >= 0 && (size_raw as u64) <= MAX_UPDATE_BYTES;
    let available = version_ok && is_newer(&version, LAUNCHER_VERSION);
    // На Linux автообновление честно заменяет только запущенный AppImage;
    // установке из deb предлагаем скачивание с сайта.
    let runtime_installable =
        platform_key() != "linux" || std::env::var_os("APPIMAGE").is_some();
    UpdateInfo {
        current: LAUNCHER_VERSION.into(),
        notes: if available { sanitize_notes(&s(data, "notes")) } else { String::new() },
        size: if size_ok { size_raw } else { 0 },
        installable: available && runtime_installable && !url.is_empty() && sha_ok && size_ok,
        sha256: if sha_ok { sha256 } else { String::new() },
        version,
        urls,
        url,
        available,
        error: None,
    }
}

struct ParsedVersion {
    core: Vec<i64>,
    pre: Vec<String>,
}

fn parse_version(v: &str) -> Option<ParsedVersion> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    if v.is_empty() { return None; }
    let (core_s, pre_s) = match v.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (v, None),
    };
    let core_s = core_s.split('+').next()?;
    if core_s.is_empty() { return None; }
    let mut core = Vec::new();
    for part in core_s.split('.') {
        if part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()) { return None; }
        core.push(part.parse().ok()?);
    }
    let pre: Vec<String> = pre_s.map(|p| p.split('.').map(|s| s.to_string()).collect()).unwrap_or_default();
    if pre.iter().any(|p| p.is_empty()) { return None; }
    Some(ParsedVersion { core, pre })
}

fn compare_parsed(a: &ParsedVersion, b: &ParsedVersion) -> Ordering {
    for i in 0..a.core.len().max(b.core.len()) {
        let ord = a.core.get(i).copied().unwrap_or(0).cmp(&b.core.get(i).copied().unwrap_or(0));
        if ord != Ordering::Equal { return ord; }
    }
    match (a.pre.is_empty(), b.pre.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => {
            for i in 0..a.pre.len().max(b.pre.len()) {
                let (x, y) = (a.pre.get(i), b.pre.get(i));
                let ord = match (x, y) {
                    (None, Some(_)) => Ordering::Less,
                    (Some(_), None) => Ordering::Greater,
                    (Some(x), Some(y)) => {
                        let (xn, yn) = (x.parse::<i64>().ok(), y.parse::<i64>().ok());
                        match (xn, yn) {
                            (Some(xn), Some(yn)) => xn.cmp(&yn),
                            (Some(_), None) => Ordering::Less,
                            (None, Some(_)) => Ordering::Greater,
                            (None, None) => x.cmp(y),
                        }
                    }
                    (None, None) => Ordering::Equal,
                };
                if ord != Ordering::Equal { return ord; }
            }
            Ordering::Equal
        }
    }
}

fn compare_versions_str(a: &str, b: &str) -> Ordering {
    match (parse_version(a), parse_version(b)) {
        (Some(a), Some(b)) => compare_parsed(&a, &b),
        (Some(_), None) => Ordering::Greater,
        (None, Some(_)) => Ordering::Less,
        (None, None) => Ordering::Equal,
    }
}

pub fn is_newer(remote: &str, local: &str) -> bool {
    compare_versions_str(remote, local) == Ordering::Greater
}

/// Скачивает и проверяет установщик. Возвращает путь к готовому файлу.
pub async fn download(app: Option<&AppHandle>, info: &UpdateInfo) -> Result<PathBuf, String> {
    let _guard = update_lock().lock().await;
    download_inner(app, info).await
}

fn is_expected_update_format(path: &std::path::Path) -> bool {
    use std::io::Read as _;
    let mut header = [0u8; 4];
    let header_ok = std::fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .is_ok();
    if !header_ok {
        return false;
    }
    match platform_key() {
        "windows" => header[..2] == *b"MZ",
        "linux" => header == [0x7f, b'E', b'L', b'F'],
        "macos" => {
            // У DMG (UDIF) подпись koly лежит в начале последних 512 байт.
            use std::io::{Seek as _, SeekFrom};
            let Ok(mut file) = std::fs::File::open(path) else { return false };
            let Ok(len) = file.metadata().map(|meta| meta.len()) else { return false };
            if len < 512 || file.seek(SeekFrom::Start(len - 512)).is_err() {
                return false;
            }
            let mut signature = [0u8; 4];
            file.read_exact(&mut signature)
                .map(|_| signature == *b"koly")
                .unwrap_or(false)
        }
        _ => false,
    }
}

fn validate_installable(info: &UpdateInfo) -> Result<(), String> {
    let official_prefix = format!("{OFFICIAL_UPDATE_BASE}/");
    let path = info.url.strip_prefix(OFFICIAL_UPDATE_BASE).unwrap_or("");
    if !info.installable
        || !info.available
        || !is_newer(&info.version, LAUNCHER_VERSION)
        || !info.url.starts_with(&official_prefix)
        || !valid_manifest_path(path)
        || info.urls.iter().any(|url| url != &info.url)
        || info.sha256.len() != 64
        || !info.sha256.chars().all(|c| c.is_ascii_hexdigit())
        || info.size < 0
        || (info.size as u64) > MAX_UPDATE_BYTES
    {
        return Err("обновление нельзя поставить автоматически — скачай установщик с официального HTTPS-сайта".into());
    }
    Ok(())
}

async fn download_inner(app: Option<&AppHandle>, info: &UpdateInfo) -> Result<PathBuf, String> {
    validate_installable(info)?;
    let safe_ver: String = info.version.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '.').collect();
    let safe_ver = if safe_ver.is_empty() { "update".to_string() } else { safe_ver };
    // Уникальный каталог: параллельные установки не пишут один предсказуемый файл.
    let dir = std::env::temp_dir().join(format!("xdlauncher-update-{}", net::unique_suffix()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file_name = info
        .url
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .map(|name| name.to_string())
        .unwrap_or_else(|| format!("xd-launcher_{safe_ver}{}", update_extension()));
    let dest = dir.join(file_name);
    let emit = |done: u64, total: u64| {
        if let Some(app) = app {
            let _ = app.emit("update-progress", serde_json::json!({ "done": done, "total": total }));
        }
    };
    let result = async {
        // Ожидаемый размер ограничивает поток, а не проверяется только
        // после скачивания. SHA-256 из HTTPS-манифеста — не подпись:
        // для полноценной защиты нужна подпись издателя или манифеста.
        net::download_with_progress_limited(
            &info.url,
            &dest,
            600,
            (info.size > 0).then_some(info.size as u64),
            MAX_UPDATE_BYTES,
            emit,
        ).await?;
        let len = std::fs::metadata(&dest).map_err(|e| e.to_string())?.len();
        if len == 0 || len > MAX_UPDATE_BYTES || (info.size > 0 && len != info.size as u64) {
            return Err(format!("размер установщика не совпал с манифестом: {len} вместо {}", info.size));
        }
        if !is_expected_update_format(&dest) {
            return Err("скачанное обновление не похоже на артефакт для этой системы — обновление отменено".into());
        }
        let actual = net::sha256_file(&dest)?;
        if !actual.eq_ignore_ascii_case(&info.sha256) {
            return Err("контрольная сумма установщика не совпала — файл повреждён или подменён, обновление отменено".to_string());
        }
        Ok(dest.clone())
    }.await;
    if result.is_err() {
        let _ = std::fs::remove_file(&dest);
        let _ = std::fs::remove_dir(&dir);
    }
    result
}

/// Перепроверяет манифест (не доверяем данным с фронтенда), качает, проверяет и запускает установщик.
pub async fn install(app: AppHandle) -> Result<(), String> {
    let _guard = update_lock().lock().await;
    let info = check().await;
    if let Some(e) = info.error { return Err(e); }
    if !info.available { return Err("уже стоит последняя версия".into()); }
    let setup = download_inner(Some(&app), &info).await?;
    // Повторная проверка непосредственно перед запуском закрывает окно подмены файла.
    let actual = net::sha256_file(&setup)?;
    let len = std::fs::metadata(&setup).map(|m| m.len()).unwrap_or(0);
    if !actual.eq_ignore_ascii_case(&info.sha256)
        || len == 0
        || len > MAX_UPDATE_BYTES
        || (info.size > 0 && len != info.size as u64)
        || !is_expected_update_format(&setup)
    {
        let _ = std::fs::remove_file(&setup);
        return Err("проверка установщика перед запуском не прошла — обновление отменено".into());
    }
    #[cfg(windows)]
    std::process::Command::new(&setup)
        .args(["/P", "/UPDATE", "/R"])
        .spawn()
        .map_err(|e| format!("не удалось запустить установщик: {e}"))?;
    #[cfg(target_os = "linux")]
    {
        let Some(appimage) = std::env::var_os("APPIMAGE") else {
            return Err(
                "автообновление на Linux доступно при запуске из AppImage; скачай новую версию с сайта"
                    .into(),
            );
        };
        let target = PathBuf::from(appimage);
        let staging = target.with_file_name(format!(".xd-launcher-update-{}", net::unique_suffix()));
        let staged = (|| -> Result<(), String> {
            std::fs::copy(&setup, &staging)
                .map_err(|e| format!("не удалось подготовить обновление AppImage: {e}"))?;
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o755))
                .map_err(|e| e.to_string())?;
            std::fs::rename(&staging, &target)
                .map_err(|e| format!("не удалось заменить AppImage: {e}"))
        })();
        if let Err(error) = staged {
            let _ = std::fs::remove_file(&staging);
            return Err(error);
        }
        // Новый процесс стартует с задержкой: старый должен успеть выйти и
        // отпустить single-instance lock, иначе обновление сразу завершится.
        std::process::Command::new("sh")
            .args(["-c", "sleep 1; exec \"$1\"", "xdlauncher-update"])
            .arg(&target)
            .spawn()
            .map_err(|e| format!("не удалось запустить обновлённый лаунчер: {e}"))?;
    }
    #[cfg(target_os = "macos")]
    std::process::Command::new("open")
        .arg(&setup)
        .spawn()
        .map_err(|e| format!("не удалось открыть образ обновления: {e}"))?;
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    return Err("автообновление недоступно на этой платформе".into());
    // Закрываемся: Windows-установщик сам перезапустит лаунчер, на Linux уже
    // запущен новый AppImage, на macOS пользователь поставит приложение из DMG.
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    app.exit(0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_rules() {
        if platform_key() == "linux" {
            std::env::set_var("APPIMAGE", "/tmp/xd-launcher.AppImage");
        }
        let sha = "a".repeat(64);
        let file = format!("/downloads/x{}", update_extension());
        let m = serde_json::json!({ "version": "99.0.0", "url": file.clone(), "sha256": sha, "size": 5 });
        let i = parse_manifest("https://xdlaunch.fun", &m);
        assert!(i.available && i.installable);
        assert_eq!(i.url, format!("https://xdlaunch.fun{file}"));
        assert_eq!(i.urls, vec![format!("https://xdlaunch.fun{file}")]);
        let http = parse_manifest("http://xdlaunch.work.gd", &serde_json::json!({
            "version": "99.0.0", "url": file.clone(), "sha256": "a".repeat(64), "notes": "fake"
        }));
        assert!(!http.available && !http.installable);
        assert!(http.version.is_empty() && http.notes.is_empty() && http.url.is_empty() && http.urls.is_empty());
        let m2 = serde_json::json!({ "version": "99.0.0", "url": file.clone() });
        assert!(!parse_manifest("https://xdlaunch.fun", &m2).installable);
        let m3 = serde_json::json!({ "version": "0.0.1", "url": file.clone(), "sha256": "a".repeat(64) });
        assert!(!parse_manifest("https://xdlaunch.fun", &m3).available);
        // Чужой хост в абсолютном URL игнорируется, traversal-путь запрещает автоустановку.
        let m4 = serde_json::json!({ "version": "99.0.0", "url": format!("https://evil.example{file}"), "sha256": "a".repeat(64) });
        assert_eq!(parse_manifest("https://xdlaunch.fun", &m4).url, format!("https://xdlaunch.fun{file}"));
        let m5 = serde_json::json!({ "version": "99.0.0", "url": format!("/../x{}", update_extension()), "sha256": "a".repeat(64) });
        assert!(!parse_manifest("https://xdlaunch.fun", &m5).installable);
        let huge = serde_json::json!({ "version": "99.0.0", "url": file.clone(), "sha256": "a".repeat(64), "size": (MAX_UPDATE_BYTES + 1) as i64 });
        assert!(!parse_manifest("https://xdlaunch.fun", &huge).installable);
        let wrong_format = serde_json::json!({ "version": "99.0.0", "url": "/downloads/x.zip", "sha256": "a".repeat(64) });
        assert!(!parse_manifest("https://xdlaunch.fun", &wrong_format).installable);
        // Платформенный манифест без артефакта этой ОС не подставляет чужой файл.
        let other = if platform_key() == "windows" { "linux" } else { "windows" };
        let mut platforms = serde_json::Map::new();
        platforms.insert(other.into(), serde_json::json!({ "url": file.clone(), "sha256": "a".repeat(64), "size": 5 }));
        let no_entry = serde_json::json!({
            "version": "99.0.0", "url": file.clone(), "sha256": "a".repeat(64), "size": 5,
            "platforms": platforms
        });
        let parsed = parse_manifest("https://xdlaunch.fun", &no_entry);
        assert!(parsed.available && !parsed.installable && parsed.url.is_empty());
    }

    #[test]
    fn version_comparison_handles_prefixes_and_prereleases() {
        assert!(is_newer("1.0.10", "1.0.9") && !is_newer("1.0.4", "1.0.4"));
        assert!(is_newer("v1.0.28", "1.0.27"));
        assert!(is_newer("1.0.28-beta", "1.0.27"));
        assert!(!is_newer("1.0.27-beta", "1.0.27"));
        assert!(is_newer("1.0.27", "1.0.27-beta"));
        assert!(!is_newer("garbage", "1.0.27"));
    }

    #[test]
    fn installable_manifest_beats_newer_http_one() {
        let sha = "a".repeat(64);
        let file = format!("/x{}", update_extension());
        let https = parse_manifest("https://xdlaunch.fun", &serde_json::json!({ "version": "99.0.0", "url": file.clone(), "sha256": sha }));
        let http = parse_manifest("http://xdlaunch.work.gd", &serde_json::json!({ "version": "99.0.1", "url": file, "sha256": sha }));
        assert_eq!(compare_candidates(&https, &http), Ordering::Greater);
    }

    /// `cargo test --lib update_live -- --ignored --nocapture`: скачивание и проверка SHA-256
    /// настоящего установщика с сайта (сам установщик не запускается).
    #[cfg(windows)]
    #[tokio::test]
    #[ignore]
    async fn update_live() {
        let m = serde_json::json!({
            "version": "99.0.0",
            "url": "/downloads/xd-launcher_1.0.4_x64-setup.exe",
            "sha256": "6dd717a5225630a4a0a37a1ff8dc0f63abfa39e8d2b57f4e1aa103073087dfa3",
        });
        let info = parse_manifest("https://xdlaunch.fun", &m);
        let path = download(None, &info).await.unwrap();
        println!("verified: {}", path.display());
        let _ = std::fs::remove_file(path);
        let bad = parse_manifest("https://xdlaunch.fun", &serde_json::json!({
            "version": "99.0.0", "url": "/downloads/xd-launcher_1.0.4_x64-setup.exe", "sha256": "0".repeat(64),
        }));
        let err = download(None, &bad).await.unwrap_err();
        println!("rejected: {err}");
    }
}
