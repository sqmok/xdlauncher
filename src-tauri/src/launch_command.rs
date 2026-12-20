//! Сборка команды запуска Minecraft (порт LaunchCommand.cs) + shlex (порт Shlex.cs).

pub mod shlex {
    /// Разбиение строки аргументов с кавычками. Обратный слэш — escape только
    /// перед пробелом или кавычкой, иначе Windows-пути вида C:\games\mc
    /// искажались бы.
    pub fn split(s: &str) -> Vec<String> {
        let mut res = Vec::new();
        let mut chars = s.chars().peekable();
        while let Some(&c) = chars.peek() {
            if c.is_whitespace() { chars.next(); continue; }
            let mut token = String::new();
            let mut quote: Option<char> = None;
            while let Some(&c) = chars.peek() {
                match quote {
                    None => {
                        if c.is_whitespace() { break; }
                        if c == '"' || c == '\'' { quote = Some(c); chars.next(); continue; }
                        if c == '\\' {
                            chars.next();
                            match chars.peek() {
                                Some(&n) if n.is_whitespace() || n == '"' || n == '\'' => { token.push(n); chars.next(); }
                                _ => token.push('\\'),
                            }
                            continue;
                        }
                        token.push(c); chars.next();
                    }
                    Some(q) => {
                        if c == q {
                            chars.next();
                            if chars.peek() == Some(&q) { token.push(q); chars.next(); continue; }
                            quote = None; continue;
                        }
                        if q == '"' && c == '\\' {
                            chars.next();
                            if chars.peek() == Some(&'"') { token.push('"'); chars.next(); } else { token.push('\\'); }
                            continue;
                        }
                        token.push(c); chars.next();
                    }
                }
            }
            res.push(token);
        }
        res
    }
}

use crate::constants::*;
use crate::installers::{self, Log};
use crate::java;
use crate::libraries;
use crate::paths::{self, Account, AppConfig};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

pub struct LaunchOptions {
    pub username: String,
    pub uuid: String,
    pub token: String,
    pub account_type: String,
    pub java_path: Option<PathBuf>,
    pub resolution_w: i64,
    pub resolution_h: i64,
    pub game_dir: PathBuf,
    pub server_address: String,
    pub quick_play_kind: String,
    pub quick_play_value: String,
}

/// Загружает цепочку версий по inheritsFrom: root первым, последняя — верхняя.
/// Id каждого профиля валидируется до построения пути, отсутствующий или чужой
/// родитель — ошибка, а не повод запускать игру с неполным classpath.
pub fn load_version_chain(launch_id: &str) -> Result<Vec<Value>, String> {
    let mut list = Vec::new();
    let mut cur = Some(launch_id.to_string());
    let mut visited = HashSet::new();
    while let Some(id) = cur {
        libraries::validate_version_id(&id, "id версии в цепочке inheritsFrom")?;
        if !visited.insert(id.clone()) { return Err(format!("цикл в цепочке версий Minecraft: {id}")); }
        let p = paths::version_json_path(&id);
        let text = std::fs::read_to_string(&p).map_err(|e| {
            if list.is_empty() { format!("версия {launch_id} не установлена: {e}") }
            else { format!("родительская версия {id} для {launch_id} не установлена: {e}") }
        })?;
        let vjson: Value = serde_json::from_str(&text).map_err(|e| format!("профиль версии {id} повреждён: {e}"))?;
        match vjson.get("id").and_then(|v| v.as_str()) {
            Some(pid) if pid == id => {}
            Some(pid) => return Err(format!("профиль {id} содержит чужой id {pid} — переустановите версию")),
            None => return Err(format!("в профиле версии {id} нет id — переустановите версию")),
        }
        cur = vjson.get("inheritsFrom").and_then(|v| v.as_str()).map(String::from);
        list.push(vjson);
    }
    list.reverse();
    Ok(list)
}

