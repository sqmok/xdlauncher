//! Java runtime: определение требуемой major-версии и автоустановка Adoptium (порт JavaRuntime.cs).

use crate::constants::*;
use crate::installers::Log;
use crate::{libraries, net, paths};
use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

fn version_part(part: &str) -> i32 {
    part.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0)
}

/// Требуемая major-версия Java для версии Minecraft, если профиль версии
/// её не указал (или указал ниже известной нормы для этой версии игры).
/// Таблица по официальным требованиям Mojang:
/// до 1.16.5 включительно — Java 8, 1.17.x — Java 16,
/// 1.18–1.20.4 — Java 17, 1.20.5–1.21.x — Java 21, 26.x — Java 25.
pub fn major_for_mc(mc: &str) -> i32 {
    let mc = mc.trim().to_ascii_lowercase();
    if let Some(c) = Regex::new(r"^(\d{2})w(\d{2})").unwrap().captures(&mc) {
        let (year, week) = (c[1].parse().unwrap_or(0), c[2].parse().unwrap_or(0));
        return match year {
            0..=20 => 8,
            21 if week >= 37 => 17,
            21 if week >= 19 => 16,
            21 => 8,
            22 | 23 => 17,
            24 if week >= 14 => 21,
            24 => 17,
            25 => 21,
            _ => 25,
        };
    }
    // Alpha/Beta/Infdev и прочие исторические версии (b1.7.3 и т.п.) — Java 8.
    if mc.chars().next().map(|c| c.is_ascii_alphabetic()).unwrap_or(false) {
        return 8;
    }
    let parts: Vec<&str> = mc.split('.').collect();
    if parts.len() >= 2 {
        let major = version_part(parts[0]);
        if major >= 26 { return 25; }
        if major > 1 { return 21; }
        if major == 1 {
            let minor = version_part(parts[1]);
            let patch = if parts.len() >= 3 { version_part(parts[2]) } else { 0 };
            if minor >= 21 { return 21; }
            if minor == 20 && patch >= 5 { return 21; }
            if minor >= 18 { return 17; }
            if minor == 17 { return 16; }
        }
    }
    8
}

fn mc_version_from_launch_id(launch_id: &str) -> String {
    for pattern in [
        r"(\d{2}w\d{2}[a-z])",
        r"^(\d+\.\d+(?:\.\d+)?)(?:-|$)",
        r"^fabric-loader-[^-]+-(\d+\.\d+(?:\.\d+)?)$",
        r"(1\.\d+(?:\.\d+)?)",
        r"-(\d+\.\d+(?:\.\d+)?)$",
    ] {
        if let Some(captures) = Regex::new(pattern).unwrap().captures(launch_id) {
            let version = &captures[1];
            if !version.starts_with("0.") { return version.to_string(); }
        }
    }
    launch_id.to_string()
}

fn java_major_from_profiles(profiles: &[serde_json::Value]) -> Option<i32> {
    profiles.iter()
        .filter_map(|p| p.get("javaVersion").and_then(|j| j.get("majorVersion")).and_then(|m| m.as_i64()))
        .filter(|m| *m > 0 && *m <= 99)
        .max()
        .map(|m| m as i32)
}

pub async fn get_java_major(launch_id: &str) -> i32 {
    let mut profiles = Vec::new();
    let mut current = Some(launch_id.to_string());
    let mut visited = std::collections::HashSet::new();
    while let Some(id) = current {
        if !libraries::valid_version_id(&id) || !visited.insert(id.clone()) { break; }
        let Ok(text) = std::fs::read_to_string(paths::version_json_path(&id)) else { break };
        let Ok(profile) = serde_json::from_str::<serde_json::Value>(&text) else { break };
        current = profile.get("inheritsFrom").and_then(|p| p.as_str()).map(String::from);
        profiles.push(profile);
    }
    let root_id = profiles.last().and_then(|p| p.get("id")).and_then(|i| i.as_str())
        .filter(|id| libraries::valid_version_id(id)).unwrap_or(launch_id);
    let by_mc_version = major_for_mc(&mc_version_from_launch_id(root_id));
    // Автоопределение: берём максимум из требования профиля (ванильного или
    // загрузчика по всей цепочке inheritsFrom) и известной нормы для версии
    // Minecraft — так неполный профиль загрузчика не уронит запуск на Java
    // ниже требуемой, а профиль с более новой Java не будет занижен таблицей.
    match java_major_from_profiles(&profiles) {
        Some(major) => major.max(by_mc_version),
        None => by_mc_version,
    }
}

