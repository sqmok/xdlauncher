//! Установщики: vanilla, fabric, forge, neoforge, optifine (порты *Installer.cs).

use crate::constants::*;
use crate::java;
use crate::libraries;
use crate::net;
use crate::paths::{self, AppConfig};
use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub type Log = Arc<dyn Fn(String) + Send + Sync>;

// ---------- Vanilla ----------

pub async fn release_versions() -> Result<Vec<String>, String> {
    let root = net::get_json(MOJANG_MANIFEST, 30).await?;
    let mut result = Vec::new();
    if let Some(versions) = root.get("versions").and_then(|v| v.as_array()) {
        for v in versions {
            if v.get("type").and_then(|t| t.as_str()) == Some("release") {
                if let Some(id) = v.get("id").and_then(|i| i.as_str()) {
                    if libraries::valid_version_id(id) { result.push(id.to_string()); }
                }
            }
        }
    }
    Ok(result)
}

async fn version_json_url(version_id: &str) -> Result<String, String> {
    let root = net::get_json(MOJANG_MANIFEST, 30).await?;
    if let Some(versions) = root.get("versions").and_then(|v| v.as_array()) {
        for v in versions {
            if v.get("id").and_then(|i| i.as_str()) == Some(version_id) {
                if let Some(url) = v.get("url").and_then(|u| u.as_str()) { return Ok(url.to_string()); }
            }
        }
    }
    Err(format!("версия {version_id} не найдена в манифесте"))
}

pub async fn install_vanilla(cfg: &AppConfig, version_id: &str, log: Log) -> Result<(), String> {
    libraries::validate_version_id(version_id, "id версии Minecraft")?;
    let vjson_url = net::meta_url(cfg, &version_json_url(version_id).await?);
    let vjson = net::get_json(&vjson_url, 120).await?;
    if vjson.get("id").and_then(|v| v.as_str()) != Some(version_id) {
        return Err(format!("манифест вернул профиль другой версии вместо {version_id}"));
    }
    let client = vjson.get("downloads").and_then(|d| d.get("client"))
        .ok_or_else(|| format!("в профиле версии {version_id} нет ссылки на jar игры"))?;
    let url = client.get("url").and_then(|u| u.as_str()).unwrap_or("");
    if url.is_empty() { return Err(format!("в профиле версии {version_id} нет ссылки на jar игры")); }
    write_version_json(version_id, &vjson)?;
    log(format!("версия {version_id}: скачиваю jar..."));
    libraries::download_verified(&net::client_jar_url(cfg, version_id, url), &paths::version_jar_path(version_id), 600,
        client.get("size").and_then(|s| s.as_u64()), libraries::expected_hash(client)).await?;
    log("скачиваю ресурсы...".into());
    libraries::install_assets(cfg, &vjson, &log).await?;
    log("скачиваю библиотеки...".into());
    libraries::download_version_libraries(cfg, &vjson, &log).await?;
    log("распаковываю natives...".into());
    libraries::extract_natives(&vjson, version_id)?;
    Ok(())
}

// ---------- Fabric ----------

fn fabric_meta(cfg: &AppConfig, path: &str) -> String {
    format!("{}{path}", if net::is_ru(cfg) { FABRIC_META_MIRROR } else { FABRIC_META })
}

async fn fabric_get_json(cfg: &AppConfig, path: &str) -> Option<Value> {
    if let Some(json) = net::try_get_json(&fabric_meta(cfg, path), 30).await { return Some(json); }
    if net::is_ru(cfg) { return net::try_get_json(&format!("{FABRIC_META}{path}"), 30).await; }
    None
}

pub async fn fabric_supported(cfg: &AppConfig, mc: &str) -> bool {
    libraries::valid_version_id(mc)
        && fabric_get_json(cfg, &format!("/versions/loader/{mc}")).await
            .and_then(|r| r.as_array().map(|a| !a.is_empty())).unwrap_or(false)
}

fn fabric_profile_paths(mc: &str, loader_ver: &str, inter_ver: &str) -> Vec<String> {
    let without = format!("/versions/loader/{mc}/{loader_ver}/profile/json");
    if inter_ver == "0.0.0" || !libraries::valid_version_id(inter_ver) { return vec![without]; }
    vec![format!("/versions/loader/{mc}/{loader_ver}/{inter_ver}/profile/json"), without]
}

fn version_key(v: &str) -> Vec<i64> {
    v.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).map(|p| p.parse().unwrap_or(0)).collect()
}

fn pick_fabric_loader(loaders: &Value) -> Option<String> {
    let items = loaders.as_array()?;
    let entry = |item: &Value| item.get("loader").unwrap_or(item).clone();
    items.iter().map(entry)
        .find(|e| e.get("stable").and_then(|s| s.as_bool()).unwrap_or(false))
        .or_else(|| items.first().map(entry))
        .and_then(|e| e.get("version").and_then(|v| v.as_str()).map(String::from))
}

fn existing_fabric_version(mc: &str) -> Option<String> {
    let suffix = format!("-{mc}");
    let mut found: Vec<String> = Vec::new();
    for e in std::fs::read_dir(paths::versions_dir()).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with("fabric-loader-") && name.ends_with(&suffix) && loader_complete(&name, mc) { found.push(name); }
    }
    found.sort_by_key(|id| version_key(id.trim_start_matches("fabric-loader-").trim_end_matches(suffix.as_str())));
    found.pop()
}

#[cfg(test)]
mod fabric_tests {
    use super::*;
    #[test]
    fn intermediary_paths() {
        assert_eq!(fabric_profile_paths("26.1.2", "0.19.2", "0.0.0"), vec!["/versions/loader/26.1.2/0.19.2/profile/json"]);
        assert_eq!(fabric_profile_paths("1.21.11", "0.19.2", "1.21.11").len(), 2);
        assert_eq!(fabric_profile_paths("26.2", "0.20.1", "../bad").len(), 1);
    }
    #[test]
    fn stable_loader_wins_over_newer_beta() {
        let loaders = serde_json::json!([{"loader": {"version": "0.17.0-beta", "stable": false}}, {"loader": {"version": "0.16.14", "stable": true}}]);
        assert_eq!(pick_fabric_loader(&loaders).as_deref(), Some("0.16.14"));
    }
}