/// Classpath всей цепочки. Отсутствующая обязательная библиотека или jar —
/// понятная ошибка до запуска, а не краш Java с ClassNotFound.
pub fn class_path(_launch_id: &str, chain: &[Value]) -> Result<Vec<PathBuf>, String> {
    let mut cp: Vec<(String, PathBuf)> = Vec::new();
    for vjson in chain {
        let Some(libs) = vjson.get("libraries").and_then(|l| l.as_array()) else { continue };
        for lib in libs {
            if !libraries::allowed_on_windows(lib) { continue; }
            let nm = lib.get("name").and_then(|n| n.as_str()).unwrap_or("");
            for (artifact, is_natives) in libraries::resolve_artifacts(lib) {
                if is_natives { continue; }
                let rel = libraries::artifact_path(artifact, lib.get("name").and_then(|n| n.as_str()))
                    .ok_or_else(|| format!("некорректный путь библиотеки {nm}"))?;
                let p = paths::libraries_dir().join(&rel);
                if !p.is_file() {
                    return Err(format!("отсутствует обязательная библиотека {rel} — переустановите версию"));
                }
                let (coords, ext) = nm.split_once('@').unwrap_or((nm, "jar"));
                let parts: Vec<&str> = coords.split(':').collect();
                let key = if parts.len() > 3 { format!("{}:{}:{}@{ext}", parts[0], parts[1], parts[3]) }
                    else if parts.len() >= 2 { format!("{}:{}@{ext}", parts[0], parts[1]) }
                    else { rel.clone() };
                // Более новая библиотека перекрывает старую и встаёт на позицию
                // своего профиля, а не остаётся на месте родительской.
                if let Some(pos) = cp.iter().position(|(k, _)| k == &key) { cp.remove(pos); }
                cp.push((key, p));
            }
        }
    }
    let mut result: Vec<PathBuf> = cp.into_iter().map(|(_, p)| p).collect();
    let mut seen = HashSet::new();
    for vjson in chain.iter().rev() {
        let Some(id) = vjson.get("id").and_then(|v| v.as_str()) else { continue };
        if !seen.insert(id.to_string()) { continue; }
        let mandatory = vjson.get("downloads").and_then(|d| d.get("client"))
            .and_then(|c| c.get("url")).and_then(|u| u.as_str()).map(|u| !u.is_empty()).unwrap_or(false);
        let jar = paths::version_jar_path(id);
        if jar.is_file() {
            if !result.contains(&jar) { result.push(jar); }
        } else if mandatory {
            return Err(format!("отсутствует jar версии {id} — переустановите версию"));
        }
    }
    Ok(result)
}

fn replace_tokens(s: &str, tokens: &HashMap<String, String>) -> String {
    regex::Regex::new(r"\$\{([^}]+)\}").unwrap()
        .replace_all(s, |c: &regex::Captures| tokens.get(&c[1]).cloned().unwrap_or_else(|| c[0].to_string()))
        .to_string()
}

fn replace_legacy(s: &str, tokens: &HashMap<String, String>) -> String {
    // minecraftArguments использует ${token}; старый вариант с одним regex по
    // {token} оставлял перед значением литеральный '$'.
    let s = replace_tokens(s, tokens);
    regex::Regex::new(r"\{([A-Za-z0-9_]+)\}").unwrap()
        .replace_all(&s, |c: &regex::Captures| tokens.get(&c[1]).cloned().unwrap_or_else(|| c[0].to_string()))
        .to_string()
}

fn rules_allow(rules: Option<&Value>, features: &HashSet<String>) -> bool {
    let Some(rules) = rules.and_then(|r| r.as_array()) else { return true };
    let mut allowed = false;
    for rule in rules {
        let action = rule.get("action").and_then(|a| a.as_str()).unwrap_or("allow");
        let mut matched = match rule.get("os") {
            None => true,
            Some(os) => libraries::os_rule_matches(os),
        };
        if matched {
            if let Some(feats) = rule.get("features").and_then(|f| f.as_object()) {
                for (k, v) in feats {
                    // {feature: false} совпадает именно когда feature нет.
                    if features.contains(k) != v.as_bool().unwrap_or(false) { matched = false; break; }
                }
            }
        }
        if matched { allowed = action == "allow"; }
    }
    allowed
}

