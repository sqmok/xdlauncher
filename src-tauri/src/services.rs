//! Modrinth API + xdaccount API (порты Modrinth.cs, XdApi.cs).

use crate::constants::*;
use crate::instances;
use crate::net;
use crate::paths;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModrinthHit {
    pub project_id: String,
    pub title: String,
    pub description: String,
    pub downloads: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModrinthFile {
    pub url: String,
    pub filename: String,
    pub primary: bool,
    #[serde(default)]
    pub size: i64,
    #[serde(default)]
    pub sha512: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModrinthDependency {
    #[serde(default)]
    pub version_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    pub dependency_type: String,
    #[serde(default)]
    pub file_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModrinthVersion {
    pub id: String,
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version_number: String,
    #[serde(default)]
    pub version_type: String,
    #[serde(default)]
    pub changelog: Option<String>,
    #[serde(default)]
    pub date_published: String,
    #[serde(default)]
    pub downloads: i64,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub files: Vec<ModrinthFile>,
    #[serde(default)]
    pub dependencies: Vec<ModrinthDependency>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModItem {
    pub id: i64,
    pub name: String,
    pub owner: String,
    pub mc_version: String,
    pub loader: String,
    pub downloads: i64,
    pub filename: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryItem {
    pub id: i64,
    pub name: String,
    pub owner: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileData {
    pub username: String,
    pub is_admin: bool,
    pub bio: String,
    pub avatar: Option<String>,
    pub friends: Vec<String>,
    pub friend_status: String,
    pub is_self: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModpackResult {
    pub name: String,
    pub mc_version: String,
    pub loader: String,
    pub files: usize,
    pub errors: Vec<String>,
}

pub async fn modrinth_search(
    query: &str,
    project_type: &str,
    game_version: &str,
    loader: &str,
    limit: usize,
) -> Result<Vec<ModrinthHit>, String> {
    let mut facets: Vec<Vec<String>> = vec![vec![format!("project_type:{project_type}")]];
    if !game_version.is_empty() {
        facets.push(vec![format!("versions:{game_version}")]);
    }
    if project_type == "mod" && !loader.is_empty() {
        facets.push(vec![format!("categories:{}", loader.to_lowercase())]);
    }
    let url = format!(
        "https://api.modrinth.com/v2/search?query={}&facets={}&index=relevance&limit={}",
        urlencoding(query),
        urlencoding(&serde_json::to_string(&facets).unwrap_or_default()),
        limit.min(100)
    );
    let r = net::get_json(&url, 40).await?;
    let mut result = Vec::new();
    if let Some(hits) = r.get("hits").and_then(|h| h.as_array()) {
        for h in hits {
            let description = h.get("description").and_then(|d| d.as_str()).unwrap_or("");
            result.push(ModrinthHit {
                project_id: h.get("project_id").and_then(|v| v.as_str()).unwrap_or("").into(),
                title: h.get("title").and_then(|v| v.as_str()).unwrap_or("?").into(),
                description: description.chars().take(55).collect(),
                downloads: h.get("downloads").and_then(|v| v.as_i64()).unwrap_or(0),
            });
        }
    }
    Ok(result)
}

pub async fn modrinth_game_versions() -> Result<Vec<String>, String> {
    let r = net::get_json("https://api.modrinth.com/v2/tag/game_version", 30).await?;
    let mut items: Vec<(String, String, i32)> = Vec::new();
    if let Some(arr) = r.as_array() {
        for v in arr {
            let ver = v.get("version").and_then(|v| v.as_str()).unwrap_or("");
            if ver.is_empty() { continue; }
            let ty = v.get("version_type").and_then(|v| v.as_str()).unwrap_or("release");
            items.push((
                ver.to_string(),
                v.get("date").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                if ty == "release" { 0 } else if ty == "snapshot" { 1 } else { 2 },
            ));
        }
    }
    items.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| b.1.cmp(&a.1)));
    Ok(items.into_iter().map(|i| i.0).collect())
}

fn clean_modrinth_id(id: &str) -> Result<String, String> {
    let id = id.trim();
    if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err("некорректный ID проекта Modrinth".into());
    }
    Ok(id.to_string())
}

async fn modrinth_project_type_checked(project_id: &str) -> Result<String, String> {
    let project_id = clean_modrinth_id(project_id)?;
    let r = net::get_json(&format!("https://api.modrinth.com/v2/project/{project_id}"), 30).await?;
    let project_type = r.get("project_type").and_then(|v| v.as_str()).unwrap_or("");
    if matches!(project_type, "mod" | "resourcepack" | "datapack" | "shader" | "modpack" | "map") {
        Ok(project_type.to_string())
    } else {
        Err("Modrinth вернул неизвестный тип проекта".into())
    }
}

pub async fn modrinth_project_type(project_id: &str) -> String {
    modrinth_project_type_checked(project_id).await.unwrap_or_else(|_| "mod".into())
}

pub async fn modrinth_versions(project_id: &str) -> Result<Vec<ModrinthVersion>, String> {
    let project_id = clean_modrinth_id(project_id)?;
    let r = net::get_json(&format!("https://api.modrinth.com/v2/project/{project_id}/version"), 40).await?;
    Ok(parse_versions(&r))
}

fn legacy_version_compatible(v: &ModrinthVersion, project_type: &str, game_version: &str, loader: &str) -> bool {
    let game_ok = v.game_versions.iter().any(|available| {
        available == game_version
            || game_version.strip_prefix(available.as_str()).map(|rest| rest.starts_with('.')).unwrap_or(false)
    });
    if !game_ok {
        return false;
    }
    match project_type {
        "mod" => v.loaders.iter().any(|l| l.eq_ignore_ascii_case(loader)),
        "datapack" => v.loaders.is_empty() || v.loaders.iter().any(|l| l == "datapack"),
        "resourcepack" => v.loaders.is_empty() || v.loaders.iter().any(|l| l == "minecraft"),
        "shader" => v.loaders.is_empty() || v.loaders.iter().any(|l| matches!(l.as_str(), "iris" | "optifine" | "canvas" | "vanilla")),
        _ => false,
    }
}

fn choose_compatible_version<'a>(
    versions: &'a [ModrinthVersion],
    project_type: &str,
    game_version: &str,
    loader: &str,
) -> Option<&'a ModrinthVersion> {
    let compatible: Vec<_> = versions.iter().filter(|v| legacy_version_compatible(v, project_type, game_version, loader)).collect();
    compatible.iter().find(|v| v.version_type == "release").copied().or_else(|| compatible.first().copied())
}

fn parse_versions(r: &Value) -> Vec<ModrinthVersion> {
    let mut result = Vec::new();
    if let Some(arr) = r.as_array() {
        for v in arr {
            result.push(parse_version(v));
        }
    }
    result
}

pub(crate) fn parse_version(v: &Value) -> ModrinthVersion {
    let mut files = Vec::new();
    if let Some(fs) = v.get("files").and_then(|f| f.as_array()) {
        for f in fs {
            files.push(ModrinthFile {
                url: f.get("url").and_then(|u| u.as_str()).unwrap_or("").into(),
                filename: f.get("filename").and_then(|u| u.as_str()).unwrap_or("file.bin").into(),
                primary: f.get("primary").and_then(|u| u.as_bool()).unwrap_or(false),
                size: f.get("size").and_then(|u| u.as_i64()).unwrap_or(0),
                sha512: f.get("hashes").and_then(|h| h.get("sha512")).and_then(|u| u.as_str()).unwrap_or("").to_lowercase(),
            });
        }
    }
    let mut dependencies = Vec::new();
    if let Some(deps) = v.get("dependencies").and_then(|d| d.as_array()) {
        for d in deps {
            dependencies.push(ModrinthDependency {
                version_id: d.get("version_id").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).map(String::from),
                project_id: d.get("project_id").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).map(String::from),
                dependency_type: d.get("dependency_type").and_then(|x| x.as_str()).unwrap_or("required").into(),
                file_name: d.get("file_name").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).map(String::from),
            });
        }
    }
    ModrinthVersion {
        id: v.get("id").and_then(|u| u.as_str()).unwrap_or("").into(),
        project_id: v.get("project_id").and_then(|u| u.as_str()).unwrap_or("").into(),
        name: v.get("name").and_then(|u| u.as_str()).unwrap_or("").into(),
        version_number: v.get("version_number").and_then(|u| u.as_str()).unwrap_or("").into(),
        version_type: v.get("version_type").and_then(|u| u.as_str()).unwrap_or("release").into(),
        changelog: v.get("changelog").and_then(|u| u.as_str()).filter(|s| !s.trim().is_empty()).map(String::from),
        date_published: v.get("date_published").and_then(|u| u.as_str()).unwrap_or("").into(),
        downloads: v.get("downloads").and_then(|u| u.as_i64()).unwrap_or(0),
        game_versions: string_array(v.get("game_versions")),
        loaders: string_array(v.get("loaders")),
        files,
        dependencies,
    }
}