pub async fn install_fabric(cfg: &AppConfig, mc: &str, loader_version: Option<&str>, log: Log) -> Result<String, String> {
    libraries::validate_version_id(mc, "id версии Minecraft")?;
    let requested = loader_version.map(str::trim).filter(|v| !v.is_empty());
    if let Some(v) = requested {
        libraries::validate_version_id(v, "версия Fabric")?;
        let launch_id = format!("fabric-loader-{v}-{mc}");
        // Уже установленный Fabric запускается без сети.
        if profile_valid_for(&launch_id, mc) && vanilla_complete(mc) {
            log(format!("Fabric {mc} уже установлен — пропускаю установку."));
            return Ok(launch_id);
        }
    }
    let loaders = match fabric_get_json(cfg, &format!("/versions/loader/{mc}")).await {
        Some(v) if v.as_array().map(|a| !a.is_empty()).unwrap_or(false) => v,
        _ => {
            if requested.is_none() && vanilla_complete(mc) {
                if let Some(existing) = existing_fabric_version(mc) {
                    log("сеть Fabric недоступна — использую уже установленный Fabric.".into());
                    return Ok(existing);
                }
            }
            return Err(format!("Fabric не поддерживает версию {mc} или его сервер недоступен"));
        }
    };
    let loader_ver = match requested { Some(v) => v.to_string(), None => pick_fabric_loader(&loaders).unwrap_or_default() };
    libraries::validate_version_id(&loader_ver, "версия Fabric")?;
    let launch_id = format!("fabric-loader-{loader_ver}-{mc}");
    if !vanilla_complete(mc) {
        log(format!("предустанавливаю Minecraft {mc} для Fabric..."));
        install_vanilla(cfg, mc, log.clone()).await?;
    }
    if profile_valid_for(&launch_id, mc) { return Ok(launch_id); }
    let intermediates = fabric_get_json(cfg, &format!("/versions/intermediary/{mc}")).await.unwrap_or_else(|| Value::Array(Vec::new()));
    let inter_ver = intermediates.get(0).and_then(|l| l.get("intermediary").unwrap_or(l).get("version")).and_then(|v| v.as_str()).unwrap_or("");
    log(format!("устанавливаю Fabric для {mc} (loader {loader_ver})..."));
    let bases: &[&str] = if net::is_ru(cfg) { &[FABRIC_META_MIRROR, FABRIC_META] } else { &[FABRIC_META] };
    let mut profile_json = None;
    'profile: for path in fabric_profile_paths(mc, &loader_ver, inter_ver) {
        for base in bases {
            if let Some(json) = net::try_get_json(&format!("{base}{path}"), 30).await { profile_json = Some(json); break 'profile; }
        }
    }
    let mut vjson = profile_json.ok_or_else(|| format!("не удалось получить профиль Fabric {loader_ver} для Minecraft {mc}"))?;
    if vjson.get("inheritsFrom").and_then(|v| v.as_str()) != Some(mc) {
        return Err(format!("профиль Fabric {loader_ver} не относится к Minecraft {mc}"));
    }
    if let Some(id) = vjson.get("id").and_then(|v| v.as_str()) {
        if id != launch_id { return Err(format!("профиль Fabric содержит чужой id {id}")); }
    }
    vjson["id"] = Value::String(launch_id.clone());
    write_version_json(&launch_id, &vjson)?;
    if let Some(client) = vjson.get("downloads").and_then(|d| d.get("client")) {
        if let Some(jar_url) = client.get("url").and_then(|u| u.as_str()).filter(|u| !u.is_empty()) {
            libraries::download_verified(jar_url, &paths::version_jar_path(&launch_id), 600,
                client.get("size").and_then(|s| s.as_u64()), libraries::expected_hash(client)).await?;
        }
    }
    log("скачиваю библиотеки Fabric...".into());
    libraries::download_version_libraries(cfg, &vjson, &log).await?;
    libraries::extract_natives(&vjson, &launch_id)?;
    Ok(launch_id)
}

// ---------- Версии загрузчиков для экрана создания ----------

#[derive(Debug, Clone, Serialize)]
pub struct LoaderVersion {
    pub version: String,
    pub stable: bool,
}

fn neoforge_prefix(mc: &str) -> String {
    let parts: Vec<&str> = mc.split('.').collect();
    if parts.first() == Some(&"1") && parts.len() >= 2 {
        format!("{}.{}", parts[1], parts.get(2).copied().unwrap_or("0"))
    } else if parts.len() >= 2 {
        format!("{}.{}", parts[0], parts[1])
    } else {
        mc.to_string()
    }
}

