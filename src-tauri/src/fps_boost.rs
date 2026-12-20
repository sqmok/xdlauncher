//! Режим «Буст FPS» по образцу Millida Launcher: набор производительных модов
//! с Modrinth под загрузчик и версию игры, GC-профиль JVM и облегчённые
//! настройки графики в options.txt. Всё обратимо: режим запоминает, какие
//! моды поставил сам и какие значения options.txt были до него, поэтому
//! выключение снимает ровно своё и возвращает прежнюю графику.

use crate::instances::{self, FpsBoostMod, Instance};
use crate::modrinth;
use crate::services::ModrinthVersion;
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use tauri::AppHandle;

/// GC-профиль Millida: короткие паузы вместо пропускной способности плюс
/// предзаполнение кучи. В команде запуска флаги стоят левее пользовательских
/// аргументов, поэтому собственный -XX игрока всегда сильнее.
pub const BOOST_FLAGS: &[&str] = &[
    "-XX:+UseG1GC",
    "-XX:+ParallelRefProcEnabled",
    "-XX:MaxGCPauseMillis=50",
    "-XX:+UnlockExperimentalVMOptions",
    "-XX:+DisableExplicitGC",
    "-XX:G1NewSizePercent=30",
    "-XX:G1MaxNewSizePercent=40",
    "-XX:G1HeapRegionSize=8M",
    "-XX:G1ReservePercent=20",
    "-XX:G1HeapWastePercent=5",
    "-XX:G1MixedGCCountTarget=4",
    "-XX:InitiatingHeapOccupancyPercent=15",
    "-XX:G1MixedGCLiveThresholdPercent=90",
    "-XX:G1RSetUpdatingPauseTimePercent=5",
    "-XX:SurvivorRatio=32",
    "-XX:+PerfDisableSharedMem",
    "-XX:MaxTenuringThreshold=1",
    "-XX:+AlwaysPreTouch",
];

pub fn flags_string() -> String {
    BOOST_FLAGS.join(" ")
}

#[derive(Debug, Serialize)]
pub struct FpsBoostResult {
    pub instance: Instance,
    /// Названия модов, поставленных этим включением.
    pub installed: Vec<String>,
    /// Моды набора, для которых не нашлось стабильной версии под игру.
    pub skipped: Vec<String>,
}

/// Одна задача набора. Слот заполняется один раз: любым из `counts`, что уже
/// стоит в сборке, иначе первым из `install` со стабильным файлом под версию.
/// Два рендера семейства Sodium в одной сборке роняют игру на старте.
struct Slot {
    install: &'static [&'static str],
    counts: &'static [&'static str],
    /// Падает или рисует мусор рядом с OptiFine.
    optifine_clash: bool,
}

const fn one(slug: &'static [&'static str]) -> Slot {
    Slot { install: slug, counts: slug, optifine_clash: false }
}

const fn clashing(slug: &'static [&'static str]) -> Slot {
    Slot { install: slug, counts: slug, optifine_clash: true }
}

const RENDERERS: &[&str] = &["sodium", "embeddium", "rubidium"];

const FABRIC_SET: &[Slot] = &[
    Slot { install: &["sodium"], counts: RENDERERS, optifine_clash: true },
    one(&["lithium"]),
    one(&["ferrite-core"]),
    one(&["entityculling"]),
    clashing(&["immediatelyfast"]),
    one(&["modernfix"]),
    one(&["dynamic-fps"]),
    clashing(&["moreculling"]),
    one(&["fast-ip-ping"]),
];

const FORGE_SET: &[Slot] = &[
    Slot { install: &["embeddium"], counts: RENDERERS, optifine_clash: true },
    one(&["ferrite-core"]),
    one(&["entityculling"]),
    clashing(&["immediatelyfast"]),
    one(&["modernfix"]),
    one(&["dynamic-fps"]),
    one(&["fast-ip-ping"]),
];