pub async fn install_modrinth_project(project_id: &str, game_version: &str, loader: &str, instance_id: Option<&str>) -> Result<String, String> {
    let project_id = clean_modrinth_id(project_id)?;
    instances::validate_mc_version(game_version)?;
    let project_type = modrinth_project_type_checked(&project_id).await?;
    match project_type.as_str() {
        "mod" | "resourcepack" | "shader" => {}
        "datapack" => return Err("датапак нужно устанавливать из каталога в выбранный мир".into()),
        "modpack" => return Err("модпак нужно устанавливать из каталога как новый инстанс".into()),
        "map" => return Err("карту нужно устанавливать из каталога".into()),
        _ => return Err("неизвестный тип проекта Modrinth".into()),
    }
    let loader_low = loader.trim().to_ascii_lowercase();
    if project_type == "mod" && !matches!(loader_low.as_str(), "fabric" | "forge" | "neoforge") {
        return Err(format!("для мода нужен Fabric, Forge или NeoForge, а не {loader}"));
    }
    let versions = modrinth_versions(&project_id).await?;
    let chosen = choose_compatible_version(&versions, &project_type, game_version, &loader_low)
        .ok_or_else(|| format!("нет совместимой версии для Minecraft {game_version} {loader_low}"))?;
    let chosen_id = chosen.id.clone();
    let file = chosen.files.iter().find(|f| f.primary).or_else(|| chosen.files.first()).ok_or("нет файла для загрузки")?.clone();
    let filename = instances::safe_file_name(&file.filename)?;
    let lower = filename.to_ascii_lowercase();
    if (project_type == "mod" && !lower.ends_with(".jar")) || (project_type != "mod" && !lower.ends_with(".zip")) {
        return Err(format!("неожиданный тип файла {filename}"));
    }
    if let Some(id) = instance_id.map(str::trim).filter(|id| !id.is_empty()) {
        instances::load_instance(id)?;
        crate::modrinth::install_version(None, &chosen_id, id, None).await?;
        return Ok(filename);
    }
    let base = paths::mc_dir();
    let folder = match project_type.as_str() {
        "resourcepack" => base.join("resourcepacks"),
        "shader" => base.join("shaderpacks"),
        _ => base.join("mods"),
    };
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let target = folder.join(&filename);
    if target.exists() || folder.join(format!("{filename}.disabled")).exists() {
        return Err(format!("файл {filename} уже существует"));
    }
    let staged = crate::modrinth::staging_path(&base, &filename);
    let expected_size = u64::try_from(file.size).unwrap_or(0);
    let result = async {
        crate::modrinth::download_verified_limited(&file.url, &staged, &file.sha512, 2 * 1024 * 1024 * 1024, expected_size).await?;
        crate::modrinth::validate_zip_archive(&staged, &project_type)?;
        std::fs::hard_link(&staged, &target).map_err(|e| e.to_string())
    }.await;
    let _ = std::fs::remove_file(&staged);
    result?;
    Ok(filename)
}