pub async fn loader_versions(cfg: &AppConfig, loader: &str, mc: &str) -> Result<Vec<LoaderVersion>, String> {
    libraries::validate_version_id(mc, "id версии Minecraft")?;
    match loader {
        "fabric" => {
            let list = fabric_get_json(cfg, &format!("/versions/loader/{mc}")).await
                .ok_or_else(|| format!("Fabric не поддерживает версию {mc}"))?;
            let mut result = Vec::new();
            if let Some(items) = list.as_array() {
                for item in items {
                    let entry = item.get("loader").unwrap_or(item);
                    if let Some(version) = entry.get("version").and_then(|v| v.as_str()) {
                        if libraries::valid_version_id(version) {
                            result.push(LoaderVersion {
                                version: version.to_string(),
                                stable: entry.get("stable").and_then(|v| v.as_bool()).unwrap_or(false),
                            });
                        }
                    }
                }
            }
            Ok(result)
        }
        "forge" => {
            let versions = forge_versions(mc).await;
            let promotions = net::try_get_json("https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json", 30).await;
            let recommended = promotions.as_ref().and_then(|p| p.get("promos"))
                .and_then(|p| p.get(format!("{mc}-recommended"))).and_then(|v| v.as_str())
                .map(|build| format!("{mc}-{build}"));
            Ok(versions.into_iter().map(|version| LoaderVersion {
                stable: recommended.as_deref() == Some(version.as_str()),
                version,
            }).collect())
        }
        "neoforge" => {
            let xml = net::try_get_string(NEOFORGE_METADATA_URL, 40).await.ok_or("не удалось получить метаданные NeoForge")?;
            Ok(neoforge_versions_for(&xml, mc).into_iter().map(|version| {
                let lower = version.to_lowercase();
                LoaderVersion { stable: !lower.contains("beta") && !lower.contains("alpha") && !lower.contains("pre"), version }
            }).collect())
        }
        "optifine" => {
            let list = net::try_get_json(&format!("{BMCLAPI_BASE}/optifine/{mc}"), 30).await
                .and_then(|v| v.as_array().cloned()).unwrap_or_default();
            let mut result: Vec<LoaderVersion> = list.iter().filter_map(|v| {
                let of_type = v.get("type").and_then(|t| t.as_str())?;
                let patch = v.get("patch").and_then(|t| t.as_str())?;
                if !libraries::valid_version_id(of_type) || !libraries::valid_version_id(patch) { return None; }
                Some(LoaderVersion { version: format!("{of_type}_{patch}"), stable: !patch.to_lowercase().contains("pre") })
            }).collect();
            result.sort_by(|a, b| optifine_id_rank(&b.version).cmp(&optifine_id_rank(&a.version)));
            Ok(result)
        }
        "vanilla" => Ok(Vec::new()),
        other => Err(format!("неизвестный загрузчик: {other}")),
    }
}

fn neoforge_versions_for(xml: &str, mc: &str) -> Vec<String> {
    let prefix = format!("{}.", neoforge_prefix(mc));
    let mut versions: Vec<String> = parse_versions_xml(xml).into_iter()
        .filter(|v| v.starts_with(&prefix) && libraries::valid_version_id(v)).collect();
    versions.reverse();
    versions
}

pub fn parse_versions_xml(xml: &str) -> Vec<String> {
    regex::Regex::new(r"<version>([^<]+)</version>").unwrap()
        .captures_iter(xml).map(|c| c[1].trim().to_string()).collect()
}

fn compare_build(a: &str, b: &str) -> std::cmp::Ordering {
    version_key(a).cmp(&version_key(b))
}

pub async fn forge_versions(mc: &str) -> Vec<String> {
    if !libraries::valid_version_id(mc) { return Vec::new(); }
    let Some(xml) = net::try_get_string(FORGE_METADATA_URL, 40).await else { return Vec::new() };
    let mut versions: Vec<String> = parse_versions_xml(&xml).into_iter()
        .filter(|v| v.starts_with(&format!("{mc}-")) && libraries::valid_version_id(v)).collect();
    versions.sort_by(|a, b| compare_build(b, a));
    versions
}

pub async fn find_forge_version(mc: &str) -> Option<String> {
    let versions = forge_versions(mc).await;
    // Авто-выбор — recommended-сборка Forge, а не просто самая новая.
    if let Some(build) = net::try_get_json("https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json", 30).await
        .and_then(|p| p.get("promos").and_then(|promos| promos.get(format!("{mc}-recommended"))).and_then(|v| v.as_str()).map(String::from))
    {
        let recommended = format!("{mc}-{build}");
        if versions.contains(&recommended) { return Some(recommended); }
    }
    versions.into_iter().next()
}

// ---------- Валидация профилей ----------

fn read_profile(id: &str) -> Option<Value> {
    if !libraries::valid_version_id(id) { return None; }
    let profile: Value = serde_json::from_str(&std::fs::read_to_string(paths::version_json_path(id)).ok()?).ok()?;
    if !profile.is_object() || profile.get("id").and_then(|v| v.as_str()) != Some(id) { return None; }
    if let Some(parent) = profile.get("inheritsFrom") {
        if !parent.as_str().map(libraries::valid_version_id).unwrap_or(false) { return None; }
    }
    Some(profile)
}

pub fn version_profile_valid(id: &str) -> bool {
    read_profile(id).map(|p| p.get("mainClass").and_then(|v| v.as_str()).map(|s| !s.is_empty()).unwrap_or(false)).unwrap_or(false)
}

/// Профиль загрузчика пригоден только для той Minecraft, для которой создан.
fn profile_valid_for(id: &str, mc: &str) -> bool {
    read_profile(id).map(|p| {
        p.get("inheritsFrom").and_then(|v| v.as_str()) == Some(mc)
            && p.get("mainClass").and_then(|v| v.as_str()).map(|s| !s.is_empty()).unwrap_or(false)
    }).unwrap_or(false)
}

fn loader_complete(id: &str, mc: &str) -> bool {
    profile_valid_for(id, mc)
        && read_profile(id).map(|p| libraries::profile_libraries_present(&p)).unwrap_or(false)
}

pub fn vanilla_complete(mc: &str) -> bool {
    let Some(profile) = read_profile(mc) else { return false };
    if profile.get("inheritsFrom").is_some()
        || profile.get("mainClass").and_then(|v| v.as_str()).map(|s| s.is_empty()).unwrap_or(true)
    { return false; }
    let Some(client) = profile.get("downloads").and_then(|d| d.get("client")) else { return false };
    libraries::downloaded_file_valid_hash(&paths::version_jar_path(mc),
        client.get("size").and_then(|s| s.as_u64()), libraries::expected_hash(client))
}

fn write_version_json(launch_id: &str, vjson: &Value) -> Result<(), String> {
    libraries::validate_version_id(launch_id, "id версии")?;
    let dir = paths::versions_dir().join(launch_id);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let text = serde_json::to_string_pretty(vjson).map_err(|e| e.to_string())?;
    let dest = dir.join(format!("{launch_id}.json"));
    let tmp = net::temp_path_for(&dest);
    let result = std::fs::write(&tmp, text).map_err(|e| e.to_string())
        .and_then(|_| net::replace_file(&tmp, &dest));
    if result.is_err() { let _ = std::fs::remove_file(&tmp); }
    result
}