/// На 1.12.2 семейства Sodium нет: VintageFix и Nothirium вместо него.
const FORGE_1122_SET: &[Slot] = &[
    one(&["vintagefix"]),
    Slot { install: &["nothirium"], counts: &["nothirium", "vintagium", "celeritas"], optifine_clash: true },
    one(&["entityculling"]),
];

const NEOFORGE_SET: &[Slot] = &[
    Slot { install: &["sodium", "embeddium"], counts: RENDERERS, optifine_clash: true },
    one(&["ferrite-core"]),
    one(&["entityculling"]),
    clashing(&["immediatelyfast"]),
    one(&["modernfix"]),
    one(&["dynamic-fps"]),
    one(&["fast-ip-ping"]),
];

/// Значения options.txt, снимающие нагрузку с GPU и CPU. Ключи разных версий
/// отличаются, поэтому пишем весь набор: незнакомые строки игра игнорирует.
const VIDEO_TUNING: &[(&str, &str)] = &[
    ("graphicsMode", "0"),
    ("fancyGraphics", "false"),
    ("renderDistance", "8"),
    ("simulationDistance", "6"),
    ("entityDistanceScaling", "0.5"),
    ("entityShadows", "false"),
    ("particles", "2"),
    ("ao", "false"),
    ("mipmapLevels", "0"),
    ("biomeBlendRadius", "0"),
    ("renderClouds", "\"false\""),
    ("enableVsync", "false"),
    ("maxFps", "260"),
    ("bobView", "false"),
    ("screenEffectScale", "0.0"),
];

fn version_parts(version: &str) -> Vec<u32> {
    version.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).filter_map(|p| p.parse().ok()).collect()
}

fn boost_slots(loader: &str, mc_version: &str) -> &'static [Slot] {
    match loader {
        "fabric" => FABRIC_SET,
        "neoforge" => NEOFORGE_SET,
        "forge" => {
            if mc_version == "1.12.2" {
                FORGE_1122_SET
            } else {
                let parts = version_parts(mc_version);
                // До 1.16 набора для Forge нет: Embeddium и остальные начинаются с 1.16.5.
                if parts.first().map(|major| *major > 1).unwrap_or(false)
                    || parts.get(1).map(|minor| *minor >= 16).unwrap_or(false)
                {
                    FORGE_SET
                } else {
                    &[]
                }
            }
        }
        // Vanilla и OptiFine модов не держат: работают JVM-флаги и графика.
        _ => &[],
    }
}

fn normalized(value: &str) -> String {
    value.chars().filter(|c| c.is_ascii_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// Нормализованные названия и имена файлов уже стоящих модов: и из индекса
/// Modrinth, и брошенных в папку mods вручную.
fn existing_names(instance_id: &str, index: &BTreeMap<String, modrinth::InstalledProject>) -> Vec<String> {
    let mut names = Vec::new();
    for entry in index.values() {
        names.push(normalized(&entry.title));
        names.push(normalized(&entry.filename));
        for filename in &entry.filenames {
            names.push(normalized(filename));
        }
    }
    if let Ok(game) = instances::game_dir(instance_id) {
        if let Ok(entries) = std::fs::read_dir(game.join("mods")) {
            for entry in entries.flatten() {
                names.push(normalized(&entry.file_name().to_string_lossy()));
            }
        }
    }
    names
}

fn present(names: &[String], slug: &str) -> bool {
    let needle = normalized(slug);
    names.iter().any(|name| name.contains(&needle))
}

fn version_fits(version: &ModrinthVersion, mc_version: &str, loader: &str, exact: bool) -> bool {
    version.loaders.iter().any(|l| l == loader)
        && version.game_versions.iter().any(|g| {
            if exact {
                g == mc_version
            } else {
                mc_version.strip_prefix(g.as_str()).map(|rest| rest.starts_with('.')).unwrap_or(false)
            }
        })
}

/// Сначала release, если её нет — beta; alpha не ставится никогда.
fn choose_version<'a>(versions: &'a [ModrinthVersion], mc_version: &str, loader: &str) -> Option<&'a ModrinthVersion> {
    for exact in [true, false] {
        for kind in ["release", "beta"] {
            if let Some(version) = versions.iter().find(|v| v.version_type == kind && version_fits(v, mc_version, loader, exact)) {
                return Some(version);
            }
        }
    }
    None
}