fn process_args(args: &Value, tokens: &HashMap<String, String>, features: &HashSet<String>) -> Vec<String> {
    let mut res = Vec::new();
    let Some(arr) = args.as_array() else { return res };
    for a in arr {
        match a {
            Value::String(s) => res.push(replace_tokens(s, tokens)),
            Value::Object(_) => {
                if !rules_allow(a.get("rules"), features) { continue; }
                match a.get("value") {
                    Some(Value::String(s)) => res.push(replace_tokens(s, tokens)),
                    Some(Value::Array(items)) => {
                        for it in items { if let Some(s) = it.as_str() { res.push(replace_tokens(s, tokens)); } }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    res
}

fn merge_arguments(chain: &[Value], tokens: &HashMap<String, String>, features: &HashSet<String>) -> (Vec<String>, Vec<String>) {
    let mut modern_jvm = Vec::new();
    let mut modern_game = Vec::new();
    for j in chain {
        let Some(args) = j.get("arguments") else { continue };
        if let Some(a) = args.get("jvm") { modern_jvm.extend(process_args(a, tokens, features)); }
        if let Some(a) = args.get("game") { modern_game.extend(process_args(a, tokens, features)); }
    }
    let mut jvm = Vec::new();
    if !modern_jvm.iter().any(|a| matches!(a.as_str(), "-cp" | "-classpath" | "--class-path")) {
        jvm.push(format!("-Djava.library.path={}", tokens["natives_directory"]));
        jvm.push("-cp".into());
        jvm.push(tokens["classpath"].clone());
    }
    jvm.extend(modern_jvm);
    // Полный modern-профиль опознаётся по --username. Если его нет, база —
    // minecraftArguments верхнего профиля, а arguments загрузчика добавляются
    // к ней, а не отменяют её целиком.
    let game = if modern_game.iter().any(|a| a == "--username") {
        modern_game
    } else if let Some(legacy) = chain.iter().rev().find_map(|j| j.get("minecraftArguments").and_then(|m| m.as_str())) {
        // Сначала режем на аргументы, потом подставляем значения: путь игры с
        // пробелами не должен распадаться на несколько аргументов.
        let mut game: Vec<String> = shlex::split(legacy).iter().map(|a| replace_legacy(a, tokens)).collect();
        let mut i = 0;
        while i < modern_game.len() {
            if modern_game[i] == "--tweakClass" && i + 1 < modern_game.len()
                && game.windows(2).any(|w| w[0] == "--tweakClass" && w[1] == modern_game[i + 1])
            { i += 2; continue; }
            game.push(modern_game[i].clone());
            i += 1;
        }
        game
    } else { modern_game };
    (jvm, game)
}

fn split_server(server: &str) -> (String, Option<String>) {
    if let Some(rest) = server.strip_prefix('[') {
        return match rest.split_once(']') {
            Some((host, tail)) => (host.to_string(), tail.strip_prefix(':').map(str::to_string)),
            None => (server.to_string(), None),
        };
    }
    if let Some((host, port)) = server.rsplit_once(':') {
        if !host.is_empty() && !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) {
            return (host.to_string(), Some(port.to_string()));
        }
    }
    (server.to_string(), None)
}

/// Собирает полную команду запуска.
pub async fn build_command(launch_id: &str, pre_jvm: Vec<String>, opt: LaunchOptions, wrapper: &str, _log: Log) -> Result<Vec<String>, String> {
    let chain = load_version_chain(launch_id)?;
    let vjson = chain.last().ok_or("пустая цепочка версий")?;
    if let Some(p) = &opt.java_path {
        if p.as_os_str().is_empty() { return Err("пустой путь к Java".into()); }
        if (p.is_absolute() || p.components().count() > 1) && !p.is_file() {
            return Err(format!("Java не найдена: {}", p.display()));
        }
    }
    let natives_dir = paths::natives_dir(launch_id);
    let cp = class_path(launch_id, &chain)?;
    let main = chain.iter().rev().find_map(|j| j.get("mainClass").and_then(|m| m.as_str()).filter(|s| !s.is_empty()))
        .map(String::from)
        .ok_or_else(|| format!("в профиле {launch_id} нет mainClass"))?;
    let mut idx_id = String::from("legacy");
    for j in chain.iter().rev() {
        if let Some(id) = j.get("assetIndex").and_then(|a| a.get("id")).and_then(|i| i.as_str()) {
            libraries::validate_version_id(id, "id индекса ассетов")?;
            idx_id = id.to_string();
            break;
        }
    }
    let version_type = vjson.get("type").and_then(|t| t.as_str()).map(String::from).unwrap_or_else(|| {
        chain.iter().rev().find_map(|j| j.get("type").and_then(|t| t.as_str())).unwrap_or("release").to_string()
    });
    let quick_world = (opt.quick_play_kind == "world").then(|| opt.quick_play_value.trim().to_string()).filter(|s| !s.is_empty());
    let quick_realms = (opt.quick_play_kind == "realms").then(|| opt.quick_play_value.trim().to_string()).filter(|s| !s.is_empty());
    let server = if quick_world.is_some() || quick_realms.is_some() { String::new() }
        else if opt.quick_play_kind == "server" && !opt.quick_play_value.trim().is_empty() { opt.quick_play_value.trim().to_string() }
        else { opt.server_address.trim().to_string() };
    let mut features = HashSet::new();
    if opt.resolution_w > 0 && opt.resolution_h > 0 { features.insert("has_custom_resolution".to_string()); }
    if quick_world.is_some() { features.insert("is_quick_play_singleplayer".to_string()); }
    if quick_realms.is_some() { features.insert("is_quick_play_realms".to_string()); }
    if !server.is_empty() { features.insert("is_quick_play_multiplayer".to_string()); }

    let classpath_sep = if cfg!(windows) { ";" } else { ":" };
    let game_assets = if libraries::asset_index_is_virtual(&idx_id) { libraries::virtual_assets_dir(&idx_id) } else { paths::assets_dir() };
    let client_id = if opt.account_type == "microsoft" && MS_CLIENT_ID != "00000000-0000-0000-0000-000000000000" {
        MS_CLIENT_ID.to_string()
    } else { String::new() };
    let mut tokens = HashMap::new();
    tokens.insert("auth_player_name".into(), opt.username.clone());
    tokens.insert("version_name".into(), launch_id.to_string());
    tokens.insert("game_directory".into(), opt.game_dir.to_string_lossy().to_string());
    tokens.insert("assets_root".into(), paths::assets_dir().to_string_lossy().to_string());
    tokens.insert("assets_index_name".into(), idx_id);
    tokens.insert("game_assets".into(), game_assets.to_string_lossy().to_string());
    tokens.insert("auth_uuid".into(), opt.uuid.clone());
    tokens.insert("auth_access_token".into(), opt.token.clone());
    tokens.insert("auth_session".into(), opt.token.clone());
    tokens.insert("auth_xuid".into(), String::new());
    tokens.insert("user_type".into(), if opt.account_type == "microsoft" { "msa".into() } else { "legacy".into() });
    tokens.insert("user_properties".into(), "{}".into());
    tokens.insert("version_type".into(), version_type);
    tokens.insert("clientid".into(), client_id.clone());
    tokens.insert("client_id".into(), client_id);
    tokens.insert("clientversionid".into(), launch_id.to_string());
    tokens.insert("natives_directory".into(), natives_dir.to_string_lossy().to_string());
    tokens.insert("library_directory".into(), paths::libraries_dir().to_string_lossy().to_string());
    tokens.insert("classpath".into(), {
        let mut seen = HashSet::new();
        cp.iter().filter(|p| seen.insert(if cfg!(windows) { p.to_string_lossy().to_lowercase() } else { p.to_string_lossy().to_string() }))
            .map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>().join(classpath_sep)
    });
    tokens.insert("classpath_separator".into(), classpath_sep.into());
    tokens.insert("launcher_name".into(), LAUNCHER_NAME.into());
    tokens.insert("launcher_version".into(), LAUNCHER_VERSION.into());
    tokens.insert("resolution_width".into(), opt.resolution_w.to_string());
    tokens.insert("resolution_height".into(), opt.resolution_h.to_string());
    tokens.insert("quickPlaySingleplayer".into(), quick_world.clone().unwrap_or_default());
    tokens.insert("quickPlayMultiplayer".into(), server.clone());
    tokens.insert("quickPlayRealms".into(), quick_realms.clone().unwrap_or_default());
    tokens.insert("quickPlayPath".into(), "quickPlay/log.json".into());
    tokens.insert("java".into(), opt.java_path.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| "java".into()));

    let mut jvm = pre_jvm;
    let (profile_jvm, mut game) = merge_arguments(&chain, &tokens, &features);
    jvm.extend(profile_jvm);
    if let Some(world) = quick_world {
        if !game.iter().any(|a| a == "--quickPlaySingleplayer") {
            game.push("--quickPlaySingleplayer".into());
            game.push(world);
        }
    } else if let Some(realms) = quick_realms {
        if !game.iter().any(|a| a == "--quickPlayRealms") {
            game.push("--quickPlayRealms".into());
            game.push(realms);
        }
    }
    if !server.is_empty() && !game.iter().any(|a| a == "--server" || a == "--quickPlayMultiplayer") {
        let (host, port) = split_server(&server);
        game.push("--server".into());
        game.push(host);
        if let Some(port) = port.filter(|p| !p.is_empty()) {
            game.push("--port".into());
            game.push(port);
        }
    }
    let mut cmd = vec![tokens["java"].clone()];
    cmd.extend(jvm);
    cmd.push(main);
    cmd.extend(game);
    if !wrapper.trim().is_empty() {
        let mut wrapped = shlex::split(wrapper);
        if wrapped.first().map(|s| s.is_empty()).unwrap_or(true) {
            return Err("некорректная wrapper-команда в настройках".into());
        }
        wrapped.extend(cmd);
        cmd = wrapped;
    }
    Ok(cmd)
}

/// Гарантирует установленность нужной версии.
pub async fn ensure_version_installed(cfg: &AppConfig, mc: &str, loader: &str, loader_version: &str, log: Log) -> Result<String, String> {
    libraries::validate_version_id(mc, "версия Minecraft")?;
    let loader_version = (!loader_version.trim().is_empty()).then_some(loader_version.trim());
    if let Some(version) = loader_version { libraries::validate_version_id(version, "версия загрузчика")?; }
    let loader = loader.trim().to_ascii_lowercase();
    match loader.as_str() {
        "fabric" | "forge" | "neoforge" | "optifine" => {
            if !installers::vanilla_complete(mc) {
                log(format!("предустанавливаю Minecraft {mc} для загрузчика..."));
                installers::install_vanilla(cfg, mc, log.clone()).await?;
            }
            match loader.as_str() {
                "fabric" => installers::install_fabric(cfg, mc, loader_version, log).await,
                "forge" => installers::install_forge(cfg, mc, loader_version, log).await,
                "neoforge" => installers::install_neoforge(cfg, mc, loader_version, log).await,
                "optifine" => installers::install_optifine(cfg, mc, loader_version, log).await,
                other => Err(format!("неизвестный загрузчик: {other}")),
            }
        }
        "vanilla" => {
            if installers::vanilla_complete(mc) {
                log(format!("версия {mc} уже установлена — пропускаю установку."));
            } else {
                log(format!("устанавливаю или восстанавливаю версию {mc}..."));
                installers::install_vanilla(cfg, mc, log).await?;
            }
            Ok(mc.to_string())
        }
        other => Err(format!("неизвестный загрузчик: {other}")),
    }
}

/// Готовит JVM-флаги (память, оптимизации, javaagent для ely.by/xdaccount).
pub async fn build_jvm_args(cfg: &AppConfig, account: &Account) -> Result<Vec<String>, String> {
    let ram = cfg.ram.clamp(512, 262_144);
    let mut jvm = vec![format!("-Xmx{ram}M"), format!("-Xms{}M", ram.min(1024))];
    if cfg.optimized { jvm.extend(OPTIMIZED_FLAGS.iter().map(|s| s.to_string())); }
    if !cfg.java_args.trim().is_empty() { jvm.extend(shlex::split(&cfg.java_args)); }
    let agent_prefix = match account.type_.as_str() {
        "elyby" => Some("ely.by".to_string()),
        "xdaccount" => Some(format!("{XDACCOUNT_API}/yggdrasil")),
        _ => None,
    };
    if let Some(server) = agent_prefix {
        // Без agent такой аккаунт всё равно не авторизуется: честная ошибка
        // лучше вторичного краша внутри игры.
        let jar = installers::ensure_authlib().await
            .map_err(|e| format!("не удалось подготовить authlib-injector для аккаунта {}: {e}", account.type_))?;
        // Cloudflare перед xdlaunch.fun блокирует стандартный User-Agent
        // Java ("Java/1.8.0_...") с ошибкой 1010/403, из-за чего
        // authlib-injector падал ещё до запуска старых версий вроде 1.16.5.
        // Представляемся лаунчером — это чинит и метаданные Yggdrasil,
        // и запросы самой игры за скинами/плащами.
        jvm.push(format!("-Dhttp.agent=xdlauncher/{}", crate::constants::LAUNCHER_VERSION));
        jvm.insert(0, format!("-javaagent:{}={server}", jar.to_string_lossy()));
    }
    Ok(jvm)
}

/// Ручная Java обязана существовать и подходить по major.
pub async fn check_java(cfg: &AppConfig, launch_id: &str, java_path: Option<&PathBuf>, log: Log) -> Result<(), String> {
    if cfg.java_auto { return Ok(()); }
    let jp = java_path.cloned().unwrap_or_else(|| PathBuf::from("java"));
    if (jp.is_absolute() || jp.components().count() > 1) && !jp.is_file() {
        return Err(format!("указанная вручную Java не найдена: {}", jp.display()));
    }
    let have = java::get_installed_major(&jp).await;
    let need = java::get_java_major(launch_id).await;
    if have == 0 {
        return Err(format!("не удалось запустить Java {} — проверь путь или включи авто-Java", jp.display()));
    }
    if have != need {
        return Err(format!("Java {have} не подходит для {launch_id} (нужна Java {need}) — укажи другую или включи авто-Java"));
    }
    log(format!("Java {have}: {}", jp.display()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shlex_keeps_windows_paths() {
        let parts = shlex::split(r"C:\Java\bin\java.exe -Dpath=C:\games\mc");
        assert_eq!(parts[0], r"C:\Java\bin\java.exe");
        assert_eq!(parts[1], r"-Dpath=C:\games\mc");
        let quoted = shlex::split(r#""C:\Program Files\Java\java.exe" -Xmx4G"#);
        assert_eq!(quoted[0], r"C:\Program Files\Java\java.exe");
        assert_eq!(quoted[1], "-Xmx4G");
        assert_eq!(shlex::split(r"\\server\share\java.exe")[0], r"\\server\share\java.exe");
    }
    #[test]
    fn feature_rules_honour_false() {
        let rules = serde_json::json!([{"action": "allow", "features": {"is_demo_user": false}}]);
        assert!(rules_allow(Some(&rules), &HashSet::new()));
        assert!(!rules_allow(Some(&rules), &HashSet::from(["is_demo_user".to_string()])));
    }
    #[test]
    fn legacy_base_survives_loader_arguments() {
        let chain = vec![
            serde_json::json!({"id": "1.12.2", "minecraftArguments": "--username ${auth_player_name} --gameDir ${game_directory}"}),
            serde_json::json!({"id": "loader", "arguments": {"game": ["--tweakClass", "x.Tweaker"]}}),
        ];
        let tokens = HashMap::from([
            ("auth_player_name".to_string(), "Steve".to_string()),
            ("game_directory".to_string(), r"C:\My Games\mc".to_string()),
            ("natives_directory".to_string(), "natives".to_string()),
            ("classpath".to_string(), "a.jar".to_string()),
        ]);
        let (jvm, game) = merge_arguments(&chain, &tokens, &HashSet::new());
        assert!(jvm.iter().any(|a| a == "-cp"));
        assert_eq!(game[1], "Steve");
        assert_eq!(game[3], r"C:\My Games\mc");
        assert!(game.iter().any(|a| a == "x.Tweaker"));
    }
    #[test]
    fn server_parsing() {
        assert_eq!(split_server("[::1]:25565"), ("::1".into(), Some("25565".into())));
        assert_eq!(split_server("mc.example.com"), ("mc.example.com".into(), None));
        assert_eq!(split_server("mc.example.com:25566").1.as_deref(), Some("25566"));
    }
    #[tokio::test]
    async fn unknown_loader_is_an_error_not_vanilla() {
        let log: Log = std::sync::Arc::new(|_| {});
        assert!(ensure_version_installed(&AppConfig::default(), "1.20.1", "quilt", "", log).await.is_err());
    }
}