fn jre_essentials_present(exe: &Path) -> bool {
    let Some(bin) = exe.parent() else { return false };
    let Some(root) = bin.parent() else { return false };
    // Раскладка Adoptium различается по ОС и по поколениям Java:
    // Windows — bin/server/jvm.dll, Linux — lib/server/libjvm.so
    // (Java 8: lib/amd64/server), macOS — lib/server/libjvm.dylib,
    // а rt.jar у Java 8 лежит в jre/lib.
    let module_files = ["lib/modules", "lib/rt.jar", "jre/lib/rt.jar"];
    let jvm_files = [
        "bin/server/jvm.dll",
        "bin/client/jvm.dll",
        "bin/jvm.dll",
        "lib/server/libjvm.so",
        "lib/client/libjvm.so",
        "lib/amd64/server/libjvm.so",
        "lib/aarch64/server/libjvm.so",
        "jre/lib/amd64/server/libjvm.so",
        "jre/lib/aarch64/server/libjvm.so",
        "lib/server/libjvm.dylib",
        "lib/client/libjvm.dylib",
        "jre/lib/server/libjvm.dylib",
        "jre/lib/client/libjvm.dylib",
    ];
    module_files.iter().any(|path| root.join(path).is_file())
        && jvm_files.iter().any(|path| root.join(path).is_file())
}

fn jre_marker(exe: &Path) -> Option<PathBuf> {
    exe.parent().and_then(|bin| bin.parent()).map(|root| root.join(".xd-jre-complete"))
}

async fn valid_jre(dir: &Path, major: i32, require_marker: bool) -> Option<PathBuf> {
    let exe = find_java_exe(dir)?;
    // Marker ставится только после полной распаковки и проверки: JRE без него
    // могла остаться от прерванной установки старого кода.
    if require_marker && !jre_marker(&exe).map(|p| p.is_file()).unwrap_or(false) { return None; }
    if jre_essentials_present(&exe) && get_installed_major(&exe).await == major { Some(exe) } else { None }
}

pub async fn ensure_java(_cfg: &paths::AppConfig, major: i32, log: Log) -> Result<PathBuf, String> {
    static JAVA_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    let _guard = JAVA_LOCK.get_or_init(|| tokio::sync::Mutex::new(())).lock().await;
    if !(8..=99).contains(&major) { return Err(format!("некорректная версия Java: {major}")); }
    let runtime = paths::runtime_dir();
    std::fs::create_dir_all(&runtime).map_err(|e| e.to_string())?;
    let dir = runtime.join(format!("jre-{major}"));
    if let Some(exe) = valid_jre(&dir, major, true).await { return Ok(exe); }
    if dir.exists() { log(format!("Java в runtime/jre-{major} неполная или повреждённая — переустановлю её...")); }
    log(format!("скачиваю Java {major}..."));

    // Adoptium называет ОС windows/linux/mac, а архивы для Linux/macOS
    // отдаёт tar.gz вместо zip. Java 8 для Apple Silicon у Temurin нет,
    // поэтому для старых версий берём x64-сборку под Rosetta.
    let arch = if cfg!(all(target_os = "macos", target_arch = "aarch64")) && major == 8 {
        "x64"
    } else if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else if cfg!(target_arch = "x86_64") {
        "x64"
    } else {
        "x86"
    };
    let os = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    };
    let api_url = format!("{ADOPTIUM_API}/{major}/hotspot?architecture={arch}&heap_size=normal&image_type=jre&os={os}&vendor=eclipse");
    let root = net::get_json(&api_url, 60).await
        .map_err(|e| format!("не удалось получить список релизов Java: {e}"))?;
    let (link, checksum, size) = find_package(&root).ok_or("Adoptium не вернул архив Java с контрольной суммой")?;
    if !link.starts_with("https://") { return Err("Adoptium вернул не-HTTPS ссылку на Java".into()); }

    let suffix = net::unique_suffix();
    let archive_ext = if link.ends_with(".tar.gz") { "tar.gz" } else { "zip" };
    let tmp = runtime.join(format!(".jre-{major}-{suffix}.{archive_ext}"));
    let staging = runtime.join(format!(".jre-{major}-staging-{suffix}"));
    let result = async {
        libraries::download_verified(&link, &tmp, 900, size, Some(&checksum)).await?;
        std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
        unpack_archive(&tmp, &staging)?;
        make_java_executable(&staging);
        let exe = valid_jre(&staging, major, false).await
            .ok_or_else(|| format!("скачанная Java неполная, не запускается или имеет неверную версию (нужна Java {major})"))?;
        let marker = jre_marker(&exe).ok_or("не удалось определить корень скачанной Java")?;
        std::fs::write(marker, format!("major={major}\nsha256={checksum}\n")).map_err(|e| e.to_string())?;
        // Старый runtime не трогаем, пока новый полностью не проверен.
        let backup = runtime.join(format!(".jre-{major}-old-{suffix}"));
        let had_old = dir.exists();
        if had_old {
            std::fs::rename(&dir, &backup).map_err(|e| format!("не удалось заменить Java {major} (возможно, она запущена): {e}"))?;
        }
        if let Err(e) = std::fs::rename(&staging, &dir) {
            if had_old { let _ = std::fs::rename(&backup, &dir); }
            return Err(format!("не удалось установить Java {major}: {e}"));
        }
        if had_old { let _ = std::fs::remove_dir_all(&backup); }
        valid_jre(&dir, major, true).await.ok_or_else(|| "в установленной Java нет рабочего исполняемого файла Java".to_string())
    }.await;
    let _ = std::fs::remove_file(&tmp);
    let _ = std::fs::remove_dir_all(&staging);
    if result.is_err() {
        // Существующая рабочая Java без marker (установлена старой версией
        // лаунчера) лучше, чем отказ запуска офлайн.
        if let Some(exe) = valid_jre(&dir, major, false).await {
            log(format!("не удалось обновить Java {major} — использую уже установленную"));
            return Ok(exe);
        }
    }
    result
}