fn safe_zip_relative(name: &str) -> Option<PathBuf> {
    if name.contains('\\') || name.contains(':') || name.starts_with('/') || name.chars().any(|c| c.is_control()) { return None; }
    let mut out = PathBuf::new();
    for part in name.split('/') {
        if part.is_empty() || part == "." || part == ".." { return None; }
        out.push(part);
    }
    Some(out)
}

fn read_zip_entry(zip: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Result<String, String> {
    let mut entry = zip.by_name(name).map_err(|e| format!("нет файла {name} в установщике: {e}"))?;
    if entry.size() > 32 * 1024 * 1024 { return Err(format!("файл {name} в установщике слишком большой")); }
    let mut text = String::new();
    std::io::Read::read_to_string(&mut entry, &mut text).map_err(|e| e.to_string())?;
    Ok(text)
}

// ---------- Forge / NeoForge ----------
// Современные установщики нельзя свести к скачиванию библиотек из version.json:
// processors/data генерируют patched client и остальные артефакты с пустым url.
// Поэтому профиль с processors ставит сам официальный installer в headless-режиме,
// а результат потом проверяется так же строго, как обычная установка.

fn existing_loader_version(mc: &str, kind: &str) -> Option<String> {
    let mut found: Vec<String> = Vec::new();
    for e in std::fs::read_dir(paths::versions_dir()).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let matches = match kind {
            "forge" => name.to_ascii_lowercase().contains("forge") && !name.to_ascii_lowercase().contains("neoforge"),
            "neoforge" => name.starts_with("neoforge-"),
            _ => false,
        };
        if matches && loader_complete(&name, mc) { found.push(name); }
    }
    found.sort_by_key(|id| version_key(id));
    found.pop()
}

/// Maven-репозитории Forge/NeoForge публикуют .sha1 рядом с installer-jar:
/// скачанный установщик сверяется с ним, а не только проверяется как ZIP.
async fn download_installer(url: &str, tmp: &Path) -> Result<(), String> {
    let hash = net::try_get_string(&format!("{url}.sha1"), 30).await
        .and_then(|t| t.split_whitespace().next().map(|s| s.to_ascii_lowercase()))
        .filter(|h| h.len() == 40 && h.chars().all(|c| c.is_ascii_hexdigit()));
    // Installer запускается как код, поэтому без опубликованного Maven
    // SHA-1 установка не продолжается даже по HTTPS.
    let Some(hash) = hash else {
        return Err("не удалось получить SHA-1 установщика загрузчика — установка отменена".into());
    };
    libraries::download_verified(url, tmp, 900, None, Some(&hash)).await
}

pub async fn install_forge(cfg: &AppConfig, mc: &str, forge_ver: Option<&str>, log: Log) -> Result<String, String> {
    libraries::validate_version_id(mc, "id версии Minecraft")?;
    let forge_ver = match forge_ver.map(str::trim).filter(|v| !v.is_empty()) {
        Some(v) => v.to_string(),
        None => match find_forge_version(mc).await {
            Some(v) => v,
            None => {
                if let Some(existing) = existing_loader_version(mc, "forge") {
                    log("сеть Forge недоступна — использую уже установленный Forge.".into());
                    return Ok(existing);
                }
                return Err(format!("Forge недоступен для версии {mc}"));
            }
        },
    };
    libraries::validate_version_id(&forge_ver, "версия Forge")?;
    let Some(build) = forge_ver.strip_prefix(&format!("{mc}-")) else {
        return Err(format!("Forge {forge_ver} не подходит для Minecraft {mc}"));
    };
    for candidate in [format!("{mc}-forge-{build}"), format!("forge-{forge_ver}")] {
        if loader_complete(&candidate, mc) {
            log(format!("Forge {forge_ver} уже установлен — пропускаю установку."));
            return Ok(candidate);
        }
    }
    if !vanilla_complete(mc) { install_vanilla(cfg, mc, log.clone()).await?; }
    let url = format!("{FORGE_MAVEN_BASE}net/minecraftforge/forge/{forge_ver}/forge-{forge_ver}-installer.jar");
    let tmp = std::env::temp_dir().join(format!("xd-forge-{}.jar", net::unique_suffix()));
    log(format!("скачиваю установщик Forge {forge_ver}..."));
    let result = async {
        download_installer(&url, &tmp).await?;
        install_from_installer_zip(cfg, &tmp, mc, log.clone()).await
    }.await;
    let _ = std::fs::remove_file(&tmp);
    result
}

pub async fn install_neoforge(cfg: &AppConfig, mc: &str, loader_version: Option<&str>, log: Log) -> Result<String, String> {
    libraries::validate_version_id(mc, "id версии Minecraft")?;
    let ver = match loader_version.map(str::trim).filter(|v| !v.is_empty()) {
        Some(v) => v.to_string(),
        None => {
            let xml = match net::try_get_string(NEOFORGE_METADATA_URL, 40).await {
                Some(xml) => xml,
                None => {
                    if let Some(existing) = existing_loader_version(mc, "neoforge") {
                        log("сеть NeoForge недоступна — использую уже установленный NeoForge.".into());
                        return Ok(existing);
                    }
                    return Err("не удалось получить метаданные NeoForge".into());
                }
            };
            // Фильтр по Minecraft до выбора: раньше брались 15 самых новых версий
            // вообще, и для не самой новой Minecraft совместимой там могло не быть.
            let versions = neoforge_versions_for(&xml, mc);
            versions.iter()
                .find(|v| { let l = v.to_lowercase(); !l.contains("beta") && !l.contains("alpha") && !l.contains("pre") })
                .or_else(|| versions.first())
                .cloned()
                .ok_or_else(|| format!("NeoForge не поддерживает {mc} — попробуйте версию 1.20.2 и новее (для 1.20.1 нужен Forge)"))?
        }
    };
    libraries::validate_version_id(&ver, "версия NeoForge")?;
    if !ver.starts_with(&format!("{}.", neoforge_prefix(mc))) {
        return Err(format!("NeoForge {ver} не подходит для Minecraft {mc}"));
    }
    let candidate = format!("neoforge-{ver}");
    if loader_complete(&candidate, mc) {
        log(format!("NeoForge {ver} уже установлен — пропускаю установку."));
        return Ok(candidate);
    }
    if !vanilla_complete(mc) { install_vanilla(cfg, mc, log.clone()).await?; }
    let url = format!("{NEOFORGE_BASE}net/neoforged/neoforge/{ver}/neoforge-{ver}-installer.jar");
    let tmp = std::env::temp_dir().join(format!("xd-neoforge-{}.jar", net::unique_suffix()));
    log(format!("скачиваю установщик NeoForge {ver}..."));
    let result = async {
        download_installer(&url, &tmp).await?;
        install_from_installer_zip(cfg, &tmp, mc, log.clone()).await
    }.await;
    let _ = std::fs::remove_file(&tmp);
    result
}