// ---------- xdaccount endpoints ----------

pub async fn xd_mods(query: &str, token: Option<&str>) -> Result<Vec<ModItem>, String> {
    let url = format!("{XDACCOUNT_API}/api/mods?q={}", urlencoding(query));
    let r = match token {
        Some(t) => net::get_json_with_token(&url, t, 30).await?,
        None => net::get_json(&url, 30).await?,
    };
    Ok(parse_mod_items(r.get("mods")))
}

fn parse_mod_items(arr: Option<&Value>) -> Vec<ModItem> {
    arr.and_then(|a| a.as_array())
        .map(|items| items.iter().filter_map(|m| {
            let id = m.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
            if id <= 0 {
                return None;
            }
            let filename = instances::safe_file_name(m.get("filename").and_then(|v| v.as_str()).unwrap_or("mod.jar")).ok()?;
            let url = m.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if !url.starts_with("https://") {
                return None;
            }
            Some(ModItem {
                id,
                name: m.get("name").and_then(|v| v.as_str()).unwrap_or("?").into(),
                owner: m.get("owner").and_then(|v| v.as_str()).unwrap_or("?").into(),
                mc_version: m.get("mc_version").and_then(|v| v.as_str()).unwrap_or("").into(),
                loader: m.get("loader").and_then(|v| v.as_str()).unwrap_or("").into(),
                downloads: m.get("downloads").and_then(|v| v.as_i64()).unwrap_or(0),
                filename,
                url,
            })
        }).collect())
        .unwrap_or_default()
}