fn find_package(e: &serde_json::Value) -> Option<(String, String, Option<u64>)> {
    if let Some(arr) = e.as_array() {
        return arr.iter().find_map(find_package);
    }
    let package = e.get("binary").and_then(|b| b.get("package")).or_else(|| e.get("package"))?;
    let link = package.get("link").and_then(|l| l.as_str())?.to_string();
    let checksum = package.get("checksum").and_then(|c| c.as_str())?.trim().to_ascii_lowercase();
    if checksum.len() != 64 || !checksum.chars().all(|c| c.is_ascii_hexdigit()) { return None; }
    Some((link, checksum, package.get("size").and_then(|s| s.as_u64())))
}

fn unpack_archive(archive_path: &Path, dest: &Path) -> Result<(), String> {
    if archive_path.to_string_lossy().ends_with(".tar.gz") {
        untar_gz_all(archive_path, dest)
    } else {
        unzip_all(archive_path, dest)
    }
}

#[cfg(unix)]
fn untar_gz_all(archive_path: &Path, dest: &Path) -> Result<(), String> {
    let file = std::fs::File::open(archive_path).map_err(|e| e.to_string())?;
    let decoder = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);
    let mut total = 0u64;
    for entry in archive.entries().map_err(|e| e.to_string())? {
        let mut entry = entry.map_err(|e| e.to_string())?;
        total = total.checked_add(entry.size()).ok_or("архив Java слишком большой")?;
        if total > 2 * 1024 * 1024 * 1024 { return Err("архив Java слишком большой".into()); }
        let path = entry.path().map_err(|e| e.to_string())?.into_owned();
        if path.as_os_str().is_empty() { continue; }
        // unpack_in не даёт записи выйти за пределы staging-каталога и
        // сохраняет права доступа, включая исполняемость bin/java.
        if !entry.unpack_in(dest).map_err(|e| e.to_string())? {
            return Err(format!("небезопасный путь в архиве Java: {}", path.display()));
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn untar_gz_all(_archive_path: &Path, _dest: &Path) -> Result<(), String> {
    Err("tar.gz-архив Java поддерживается только в Linux и macOS".into())
}

fn unzip_all(zip_path: &Path, dest: &Path) -> Result<(), String> {
    let file = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let mut total = 0u64;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        total = total.checked_add(entry.size()).ok_or("архив Java слишком большой")?;
        if total > 2 * 1024 * 1024 * 1024 { return Err("архив Java слишком большой".into()); }
        // mangled_name отбрасывает .., абсолютные пути и префиксы дисков.
        let out_path = dest.join(entry.mangled_name());
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
        } else {
            if let Some(p) = out_path.parent() { std::fs::create_dir_all(p).map_err(|e| e.to_string())?; }
            let mut out = std::fs::File::create(&out_path).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            if let Some(mode) = entry.unix_mode() {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&out_path, std::fs::Permissions::from_mode(mode & 0o777));
            }
        }
    }
    Ok(())
}