fn installer_version_json(zip: &mut zip::ZipArchive<std::fs::File>, profile: &Value) -> Result<Value, String> {
    if let Some(vi) = profile.get("versionInfo").filter(|v| v.is_object()) { return Ok(vi.clone()); }
    if let Some(vj) = profile.get("versionJson").filter(|v| v.is_object()) { return Ok(vj.clone()); }
    let entry = profile.get("json").and_then(|v| v.as_str())
        .or_else(|| profile.get("versionJson").and_then(|v| v.as_str()))
        .unwrap_or("/version.json");
    let entry = entry.trim_start_matches('/');
    if safe_zip_relative(entry).is_none() { return Err(format!("некорректный путь профиля в установщике: {entry}")); }
    let text = read_zip_entry(zip, entry)?;
    serde_json::from_str(&text).map_err(|e| format!("профиль {entry} в установщике повреждён: {e}"))
}

fn extract_installer_maven(zip: &mut zip::ZipArchive<std::fs::File>) -> Result<(), String> {
    use std::io::Read as _;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name().to_string();
        let Some(rel_name) = name.strip_prefix("maven/") else { continue };
        if entry.is_dir() || rel_name.is_empty() { continue; }
        let rel = safe_zip_relative(rel_name).ok_or_else(|| format!("небезопасный путь в установщике: {name}"))?;
        if entry.size() > 512 * 1024 * 1024 { return Err(format!("файл {name} в установщике слишком большой")); }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        let dest = paths::libraries_dir().join(rel);
        if std::fs::read(&dest).map(|b| b == bytes).unwrap_or(false) { continue; }
        if let Some(parent) = dest.parent() { std::fs::create_dir_all(parent).map_err(|e| e.to_string())?; }
        let tmp = net::temp_path_for(&dest);
        let result = std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())
            .and_then(|_| net::replace_file(&tmp, &dest));
        if result.is_err() { let _ = std::fs::remove_file(&tmp); }
        result?;
    }
    Ok(())
}

async fn installer_java(cfg: &AppConfig, mc: &str, log: Log) -> Result<PathBuf, String> {
    let major = java::get_java_major(mc).await;
    if !cfg.java_auto && !cfg.java_path.trim().is_empty() {
        let manual = PathBuf::from(cfg.java_path.trim());
        if java::get_installed_major(&manual).await == major { return Ok(manual); }
    }
    java::ensure_java(cfg, major, log).await
}

async fn run_official_installer(cfg: &AppConfig, installer: &Path, mc: &str, log: &Log) -> Result<(), String> {
    let java_path = installer_java(cfg, mc, log.clone()).await?;
    std::fs::create_dir_all(paths::mc_dir()).map_err(|e| e.to_string())?;
    // Официальный installer ожидает launcher_profiles.json в папке игры.
    let profiles = paths::mc_dir().join("launcher_profiles.json");
    if let Ok(mut f) = std::fs::OpenOptions::new().write(true).create_new(true).open(&profiles) {
        use std::io::Write as _;
        let _ = f.write_all(b"{\"profiles\":{},\"settings\":{},\"version\":3}");
    }
    log("запускаю официальный установщик загрузчика (processors могут занять несколько минут)...".into());
    let mut command = tokio::process::Command::new(&java_path);
    command.arg("-jar").arg(installer).arg("--installClient").arg(paths::mc_dir())
        .stdin(std::process::Stdio::null()).kill_on_drop(true);
    let out = match tokio::time::timeout(std::time::Duration::from_secs(1800), command.output()).await {
        Ok(result) => result.map_err(|e| format!("не удалось запустить установщик загрузчика: {e}"))?,
        Err(_) => return Err("официальный установщик загрузчика не завершился за 30 минут".into()),
    };
    let text = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let lines: Vec<&str> = text.lines().map(str::trim_end).filter(|l| !l.is_empty()).collect();
    let tail = &lines[lines.len().saturating_sub(80)..];
    for line in tail { log(format!("[установщик] {line}")); }
    if !out.status.success() {
        return Err(format!("официальный установщик загрузчика завершился с кодом {}: {}",
            out.status.code().unwrap_or(-1), tail.last().copied().unwrap_or("без вывода")));
    }
    Ok(())
}