pub async fn xd_mod_download(id: i64) -> Result<(String, String), String> {
    if id <= 0 {
        return Err("некорректный ID мода".into());
    }
    let r = net::get_json(&format!("{XDACCOUNT_API}/api/mods/{id}"), 20).await?;
    let filename = instances::safe_file_name(r.get("filename").and_then(|v| v.as_str()).unwrap_or("mod.jar"))?;
    if !filename.to_ascii_lowercase().ends_with(".jar") {
        return Err("сервер вернул не JAR-файл мода".into());
    }
    let url = r.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
    if !url.starts_with("https://") {
        return Err("у мода нет безопасного HTTPS URL".into());
    }
    Ok((filename, url))
}

pub async fn xd_download_mod(id: i64, instance_id: Option<&str>) -> Result<String, String> {
    let instance_id = instance_id.map(str::trim).filter(|id| !id.is_empty());
    let _install_guard = match instance_id {
        Some(instance_id) => Some(instances::lock_instance_install(instance_id).await),
        None => None,
    };
    let _operation = match instance_id {
        Some(instance_id) => Some(instances::try_begin_instance_operation(instance_id)?),
        None => None,
    };
    let (filename, url) = xd_mod_download(id).await?;
    let base = match instance_id.map(str::trim).filter(|id| !id.is_empty()) {
        Some(instance_id) => {
            instances::load_instance(instance_id)?;
            instances::game_dir(instance_id)?
        }
        None => paths::mc_dir(),
    };
    let folder = base.join("mods");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let target = folder.join(&filename);
    if target.exists() || folder.join(format!("{filename}.disabled")).exists() {
        return Err(format!("файл {filename} уже существует"));
    }
    let staged = crate::modrinth::staging_path(&base, &filename);
    let sha512 = "";
    let result = async {
        crate::modrinth::download_verified_limited(&url, &staged, sha512, 1024 * 1024 * 1024, 0).await?;
        crate::modrinth::validate_zip_archive(&staged, "mod")?;
        std::fs::hard_link(&staged, &target).map_err(|e| e.to_string())
    }.await;
    let _ = std::fs::remove_file(&staged);
    result?;
    let _ = net::get_json(&format!("{XDACCOUNT_API}/api/mods/{id}/download"), 10).await;
    Ok(filename)
}