fn make_java_executable(root: &Path) {
    #[cfg(unix)]
    {
        if let Some(exe) = find_java_exe(root) {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755));
        }
    }
    #[cfg(not(unix))]
    let _ = root;
}

fn find_java_exe(root: &Path) -> Option<PathBuf> {
    fn search(root: &Path, depth: usize) -> Option<PathBuf> {
        // Windows: bin/java.exe; Linux: bin/java; macOS: Contents/Home/bin/java
        // находится рекурсией по подкаталогам.
        for c in ["bin/java.exe", "bin/javaw.exe", "bin/java"] {
            let f = root.join(c);
            if f.is_file() { return Some(f); }
        }
        if depth >= 8 { return None; }
        let mut subs: Vec<_> = std::fs::read_dir(root)
            .ok()?
            .flatten()
            .map(|e| e.path())
            // is_dir() следует за симлинками: в macOS-раскладках JRE часть
            // каталогов может быть симлинками. Глубина ограничена от циклов.
            .filter(|p| p.is_dir())
            .collect();
        subs.sort();
        subs.iter().find_map(|p| search(p, depth + 1))
    }
    search(root, 0)
}

fn parse_java_major(text: &str) -> i32 {
    if let Some(c) = Regex::new(r#"version\s+"1\.(\d+)"#).unwrap().captures(text) {
        if let Ok(v) = c[1].parse() { return v; }
    }
    Regex::new(r#"version\s+"(\d+)"#).unwrap().captures(text)
        .and_then(|c| c[1].parse().ok()).unwrap_or(0)
}

/// Major-версия установленного java.exe через `java -version`. 0 = не удалось определить.
pub async fn get_installed_major(java_path: &Path) -> i32 {
    let mut command = tokio::process::Command::new(java_path);
    command.arg("-version").stdin(std::process::Stdio::null()).kill_on_drop(true);
    let out = tokio::time::timeout(std::time::Duration::from_secs(10), command.output()).await;
    let Ok(Ok(out)) = out else { return 0 };
    parse_java_major(&format!("{}\n{}", String::from_utf8_lossy(&out.stderr), String::from_utf8_lossy(&out.stdout)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn java_major_uses_parent_profile_and_new_versioning() {
        let profiles = vec![
            serde_json::json!({"id": "fabric-loader-0.20.1-26.4", "inheritsFrom": "26.4"}),
            serde_json::json!({"id": "26.4", "javaVersion": {"majorVersion": 25}}),
        ];
        assert_eq!(java_major_from_profiles(&profiles), Some(25));
        assert_eq!(mc_version_from_launch_id("fabric-loader-0.20.1-26.4"), "26.4");
        assert_eq!(major_for_mc("26.4"), 25);
        assert_eq!(major_for_mc("1.21.11"), 21);
        assert_eq!(major_for_mc("1.20.4"), 17);
        assert_eq!(major_for_mc("1.16.5"), 8);
        assert_eq!(major_for_mc("b1.7.3"), 8);
        assert_eq!(major_for_mc("1.17.1"), 16);
        assert_eq!(major_for_mc("1.18.2"), 17);
        assert_eq!(major_for_mc("1.20.5"), 21);
        assert_eq!(major_for_mc("1.20.5-rc1"), 21);
        assert_eq!(major_for_mc("21w19a"), 16);
        assert_eq!(major_for_mc("21w37a"), 17);
        assert_eq!(major_for_mc("24w13a"), 17);
        assert_eq!(major_for_mc("24w14a"), 21);
        assert_eq!(major_for_mc("23w31a"), 17);
        assert_eq!(mc_version_from_launch_id("fabric-loader-0.15.0-24w14a"), "24w14a");
    }
    #[test]
    fn parses_real_java_version_output() {
        assert_eq!(parse_java_major("openjdk version \"21.0.5\" 2024-10-15"), 21);
        assert_eq!(parse_java_major("openjdk version \"1.8.0_422\""), 8);
        assert_eq!(parse_java_major("openjdk version \"17\""), 17);
    }
    #[test]
    fn adoptium_package_requires_checksum() {
        let sha = "a".repeat(64);
        let v = serde_json::json!([{"binary": {"package": {"link": "https://x/jre.zip", "checksum": sha, "size": 5}, "installer": {"link": "https://x/jre.msi"}}}]);
        assert_eq!(find_package(&v).unwrap().0, "https://x/jre.zip");
        assert!(find_package(&serde_json::json!([{"binary": {"package": {"link": "https://x/jre.zip"}}}])).is_none());
    }
}