async fn install_from_installer_zip(cfg: &AppConfig, installer: &Path, mc: &str, log: Log) -> Result<String, String> {
    let (profile, vjson) = {
        let file = std::fs::File::open(installer).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
        let profile_text = read_zip_entry(&mut zip, "install_profile.json")?;
        let profile: Value = serde_json::from_str(&profile_text).map_err(|e| format!("install_profile.json повреждён: {e}"))?;
        let vjson = installer_version_json(&mut zip, &profile)?;
        (profile, vjson)
    };
    if let Some(mcv) = profile.get("minecraft").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
        if mcv != mc { return Err(format!("установщик предназначен для Minecraft {mcv}, а не {mc}")); }
    }
    let launch_id = vjson.get("id").and_then(|v| v.as_str())
        .ok_or("в профиле установщика нет id версии")?.to_string();
    libraries::validate_version_id(&launch_id, "id версии загрузчика")?;
    if vjson.get("inheritsFrom").and_then(|v| v.as_str()) != Some(mc) {
        return Err(format!("профиль {launch_id} не наследует Minecraft {mc}"));
    }
    if loader_complete(&launch_id, mc) { return Ok(launch_id); }
    let has_processors = profile.get("processors").and_then(|p| p.as_array()).map(|a| !a.is_empty()).unwrap_or(false);
    if has_processors {
        run_official_installer(cfg, installer, mc, &log).await?;
    } else {
        // Старый Forge без processors: библиотеки лежат в maven/ внутри
        // installer-jar и/или скачиваются по url из профиля.
        {
            let file = std::fs::File::open(installer).map_err(|e| e.to_string())?;
            let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
            extract_installer_maven(&mut zip)?;
        }
        write_version_json(&launch_id, &vjson)?;
        if let Some(client) = vjson.get("downloads").and_then(|d| d.get("client")) {
            if let Some(u) = client.get("url").and_then(|u| u.as_str()).filter(|u| !u.is_empty()) {
                libraries::download_verified(u, &paths::version_jar_path(&launch_id), 600,
                    client.get("size").and_then(|s| s.as_u64()), libraries::expected_hash(client)).await?;
            }
        }
    }
    if !profile_valid_for(&launch_id, mc) {
        return Err(format!("установщик не создал корректный профиль {launch_id} для Minecraft {mc}"));
    }
    let installed = read_profile(&launch_id).ok_or_else(|| format!("профиль {launch_id} отсутствует после установки"))?;
    log("проверяю библиотеки загрузчика...".into());
    // Строгий режим: generated-артефакт с пустым url обязан существовать и быть целым.
    libraries::download_version_libraries(cfg, &installed, &log).await?;
    libraries::extract_natives(&installed, &launch_id)?;
    if !loader_complete(&launch_id, mc) {
        return Err(format!("установка {launch_id} неполная: не хватает библиотек загрузчика"));
    }
    Ok(launch_id)
}

#[cfg(test)]
mod installer_tests {
    use super::*;
    #[test]
    fn neoforge_versions_are_filtered_by_minecraft_first() {
        let xml = "<version>20.4.237</version><version>21.1.100</version><version>21.4.1-beta</version><version>21.1.200</version>";
        assert_eq!(neoforge_versions_for(xml, "1.21.1"), vec!["21.1.200", "21.1.100"]);
        assert!(neoforge_versions_for(xml, "1.20.1").is_empty());
    }
    #[test]
    fn zip_paths_reject_traversal() {
        assert!(safe_zip_relative("net/minecraftforge/forge.jar").is_some());
        for bad in ["../evil.jar", "a/../../evil", "..\\evil", "/abs.jar", "C:/evil.jar"] {
            assert!(safe_zip_relative(bad).is_none(), "{bad}");
        }
    }
}

// ---------- OptiFine ----------
// Отдельная версия в versions/<mc>-OptiFine_<type>_<patch>, как в Legacy Launcher:
// без Forge и без папки mods. OptiFine-jar лежит как jar этой версии, запуск —
// через LaunchWrapper с твикером optifine.OptiFineTweaker, vanilla наследуется.

fn optifine_type_rank(t: &str) -> i64 {
    match t { "HD_U" => 3, "HD" => 2, _ => 1 }
}

fn optifine_patch_rank(patch: &str) -> (bool, String, i64) {
    let stable = !patch.to_lowercase().contains("pre");
    let prefix: String = patch.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    let number: String = patch.chars().skip(prefix.len()).take_while(|c| c.is_ascii_digit()).collect();
    (stable, prefix, number.parse().unwrap_or(0))
}

fn optifine_id_rank(type_patch: &str) -> (i64, (bool, String, i64)) {
    let (of_type, patch) = type_patch.rsplit_once('_').unwrap_or(("", type_patch));
    (optifine_type_rank(of_type), optifine_patch_rank(patch))
}

fn optifine_parts(launch_id: &str) -> Option<(String, String, String)> {
    let (mc, rest) = launch_id.split_once("-OptiFine_")?;
    let (of_type, patch) = rest.rsplit_once('_')?;
    if [mc, of_type, patch].iter().all(|p| libraries::valid_version_id(p)) {
        Some((mc.to_string(), of_type.to_string(), patch.to_string()))
    } else { None }
}

fn optifine_jar_valid(path: &Path) -> bool {
    std::fs::File::open(path).ok()
        .and_then(|f| zip::ZipArchive::new(f).ok())
        .map(|mut z| z.by_name("optifine/OptiFineTweaker.class").is_ok())
        .unwrap_or(false)
}

fn existing_optifine_version(mc: &str) -> Option<String> {
    let prefix = format!("{mc}-OptiFine_");
    let mut found: Vec<String> = Vec::new();
    for e in std::fs::read_dir(paths::versions_dir()).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with(&prefix) && profile_valid_for(&name, mc) && optifine_jar_valid(&paths::version_jar_path(&name)) {
            found.push(name);
        }
    }
    found.sort_by_key(|id| optifine_id_rank(id.trim_start_matches(prefix.as_str())));
    found.pop()
}