pub async fn xd_profile(token: Option<&str>, user: Option<&str>) -> Result<ProfileData, String> {
    let mut url = format!("{XDACCOUNT_API}/api/profile");
    if let Some(user) = user.filter(|u| !u.is_empty()) {
        url.push_str(&format!("?user={}", urlencoding(user)));
    }
    let r = match token {
        Some(t) => net::get_json_with_token(&url, t, 40).await?,
        None => net::get_json(&url, 40).await?,
    };
    if r.get("ok").and_then(|v| v.as_bool()) != Some(true) {
        return Err(r.get("error").and_then(|v| v.as_str()).unwrap_or("профиль не найден").into());
    }
    let p = r.get("profile").unwrap_or(&r);
    let friends = p.get("friends").and_then(|v| v.as_array()).map(|a| a.iter().map(|f| f.get("username").and_then(|u| u.as_str()).unwrap_or("?").into()).collect()).unwrap_or_default();
    Ok(ProfileData {
        username: p.get("username").and_then(|v| v.as_str()).unwrap_or("?").into(),
        is_admin: p.get("is_admin").and_then(|v| v.as_bool()).unwrap_or(false),
        bio: p.get("bio").and_then(|v| v.as_str()).unwrap_or("").into(),
        avatar: p.get("avatar").and_then(|v| v.as_str()).map(String::from),
        friends,
        friend_status: p.get("friend_status").and_then(|v| v.as_str()).unwrap_or("none").into(),
        is_self: p.get("is_self").and_then(|v| v.as_bool()).unwrap_or(false),
    })
}

pub async fn xd_gallery(kind: &str) -> Result<Vec<GalleryItem>, String> {
    if !matches!(kind, "skins" | "capes") {
        return Err("неизвестный тип галереи".into());
    }
    let r = net::get_json(&format!("{XDACCOUNT_API}/api/{kind}"), 30).await?;
    let key = if kind == "skins" { "skins" } else { "capes" };
    Ok(parse_gallery(r.get(key)))
}

fn parse_gallery(arr: Option<&Value>) -> Vec<GalleryItem> {
    arr.and_then(|a| a.as_array()).map(|items| items.iter().filter_map(|s| {
        let id = s.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
        let url = s.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if id <= 0 || !url.starts_with("https://") {
            return None;
        }
        Some(GalleryItem {
            id,
            name: s.get("name").and_then(|v| v.as_str()).unwrap_or("?").into(),
            owner: s.get("owner").and_then(|v| v.as_str()).unwrap_or("?").into(),
            url,
        })
    }).collect()).unwrap_or_default()
}

pub async fn xd_post(token: &str, endpoint: &str, body: Value) -> Result<Value, String> {
    if !endpoint.starts_with("/api/")
        || endpoint.contains("..")
        || endpoint.contains("://")
        || endpoint.chars().any(|c| c.is_control() || c == '\\')
    {
        return Err("некорректный endpoint".into());
    }
    let r = net::post_json(&format!("{XDACCOUNT_API}{endpoint}"), body, 40, &[]).await?;
    if r.get("ok").and_then(|v| v.as_bool()) == Some(false) {
        return Err(r.get("error").and_then(|v| v.as_str()).unwrap_or("ошибка").into());
    }
    let _ = token;
    Ok(r)
}

fn string_array(v: Option<&Value>) -> Vec<String> {
    v.and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default()
}

pub(crate) fn urlencoding(s: &str) -> String {
    s.bytes().map(|b| {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            (b as char).to_string()
        } else {
            format!("%{b:02X}")
        }
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(id: &str, version_type: &str, loaders: &[&str]) -> ModrinthVersion {
        ModrinthVersion {
            id: id.into(),
            project_id: "project".into(),
            name: id.into(),
            version_number: id.into(),
            version_type: version_type.into(),
            changelog: None,
            date_published: String::new(),
            downloads: 0,
            game_versions: vec!["1.21.1".into()],
            loaders: loaders.iter().map(|s| s.to_string()).collect(),
            files: vec![],
            dependencies: vec![],
        }
    }

    #[test]
    fn legacy_choice_prefers_compatible_release() {
        let versions = vec![
            version("beta", "beta", &["fabric"]),
            version("release", "release", &["fabric"]),
            version("forge", "release", &["forge"]),
        ];
        assert_eq!(choose_compatible_version(&versions, "mod", "1.21.1", "fabric").unwrap().id, "release");
        assert!(choose_compatible_version(&versions, "mod", "1.20.1", "fabric").is_none());
        assert!(clean_modrinth_id("../project").is_err());
    }
}