fn merge_owned(owned: &mut Vec<FpsBoostMod>, additions: Vec<FpsBoostMod>) {
    for item in additions {
        if !owned.iter().any(|o| o.project_id == item.project_id && o.filename == item.filename) {
            owned.push(item);
        }
    }
}

/// Проекты, появившиеся в индексе после установки: сам мод и его зависимости.
/// Уже стоявшие зависимости режим своими не считает и при выключении не трогает.
fn owned_diff(
    before: &BTreeMap<String, modrinth::InstalledProject>,
    after: &BTreeMap<String, modrinth::InstalledProject>,
) -> Vec<FpsBoostMod> {
    let mut out = Vec::new();
    for (project_id, entry) in after {
        if before.contains_key(project_id) {
            continue;
        }
        let filenames = if entry.filenames.is_empty() { vec![entry.filename.clone()] } else { entry.filenames.clone() };
        for filename in filenames {
            out.push(FpsBoostMod { project_id: project_id.clone(), filename });
        }
    }
    out
}

/// options.txt как его написала игра. Старые версии пишут его в системной
/// кодировке, поэтому не-UTF-8 файл читается и пишется побайтно.
fn read_options(game: &Path) -> Result<(Vec<String>, bool), String> {
    let bytes = match std::fs::read(game.join("options.txt")) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Vec::new(), false)),
        Err(e) => return Err(format!("не удалось прочитать options.txt: {e}")),
    };
    let (text, bytewise) = match String::from_utf8(bytes) {
        Ok(text) => (text, false),
        Err(e) => (e.into_bytes().iter().map(|b| char::from(*b)).collect(), true),
    };
    Ok((text.lines().map(|line| line.to_string()).collect(), bytewise))
}

fn write_options(game: &Path, lines: &[String], bytewise: bool) -> Result<(), String> {
    std::fs::create_dir_all(game).map_err(|e| e.to_string())?;
    let body: String = lines.iter().map(|line| format!("{line}\n")).collect();
    let bytes = if bytewise {
        body.chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).collect()
    } else {
        body.into_bytes()
    };
    instances::write_file_atomic(&game.join("options.txt"), &bytes)
}

/// Ставит или убирает ключ и возвращает прежнее значение (None — ключа не было).
fn set_option(lines: &mut Vec<String>, key: &str, value: Option<&str>) -> Option<String> {
    let prefix = format!("{key}:");
    let pos = lines.iter().position(|line| line.starts_with(&prefix));
    let previous = pos.map(|i| lines[i][prefix.len()..].to_string());
    match (pos, value) {
        (Some(i), Some(v)) => lines[i] = format!("{key}:{v}"),
        (Some(i), None) => {
            lines.remove(i);
        }
        (None, Some(v)) => lines.push(format!("{key}:{v}")),
        (None, None) => {}
    }
    previous
}

fn apply_video(game: &Path) -> Result<BTreeMap<String, Option<String>>, String> {
    let (mut lines, bytewise) = read_options(game)?;
    let mut previous = BTreeMap::new();
    for (key, value) in VIDEO_TUNING {
        previous.insert((*key).to_string(), set_option(&mut lines, key, Some(value)));
    }
    write_options(game, &lines, bytewise)?;
    Ok(previous)
}

fn restore_video(game: &Path, previous: &BTreeMap<String, Option<String>>) -> Result<(), String> {
    if previous.is_empty() {
        return Ok(());
    }
    let (mut lines, bytewise) = read_options(game)?;
    for (key, value) in previous {
        if !VIDEO_TUNING.iter().any(|(known, _)| known == key) {
            continue;
        }
        match value {
            Some(v) if v.len() <= 64 && !v.contains(['\n', '\r']) => {
                set_option(&mut lines, key, Some(v));
            }
            Some(_) => {}
            None => {
                set_option(&mut lines, key, None);
            }
        }
    }
    write_options(game, &lines, bytewise)
}