fn extract_optifine_launchwrapper(launch_id: &str) -> Result<Option<Value>, String> {
    use std::io::Read as _;
    let jar_path = paths::version_jar_path(launch_id);
    let file = std::fs::File::open(&jar_path)
        .map_err(|e| format!("не удалось открыть OptiFine jar {}: {e}", jar_path.display()))?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|e| format!("некорректный OptiFine jar {}: {e}", jar_path.display()))?;
    let version = {
        let Ok(mut entry) = zip.by_name("launchwrapper-of.txt") else { return Ok(None) };
        let mut text = String::new();
        entry.read_to_string(&mut text).map_err(|e| e.to_string())?;
        text.trim().to_string()
    };
    libraries::validate_version_id(&version, "версия launchwrapper-of в OptiFine")?;
    let entry_name = format!("launchwrapper-of-{version}.jar");
    let bytes = {
        let mut entry = zip.by_name(&entry_name).map_err(|e| format!("в OptiFine отсутствует {entry_name}: {e}"))?;
        if entry.size() > 64 * 1024 * 1024 { return Err("launchwrapper-of в OptiFine слишком большой".into()); }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        bytes
    };
    let rel = format!("optifine/launchwrapper-of/{version}/launchwrapper-of-{version}.jar");
    let dest = paths::libraries_dir().join(&rel);
    if let Some(parent) = dest.parent() { std::fs::create_dir_all(parent).map_err(|e| e.to_string())?; }
    if std::fs::read(&dest).map(|b| b != bytes).unwrap_or(true) {
        let tmp = net::temp_path_for(&dest);
        let result = std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())
            .and_then(|_| net::replace_file(&tmp, &dest));
        if result.is_err() { let _ = std::fs::remove_file(&tmp); }
        result?;
    }
    Ok(Some(serde_json::json!({
        "name": format!("optifine:launchwrapper-of:{version}"),
        "downloads": { "artifact": { "path": rel, "url": "" } }
    })))
}

fn repair_optifine_profile(launch_id: &str, log: &Log) -> Result<(), String> {
    let library = extract_optifine_launchwrapper(launch_id)?;
    let json_path = paths::version_json_path(launch_id);
    let text = std::fs::read_to_string(&json_path)
        .map_err(|e| format!("не удалось прочитать профиль OptiFine {}: {e}", json_path.display()))?;
    let mut vjson: Value = serde_json::from_str(&text)
        .map_err(|e| format!("некорректный профиль OptiFine {}: {e}", json_path.display()))?;
    if !vjson.is_object() { return Err(format!("некорректный профиль OptiFine {}", json_path.display())); }
    let original = vjson.clone();
    if let Some(library) = library {
        let mut libs = vjson.get("libraries").and_then(|l| l.as_array()).cloned().unwrap_or_default();
        libs.retain(|entry| {
            let name = entry.get("name").and_then(|n| n.as_str()).unwrap_or("");
            !name.starts_with("net.minecraft:launchwrapper:") && !name.starts_with("optifine:launchwrapper-of:")
        });
        libs.insert(0, library);
        vjson["libraries"] = Value::Array(libs);
    }
    vjson["mainClass"] = Value::String("net.minecraft.launchwrapper.Launch".into());
    // downloads.client нужен, чтобы ensure_launch_libraries мог восстановить
    // удалённый или повреждённый OptiFine-jar, а не запускать игру без него.
    let has_client = vjson.get("downloads").and_then(|d| d.get("client")).and_then(|c| c.get("url")).and_then(|u| u.as_str()).map(|u| !u.is_empty()).unwrap_or(false);
    if !has_client {
        if let Some((mc, of_type, patch)) = optifine_parts(launch_id) {
            if !vjson.get("downloads").map(|d| d.is_object()).unwrap_or(false) { vjson["downloads"] = serde_json::json!({}); }
            vjson["downloads"]["client"] = serde_json::json!({ "url": format!("{BMCLAPI_BASE}/optifine/{mc}/{of_type}/{patch}") });
        }
    }
    if vjson != original {
        write_version_json(launch_id, &vjson)?;
        log("исправил профиль OptiFine.".into());
    }
    Ok(())
}