/// Снимает только файлы, которые режим сам поставил: запись индекса обязана
/// по-прежнему указывать на тот же файл, иначе мод обновил игрок и он его.
fn remove_owned(instance_id: &str, game: &Path, owned: &[FpsBoostMod]) -> Result<(), String> {
    if owned.is_empty() {
        return Ok(());
    }
    let lock = instances::instance_sync_lock(instance_id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut index = modrinth::load_index(instance_id);
    let mut changed = false;
    let mut projects: Vec<String> = Vec::new();
    for record in owned {
        if !projects.contains(&record.project_id) {
            projects.push(record.project_id.clone());
        }
    }
    for project_id in projects {
        let Some(entry) = index.get(&project_id).cloned() else { continue };
        if entry.folder != "mods" {
            continue;
        }
        let filenames = if entry.filenames.is_empty() { vec![entry.filename.clone()] } else { entry.filenames.clone() };
        let owned_names: HashSet<&str> = owned.iter().filter(|r| r.project_id == project_id).map(|r| r.filename.as_str()).collect();
        if !filenames.iter().all(|f| owned_names.contains(f.as_str())) {
            continue;
        }
        for filename in &filenames {
            let filename = instances::safe_file_name(filename)?;
            for name in [filename.clone(), format!("{filename}.disabled")] {
                match std::fs::remove_file(game.join("mods").join(name)) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(format!("не удалось убрать мод буста {filename}: {e}")),
                }
            }
        }
        index.remove(&project_id);
        changed = true;
    }
    if changed {
        modrinth::save_index(instance_id, &index)?;
    }
    Ok(())
}

fn save_boost_state(
    instance_id: &str,
    enabled: bool,
    owned: Vec<FpsBoostMod>,
    skipped: Vec<String>,
    video: BTreeMap<String, Option<String>>,
    mc_version: String,
    loader: String,
) -> Result<Instance, String> {
    let lock = instances::instance_sync_lock(instance_id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut instance = instances::load_instance(instance_id)?;
    instance.fps_boost = enabled;
    instance.fps_boost_mods = owned;
    instance.fps_boost_skipped = skipped;
    instance.fps_boost_video = video;
    instance.fps_boost_mc_version = mc_version;
    instance.fps_boost_loader = loader;
    instances::save_instance(&instance)?;
    Ok(instance)
}

async fn enable(app: Option<&AppHandle>, instance_id: &str) -> Result<FpsBoostResult, String> {
    let mut instance = instances::load_instance(instance_id)?;
    if instance.mc_version.trim().is_empty() {
        return Err("у инстанса не указана версия Minecraft".into());
    }
    let game = instances::ensure_dirs(instance_id)?;
    // Версию или загрузчик сменили при включённом бусте: старый набор снимаем
    // целиком и ставим заново под новую цель, иначе в сборке останутся моды
    // чужого загрузчика.
    if instance.fps_boost && (instance.fps_boost_mc_version != instance.mc_version || instance.fps_boost_loader != instance.loader) {
        remove_owned(instance_id, &game, &instance.fps_boost_mods)?;
        restore_video(&game, &instance.fps_boost_video)?;
        instance = save_boost_state(instance_id, false, Vec::new(), Vec::new(), BTreeMap::new(), String::new(), String::new())?;
    }
    let mc_version = instance.mc_version.clone();
    let loader = instance.loader.clone();
    let video = if instance.fps_boost { instance.fps_boost_video.clone() } else { apply_video(&game)? };
    let mut owned = instance.fps_boost_mods.clone();
    // Состояние фиксируем до скачивания модов: если установка прервётся,
    // выключение всё равно вернёт графику и снимет уже поставленное.
    save_boost_state(instance_id, true, owned.clone(), instance.fps_boost_skipped.clone(), video.clone(), mc_version.clone(), loader.clone())?;

    let mut installed = Vec::new();
    let mut skipped = Vec::new();
    let index = modrinth::installed(instance_id).unwrap_or_default();
    let mut names = existing_names(instance_id, &index);
    let optifine = present(&names, "optifine") || present(&names, "optifabric");
    for slot in boost_slots(&loader, &mc_version) {
        if slot.counts.iter().any(|slug| present(&names, slug)) {
            continue;
        }
        if slot.optifine_clash && optifine {
            skipped.push(slot.install[0].to_string());
            continue;
        }
        let mut done = false;
        for &slug in slot.install {
            let loaders = vec![loader.clone()];
            let Ok(versions) = modrinth::versions(slug, &loaders, &[]).await else { continue };
            let Some(version) = choose_version(&versions, &mc_version, &loader) else { continue };
            let version_id = version.id.clone();
            let project_id = version.project_id.clone();
            let before = modrinth::installed(instance_id).unwrap_or_default();
            let result = modrinth::install_version_inner(app, &version_id, instance_id, None).await;
            let after = modrinth::installed(instance_id).unwrap_or_default();
            merge_owned(&mut owned, owned_diff(&before, &after));
            if after.contains_key(&project_id) {
                match result {
                    Ok(result) => installed.extend(result.installed),
                    Err(_) => installed.push(slug.to_string()),
                }
                names = existing_names(instance_id, &after);
                done = true;
                break;
            }
        }
        if !done {
            skipped.push(slot.install[0].to_string());
        }
    }
    let saved = save_boost_state(instance_id, true, owned, skipped.clone(), video, mc_version, loader)?;
    Ok(FpsBoostResult { instance: saved, installed, skipped })
}

fn disable(instance_id: &str) -> Result<FpsBoostResult, String> {
    let instance = instances::load_instance(instance_id)?;
    let game = instances::ensure_dirs(instance_id)?;
    remove_owned(instance_id, &game, &instance.fps_boost_mods)?;
    restore_video(&game, &instance.fps_boost_video)?;
    let saved = save_boost_state(instance_id, false, Vec::new(), Vec::new(), BTreeMap::new(), String::new(), String::new())?;
    Ok(FpsBoostResult { instance: saved, installed: Vec::new(), skipped: Vec::new() })
}

/// Включает или выключает буст. Повторное включение доустанавливает недостающие
/// моды набора, поэтому его можно вызывать при каждом сохранении настроек.
pub async fn set_fps_boost(app: Option<&AppHandle>, instance_id: &str, on: bool) -> Result<FpsBoostResult, String> {
    instances::validate_id(instance_id)?;
    let _install_guard = instances::lock_instance_install(instance_id).await;
    let _operation = instances::try_begin_instance_operation(instance_id)?;
    if on {
        enable(app, instance_id).await
    } else {
        disable(instance_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_follow_the_loader() {
        assert_eq!(boost_slots("fabric", "1.21.1").len(), 9);
        assert_eq!(boost_slots("forge", "1.20.1").len(), 7);
        assert_eq!(boost_slots("forge", "1.12.2").len(), 3);
        assert_eq!(boost_slots("forge", "1.7.10").len(), 0);
        assert_eq!(boost_slots("neoforge", "1.21.1").len(), 7);
        assert_eq!(boost_slots("vanilla", "1.21.1").len(), 0);
        assert!(BOOST_FLAGS.contains(&"-XX:+AlwaysPreTouch"));
        assert!(BOOST_FLAGS.contains(&"-XX:MaxGCPauseMillis=50"));
    }

    #[test]
    fn video_tuning_roundtrips() {
        let dir = std::env::temp_dir().join(format!("xd-fps-boost-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("options.txt"), "lang:ru_ru\nrenderDistance:12\n").unwrap();
        let previous = apply_video(&dir).unwrap();
        let text = std::fs::read_to_string(dir.join("options.txt")).unwrap();
        assert!(text.contains("renderDistance:8"));
        assert!(text.contains("lang:ru_ru"));
        restore_video(&dir, &previous).unwrap();
        let text = std::fs::read_to_string(dir.join("options.txt")).unwrap();
        assert!(text.contains("renderDistance:12"));
        assert!(!text.contains("maxFps:"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