pub async fn install_optifine(cfg: &AppConfig, mc: &str, loader_version: Option<&str>, log: Log) -> Result<String, String> {
    libraries::validate_version_id(mc, "id версии Minecraft")?;
    let requested = loader_version.map(str::trim).filter(|v| !v.is_empty());
    if let Some(req) = requested {
        libraries::validate_version_id(req, "версия OptiFine")?;
        let launch_id = format!("{mc}-OptiFine_{req}");
        if profile_valid_for(&launch_id, mc) && optifine_jar_valid(&paths::version_jar_path(&launch_id)) && vanilla_complete(mc) {
            repair_optifine_profile(&launch_id, &log)?;
            log(format!("OptiFine уже установлен как отдельная версия: {launch_id}"));
            return Ok(launch_id);
        }
    }
    // type/patch приходят из внешнего API и попадают в id, URL и пути:
    // записи с '/', '\\' или '..' отбрасываются целиком.
    let versions: Vec<Value> = net::try_get_json(&format!("{BMCLAPI_BASE}/optifine/{mc}"), 30).await
        .and_then(|v| v.as_array().cloned()).unwrap_or_default().into_iter()
        .filter(|v| {
            v.get("type").and_then(|t| t.as_str()).map(libraries::valid_version_id).unwrap_or(false)
                && v.get("patch").and_then(|t| t.as_str()).map(libraries::valid_version_id).unwrap_or(false)
        }).collect();
    if versions.is_empty() {
        if requested.is_none() {
            if let Some(existing) = existing_optifine_version(mc) {
                repair_optifine_profile(&existing, &log)?;
                log(format!("OptiFine уже установлен как отдельная версия: {existing}"));
                return Ok(existing);
            }
        }
        return Err(format!("для Minecraft {mc} нет сборок OptiFine или его сервер недоступен"));
    }
    let best = match requested {
        Some(req) => versions.iter().find(|v| {
            format!("{}_{}", v.get("type").and_then(|t| t.as_str()).unwrap_or(""), v.get("patch").and_then(|t| t.as_str()).unwrap_or("")) == req
        }).ok_or_else(|| format!("для Minecraft {mc} нет сборки OptiFine {req}"))?,
        None => versions.iter().max_by_key(|v| {
            (optifine_type_rank(v.get("type").and_then(|t| t.as_str()).unwrap_or("")),
             optifine_patch_rank(v.get("patch").and_then(|t| t.as_str()).unwrap_or("")))
        }).unwrap(),
    };
    let of_type = best.get("type").and_then(|t| t.as_str()).unwrap().to_string();
    let of_patch = best.get("patch").and_then(|t| t.as_str()).unwrap().to_string();
    let expected_hash = ["sha256", "sha1"].iter().find_map(|key| {
        best.get(key).and_then(|v| v.as_str())
            .filter(|h| (h.len() == 64 || h.len() == 40) && h.chars().all(|c| c.is_ascii_hexdigit()))
            .map(str::to_string)
    });
    let launch_id = format!("{mc}-OptiFine_{of_type}_{of_patch}");
    if !vanilla_complete(mc) {
        log(format!("предустанавливаю Minecraft {mc} для OptiFine..."));
        install_vanilla(cfg, mc, log.clone()).await?;
    }
    if profile_valid_for(&launch_id, mc) && optifine_jar_valid(&paths::version_jar_path(&launch_id)) {
        repair_optifine_profile(&launch_id, &log)?;
        return Ok(launch_id);
    }
    let vanilla = read_profile(mc).ok_or_else(|| format!("профиль Minecraft {mc} отсутствует"))?;
    let dir = paths::versions_dir().join(&launch_id);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let url = format!("{BMCLAPI_BASE}/optifine/{mc}/{of_type}/{of_patch}");
    log(format!("скачиваю OptiFine {of_type} {of_patch} в versions/{launch_id}..."));
    if expected_hash.is_none() {
        // BMCLAPI не публикует хэш OptiFine: не ломаем легитимную установку,
        // но ограничиваемся фиксированным HTTPS-источником и проверкой
        // структуры JAR ниже. Это остаточный риск доверия к зеркалу.
        log("OptiFine: источник не опубликовал хэш, проверяю HTTPS и структуру JAR.".into());
    }
    let tmp = dir.join(format!(".optifine-{}.jar", net::unique_suffix()));
    let download_result = async {
        libraries::download_verified(&url, &tmp, 900, None, expected_hash.as_deref()).await?;
        if !optifine_jar_valid(&tmp) {
            return Err("скачанный OptiFine не содержит optifine.OptiFineTweaker — файл повреждён или это не OptiFine".to_string());
        }
        net::replace_file(&tmp, &paths::version_jar_path(&launch_id))
    }.await;
    if download_result.is_err() { let _ = std::fs::remove_file(&tmp); }
    download_result?;
    let launchwrapper_library = extract_optifine_launchwrapper(&launch_id)?.unwrap_or_else(|| serde_json::json!({
        "name": "net.minecraft:launchwrapper:1.12",
        "downloads": { "artifact": {
            "path": "net/minecraft/launchwrapper/1.12/launchwrapper-1.12.jar",
            "url": "https://libraries.minecraft.net/net/minecraft/launchwrapper/1.12/launchwrapper-1.12.jar"
        } }
    }));
    let mut vjson = serde_json::json!({
        "id": launch_id,
        "inheritsFrom": mc,
        "mainClass": "net.minecraft.launchwrapper.Launch",
        "type": "release",
        "downloads": { "client": { "url": url } },
        "libraries": [launchwrapper_library]
    });
    if let Some(java_version) = vanilla.get("javaVersion") { vjson["javaVersion"] = java_version.clone(); }
    if vanilla.get("arguments").is_some() {
        vjson["arguments"] = serde_json::json!({ "game": ["--tweakClass", "optifine.OptiFineTweaker"] });
    } else if let Some(legacy) = vanilla.get("minecraftArguments").and_then(|v| v.as_str()) {
        vjson["minecraftArguments"] = Value::String(format!("{legacy} --tweakClass optifine.OptiFineTweaker"));
    } else {
        vjson["arguments"] = serde_json::json!({ "game": ["--tweakClass", "optifine.OptiFineTweaker"] });
    }
    write_version_json(&launch_id, &vjson)?;
    log("скачиваю библиотеки OptiFine...".into());
    libraries::download_version_libraries(cfg, &vjson, &log).await?;
    libraries::extract_natives(&vjson, &launch_id)?;
    log(format!("OptiFine установлен как отдельная версия: {launch_id}"));
    Ok(launch_id)
}

// ---------- authlib-injector ----------

pub async fn ensure_authlib() -> Result<PathBuf, String> {
    let path = paths::authlib_path();
    let local_ok = libraries::is_valid_zip_file(&path);
    let Some(meta) = net::try_get_json(AUTHLIB_META, 15).await else {
        // Офлайн допустим уже целый jar, но не его отсутствие.
        return if local_ok { Ok(path) } else { Err("не удалось получить authlib-injector: нет сети и нет локальной копии".into()) };
    };
    let hash = meta.get("checksums").and_then(|c| c.get("sha256")).and_then(|h| h.as_str())
        .or_else(|| meta.get("sha256").and_then(|h| h.as_str()))
        .filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()));
    if local_ok && hash.map(|h| net::file_hash_matches(&path, h)).unwrap_or(false) { return Ok(path); }
    let Some(hash) = hash else {
        // Уже установленную локальную копию не ломаем, но новую без
        // опубликованного SHA-256 не скачиваем и не подменяем.
        return if local_ok {
            Ok(path)
        } else {
            Err("authlib-injector не опубликовал SHA-256 — скачивание без проверки отменено".into())
        };
    };
    let url = meta.get("download_url").and_then(|u| u.as_str())
        .ok_or("не удалось найти ссылку authlib-injector")?;
    if !url.starts_with("https://") { return Err("authlib-injector вернул не-HTTPS ссылку".into()); }
    libraries::download_verified(url, &path, 600, None, Some(hash)).await?;
    Ok(path)
}

#[cfg(test)]
mod optifine_tests {
    use super::*;
    #[test]
    fn optifine_ranking_uses_type_then_patch() {
        assert!(optifine_id_rank("HD_U_G5") > optifine_id_rank("HD_Z9"));
        assert!(optifine_id_rank("HD_U_J1") > optifine_id_rank("HD_U_I7"));
        assert_eq!(optifine_parts("1.20.1-OptiFine_HD_U_I7"), Some(("1.20.1".into(), "HD_U".into(), "I7".into())));
        assert!(optifine_parts("1.20.1-OptiFine_.._I7").is_none());
    }
}
