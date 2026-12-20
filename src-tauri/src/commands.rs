use crate::{discord_rpc, installers, instance_manager, instances, java, launch_core, microsoft_auth, paths, services, update};
use crate::instances::Instance;
use crate::paths::{Account, AppConfig, ConfigState};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::State;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    pub config: AppConfig,
    pub instances: Vec<Instance>,
    pub installed_versions: Vec<String>,
    pub release_versions: Vec<String>,
    pub ram_mb: u64,
    pub launcher_version: String,
}

/// Serialize first-run migration across bootstrap, list and launch. The
/// marker itself lives in instances.rs, outside this module.
fn ensure_default_locked(cfg: &AppConfig) -> Vec<Instance> {
    static MIGRATION_LOCK: std::sync::OnceLock<std::sync::Mutex<()>> =
        std::sync::OnceLock::new();
    let _guard = MIGRATION_LOCK
        .get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    instances::ensure_default(cfg)
}

/// Whole read-modify-write under one lock. Returns the redacted config that
/// is safe to send to the WebView.
fn update_config<F>(state: &ConfigState, mutate: F) -> Result<AppConfig, String>
where
    F: FnOnce(&mut AppConfig),
{
    let _guard = state.mutation_guard();
    let mut cfg = state.lock().clone();
    mutate(&mut cfg);
    cfg.validate();
    paths::save_config(&cfg)?;
    *state.lock() = cfg.clone();
    Ok(cfg.redacted())
}

/// Same lock discipline for mutations that can fail validation: a failed
/// mutation must not save an unchanged config or mask its own error.
fn update_config_result<F>(state: &ConfigState, mutate: F) -> Result<AppConfig, String>
where
    F: FnOnce(&mut AppConfig) -> Result<(), String>,
{
    let _guard = state.mutation_guard();
    let mut cfg = state.lock().clone();
    mutate(&mut cfg)?;
    cfg.validate();
    paths::save_config(&cfg)?;
    *state.lock() = cfg.clone();
    Ok(cfg.redacted())
}

fn base64_encoded_len_limit(max_bytes: usize) -> usize {
    ((max_bytes + 2) / 3) * 4 + 1024
}

fn validate_delete_content_kind(kind: &str) -> Result<(), String> {
    if matches!(kind, "mods" | "resourcepacks" | "shaderpacks" | "worlds") {
        Ok(())
    } else {
        Err("этот тип контента нельзя удалять через эту команду".into())
    }
}

fn open_folder_target(path: Option<&str>) -> Result<PathBuf, String> {
    match path {
        Some("@versions") => Ok(paths::versions_dir()),
        Some("@mods") => Ok(paths::mods_dir()),
        Some("@logs") => Ok(paths::mc_dir().join("logs")),
        Some("@runtime") => Ok(paths::runtime_dir()),
        Some("@instances") => Ok(paths::instances_dir()),
        Some("@exports") => Ok(paths::mc_dir().join("exports")),
        Some("@config") | None => Ok(paths::mc_dir()),
        Some(_) => Err("можно открывать только известные папки лаунчера".into()),
    }
}

#[tauri::command]
pub async fn get_bootstrap(state: State<'_, ConfigState>) -> Result<Bootstrap, String> {
    let handle = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || build_bootstrap(&handle))
        .await
        .map_err(|e| e.to_string())?
}

fn build_bootstrap(state: &ConfigState) -> Result<Bootstrap, String> {
    let snapshot = state.lock().clone();
    let instances = ensure_default_locked(&snapshot);
    let mut cfg = state.lock().clone();
    let selected_valid = instances.iter().any(|i| i.id == cfg.selected_instance);
    // Only repair the selection we started from. If the user changed it
    // while migration/scanning ran, their newer choice wins.
    if !selected_valid && cfg.selected_instance == snapshot.selected_instance {
        let _guard = state.mutation_guard();
        let mut current = state.lock().clone();
        if current.selected_instance == snapshot.selected_instance
            && !instances.iter().any(|i| i.id == current.selected_instance)
        {
            if let Some(first) = instances.first() {
                current.selected_instance = first.id.clone();
                current.last_version = first.mc_version.clone();
                current.last_loader = first.loader.clone();
            } else {
                current.selected_instance.clear();
            }
            current.validate();
            if let Err(error) = paths::save_config(&current) {
                eprintln!("xdlauncher: bootstrap selection repair was not saved: {error}");
            }
            *state.lock() = current.clone();
            cfg = current;
        } else {
            cfg = current;
        }
    }
    Ok(Bootstrap {
        config: cfg.redacted(),
        instances,
        installed_versions: paths::installed_versions(),
        release_versions: Vec::new(),
        ram_mb: system_ram_mb(),
        launcher_version: crate::constants::LAUNCHER_VERSION.into(),
    })
}

#[tauri::command]
pub async fn get_release_versions() -> Result<Vec<String>, String> {
    installers::release_versions().await
}

#[tauri::command]
pub async fn get_loader_versions(loader: String, mc_version: String, state: State<'_, ConfigState>) -> Result<Vec<installers::LoaderVersion>, String> {
    let cfg = state.lock().clone();
    installers::loader_versions(&cfg, &loader, &mc_version).await
}

#[tauri::command]
pub async fn save_config(
    config: serde_json::Value,
    state: State<'_, ConfigState>,
) -> Result<AppConfig, String> {
    let handle = state.inner().clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let mut incoming = paths::config_from_value(config)?;
        update_config(&handle, |current| {
            // The WebView only ever sees redacted accounts; restore the
            // real secrets instead of overwriting them with blanks.
            incoming.preserve_secrets_from(current);
            let available = instances::list_instances();
            if !available.iter().any(|i| i.id == incoming.selected_instance) {
                incoming.selected_instance =
                    available.first().map(|i| i.id.clone()).unwrap_or_default();
            }
            *current = incoming;
        })
    })
    .await
    .map_err(|e| e.to_string())?;
    if let Ok(cfg) = &result {
        discord_rpc::set_enabled(cfg.discord_rpc);
    }
    result
}

fn remember_instance(state: &ConfigState, instance: &Instance) -> Result<AppConfig, String> {
    let id = instance.id.clone();
    let version = instance.mc_version.clone();
    let loader = instance.loader.clone();
    update_config(state, |cfg| {
        cfg.selected_instance = id;
        cfg.last_version = version;
        cfg.last_loader = loader;
    })
}

#[derive(Debug, Deserialize)]
pub struct LaunchRequest {
    pub version: String,
    pub loader: String,
    #[serde(default)]
    pub instance_id: Option<String>,
    #[serde(default)]
    pub quick_play_kind: Option<String>,
    #[serde(default)]
    pub quick_play_value: Option<String>,
}

#[tauri::command]
pub async fn launch_game(
    app: tauri::AppHandle,
    request: LaunchRequest,
    state: State<'_, ConfigState>,
) -> Result<String, String> {
    let handle = state.inner().clone();
    let snapshot = handle.lock().clone();
    let available = tauri::async_runtime::spawn_blocking(move || {
        ensure_default_locked(&snapshot)
    })
    .await
    .map_err(|e| e.to_string())?;
    let cfg = handle.lock().clone();
    let wanted = request
        .instance_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .or_else(|| {
            if cfg.selected_instance.trim().is_empty() {
                None
            } else {
                Some(cfg.selected_instance.clone())
            }
        });
    let instance = wanted
        .and_then(|id| instances::load_instance(&id).ok())
        .or_else(|| available.into_iter().next())
        .ok_or_else(|| "сначала создай инстанс".to_string())?;
    let version = if instance.mc_version.trim().is_empty() {
        request.version.clone()
    } else {
        instance.mc_version.clone()
    };
    if version.trim().is_empty() {
        return Err("у инстанса не выбрана версия Minecraft".into());
    }
    let loader = if instance.loader.trim().is_empty() {
        request.loader.clone()
    } else {
        instance.loader.clone()
    };
    instances::ensure_instance_launchable(&instance.id)?;
    let selected = if cfg.accounts.is_empty() {
        0
    } else {
        cfg.selected_account.clamp(0, cfg.accounts.len() as i64 - 1) as usize
    };
    let mut account = cfg.accounts.get(selected).cloned().unwrap_or_else(|| microsoft_auth::offline("Player"));
    if !instance.account_username.trim().is_empty() {
        if let Some(found) = cfg.accounts.iter().find(|a| a.username.eq_ignore_ascii_case(instance.account_username.trim())) {
            account = found.clone();
        }
    }
    // Refresh Microsoft here, where the current ConfigState is available,
    // and persist only the account. The effective launch config below may
    // contain instance overrides and must never become the global config.
    if account.type_ == "microsoft" && !account.refresh_token.trim().is_empty() {
        if let Ok(fresh) = microsoft_auth::complete_refresh(&account.refresh_token).await {
            let old_uuid = account.uuid.clone();
            let old_username = account.username.clone();
            account.username = fresh.username;
            account.uuid = fresh.uuid;
            account.token = fresh.token;
            account.refresh_token = fresh.refresh_token;
            let updated = account.clone();
            let _guard = handle.mutation_guard();
            let mut current = handle.lock().clone();
            if let Some(existing) = current.accounts.iter_mut().find(|a| {
                a.type_ == "microsoft"
                    && ((!old_uuid.trim().is_empty()
                        && a.uuid.eq_ignore_ascii_case(old_uuid.trim()))
                        || a.username.eq_ignore_ascii_case(old_username.trim()))
            }) {
                *existing = updated;
                current.validate();
                if let Err(error) = paths::save_config(&current) {
                    eprintln!("xdlauncher: refreshed Microsoft account was not saved: {error}");
                }
                *handle.lock() = current;
            }
            drop(_guard);
            // Already refreshed and saved; do not let launch_core refresh
            // a second time or persist the effective config.
            account.refresh_token.clear();
        }
    }
    // The launch copy never carries a refresh token: refresh and saving
    // the updated account already happened above against the real state,
    // and launch_core must not refresh again or persist the effective
    // (redacted, instance-overridden) config as the global one.
    account.refresh_token.clear();
    let selected_id = instance.id.clone();
    let selected_version = version.clone();
    let selected_loader = loader.clone();
    let mut effective_cfg = match update_config(&handle, |current| {
        current.selected_instance = selected_id;
        current.last_version = selected_version;
        current.last_loader = selected_loader;
    }) {
        Ok(cfg) => cfg,
        Err(error) => {
            eprintln!("xdlauncher: launch selection was not saved: {error}");
            let mut cfg = handle.lock().clone();
            cfg.selected_instance = instance.id.clone();
            cfg.last_version = version.clone();
            cfg.last_loader = loader.clone();
            cfg.validate();
            *handle.lock() = cfg.clone();
            cfg.redacted()
        }
    };
    if instance.ram_mb > 0 {
        effective_cfg.ram = instance.ram_mb.clamp(1024, 65536);
    }
    if !instance.java_path.trim().is_empty() {
        effective_cfg.java_path = instance.java_path.trim().chars().take(500).collect();
        effective_cfg.java_auto = false;
    }
    if instance.fps_boost {
        // Флаги буста стоят левее пользовательских аргументов: свой -XX игрока сильнее.
        let boost = crate::fps_boost::flags_string();
        effective_cfg.java_args = if effective_cfg.java_args.trim().is_empty() {
            boost
        } else {
            format!("{boost} {}", effective_cfg.java_args.trim())
        };
    }
    if !instance.java_args.trim().is_empty() {
        if !effective_cfg.java_args.trim().is_empty() {
            effective_cfg.java_args.push(' ');
        }
        effective_cfg.java_args.push_str(instance.java_args.trim());
        effective_cfg.java_args = effective_cfg.java_args.chars().take(4000).collect();
    }
    if instance.resolution_w > 0 {
        effective_cfg.resolution_w = instance.resolution_w.clamp(320, 7680);
    }
    if instance.resolution_h > 0 {
        effective_cfg.resolution_h = instance.resolution_h.clamp(240, 4320);
    }
    let quick_play_kind = request.quick_play_kind.clone().unwrap_or_default();
    let quick_play_value = request.quick_play_value.clone().unwrap_or_default();
    let version_numbers: Vec<i64> = version
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse().ok())
        .collect();
    // Новая нумерация Minecraft (26.x) идёт после 1.21: major > 1 тоже
    // поддерживает quick-play в мир, а не только 1.20+.
    let quick_world_supported = match (version_numbers.first(), version_numbers.get(1)) {
        (Some(&1), Some(&minor)) => minor >= 20,
        (Some(&major), _) => major > 1,
        _ => false,
    };
    let quick_play_kind = if quick_play_kind == "world" && !quick_world_supported {
        String::new()
    } else {
        quick_play_kind
    };
    launch_core::run(
        app,
        launch_core::LaunchContext {
            cfg: effective_cfg,
            account,
            mc_version: version,
            loader,
            instance,
            quick_play_kind,
            quick_play_value,
        },
    )
    .await
}

#[tauri::command]
pub async fn list_instances(state: State<'_, ConfigState>) -> Result<Vec<Instance>, String> {
    let cfg = state.lock().clone();
    tauri::async_runtime::spawn_blocking(move || ensure_default_locked(&cfg))
        .await
        .map_err(|e| e.to_string())
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct CreateInstanceRequest {
    pub name: String,
    pub mc_version: String,
    pub loader: String,
    pub loader_version: String,
    pub group: String,
    pub icon: String,
    pub notes: String,
}

#[tauri::command]
pub async fn create_instance(
    request: CreateInstanceRequest,
    state: State<'_, ConfigState>,
) -> Result<Instance, String> {
    let handle = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let instance = instances::create_instance(
            &request.name,
            &request.mc_version,
            &request.loader,
            &request.loader_version,
            &request.group,
            &request.icon,
            &request.notes,
        )?;
        remember_instance(&handle, &instance)?;
        Ok(instance)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn update_instance(
    instance: Instance,
    state: State<'_, ConfigState>,
) -> Result<Instance, String> {
    let handle = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let updated = instances::update_instance(instance)?;
        if handle.lock().selected_instance == updated.id {
            remember_instance(&handle, &updated)?;
        }
        Ok(updated)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn duplicate_instance(
    id: String,
    name: String,
    state: State<'_, ConfigState>,
) -> Result<Instance, String> {
    let handle = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let instance = instances::duplicate_instance(&id, &name)?;
        remember_instance(&handle, &instance)?;
        Ok(instance)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn delete_instance(
    id: String,
    state: State<'_, ConfigState>,
) -> Result<Vec<Instance>, String> {
    let handle = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        instances::delete_instance(&id)?;
        let remaining = instances::list_instances();
        let needs_repair = {
            let cfg = handle.lock();
            cfg.selected_instance == id
                || !remaining.iter().any(|i| i.id == cfg.selected_instance)
        };
        if needs_repair {
            update_config(&handle, |cfg| {
                if cfg.selected_instance == id
                    || !remaining.iter().any(|i| i.id == cfg.selected_instance)
                {
                    if let Some(first) = remaining.first() {
                        cfg.selected_instance = first.id.clone();
                        cfg.last_version = first.mc_version.clone();
                        cfg.last_loader = first.loader.clone();
                    } else {
                        cfg.selected_instance.clear();
                        cfg.last_version.clear();
                        cfg.last_loader = "vanilla".into();
                    }
                }
            })?;
        }
        Ok(remaining)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn select_instance(
    id: String,
    state: State<'_, ConfigState>,
) -> Result<AppConfig, String> {
    let handle = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let instance = instances::load_instance(&id)?;
        remember_instance(&handle, &instance)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_instance_content(id: String) -> Result<instances::InstanceContent, String> {
    tauri::async_runtime::spawn_blocking(move || instances::get_content(&id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn toggle_instance_content(
    id: String,
    kind: String,
    filename: String,
    enabled: bool,
) -> Result<instances::InstanceContent, String> {
    if !matches!(kind.as_str(), "mods" | "resourcepacks" | "shaderpacks") {
        return Err("этот тип контента нельзя включать и выключать".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        instances::toggle_content(&id, &kind, &filename, enabled)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn delete_instance_content(
    id: String,
    kind: String,
    filename: String,
) -> Result<instances::InstanceContent, String> {
    validate_delete_content_kind(&kind)?;
    tauri::async_runtime::spawn_blocking(move || {
        instances::delete_content(&id, &kind, &filename)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn open_instance_folder(id: String, kind: String) -> Result<(), String> {
    if !matches!(
        kind.as_str(),
        "mods" | "resourcepacks" | "shaderpacks" | "worlds" | "screenshots" | "logs"
            | "config" | "game" | "instance"
    ) {
        return Err("неизвестный тип папки инстанса".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        open_path(instances::open_target(&id, &kind)?)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn export_instance(id: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || instances::export_instance(&id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn import_instance(
    path: String,
    state: State<'_, ConfigState>,
) -> Result<Instance, String> {
    let handle = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = handle.lock().clone();
        let instance =
            instances::import_instance_zip(&path, &cfg.last_version, &cfg.last_loader)?;
        remember_instance(&handle, &instance)?;
        Ok(instance)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn import_instance_file(
    filename: String,
    data_base64: String,
    state: State<'_, ConfigState>,
) -> Result<Instance, String> {
    const MAX_IMPORT_BYTES: usize = 512 * 1024 * 1024;
    if !filename.to_lowercase().ends_with(".zip") {
        return Err("для импорта нужен ZIP-файл инстанса".into());
    }
    if data_base64.len() > base64_encoded_len_limit(MAX_IMPORT_BYTES) {
        return Err("файл инстанса слишком большой".into());
    }
    let handle = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = STANDARD
            .decode(&data_base64)
            .map_err(|_| "не удалось прочитать файл инстанса".to_string())?;
        if bytes.is_empty() || bytes.len() > MAX_IMPORT_BYTES {
            return Err("файл инстанса пустой или слишком большой".into());
        }
        static COUNTER: std::sync::atomic::AtomicU64 =
            std::sync::atomic::AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let counter = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = std::env::temp_dir().join(format!(
            "xdlauncher-import-{}-{nanos}-{counter}.zip",
            std::process::id()
        ));
        std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
        let cfg = handle.lock().clone();
        let result = instances::import_instance_zip(
            &tmp.to_string_lossy(),
            &cfg.last_version,
            &cfg.last_loader,
        );
        let _ = std::fs::remove_file(&tmp);
        let instance = result?;
        remember_instance(&handle, &instance)?;
        Ok(instance)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn list_instance_files(id: String, path: String) -> Result<Vec<instance_manager::InstanceFile>, String> {
    tauri::async_runtime::spawn_blocking(move || instance_manager::list_files(&id, &path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn read_instance_file(id: String, path: String) -> Result<instance_manager::InstanceTextFile, String> {
    tauri::async_runtime::spawn_blocking(move || instance_manager::read_text_file(&id, &path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn write_instance_file(id: String, path: String, content: String) -> Result<instance_manager::InstanceTextFile, String> {
    if content.len() > 2_000_000 {
        return Err("файл слишком большой для встроенного редактора".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        instance_manager::write_text_file(&id, &path, &content)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn create_instance_entry(id: String, path: String, is_dir: bool) -> Result<instance_manager::InstanceFile, String> {
    tauri::async_runtime::spawn_blocking(move || instance_manager::create_entry(&id, &path, is_dir))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn rename_instance_entry(id: String, path: String, new_name: String) -> Result<instance_manager::InstanceFile, String> {
    tauri::async_runtime::spawn_blocking(move || {
        instance_manager::rename_entry(&id, &path, &new_name)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn delete_instance_entry(id: String, path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || instance_manager::delete_entry(&id, &path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn duplicate_instance_entry(id: String, path: String) -> Result<instance_manager::InstanceFile, String> {
    tauri::async_runtime::spawn_blocking(move || instance_manager::duplicate_entry(&id, &path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn upload_instance_file(id: String, path: String, filename: String, data_base64: String) -> Result<instance_manager::InstanceFile, String> {
    const MAX_UPLOAD_BYTES: usize = 128 * 1024 * 1024;
    if data_base64.len() > base64_encoded_len_limit(MAX_UPLOAD_BYTES) {
        return Err("файл больше 128 МБ".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let data = STANDARD.decode(&data_base64).map_err(|e| e.to_string())?;
        if data.len() > MAX_UPLOAD_BYTES {
            return Err("файл больше 128 МБ".into());
        }
        instance_manager::upload_file(&id, &path, &filename, &data)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn open_instance_entry(id: String, path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || open_instance_entry_blocking(&id, &path))
        .await
        .map_err(|e| e.to_string())?
}

fn open_instance_entry_blocking(id: &str, path: &str) -> Result<(), String> {
    let target = instance_manager::open_target(id, path)?;
    if target.is_dir() {
        return open_path(target);
    }
    #[cfg(windows)]
    {
        // Explorer parses the comma in /select,<path> itself, so a comma or
        // quote in the file name would select the wrong thing. Open the
        // parent folder for those names instead.
        let target_text = target.to_string_lossy();
        if target_text.contains(',') || target_text.contains('"') {
            if let Some(parent) = target.parent() {
                return open_path(parent.to_path_buf());
            }
        }
        std::process::Command::new("explorer")
            .arg(format!("/select,{target_text}"))
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("-R")
            .arg(&target)
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        if let Some(parent) = target.parent() {
            return open_path(parent.to_path_buf());
        }
        Ok(())
    }
}

#[tauri::command]
pub async fn list_instance_logs(id: String) -> Result<Vec<instance_manager::InstanceLog>, String> {
    tauri::async_runtime::spawn_blocking(move || instance_manager::list_logs(&id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn read_instance_log(id: String, path: String) -> Result<instance_manager::InstanceTextFile, String> {
    tauri::async_runtime::spawn_blocking(move || instance_manager::read_log(&id, &path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn delete_instance_log(id: String, path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || instance_manager::delete_log(&id, &path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn list_instance_servers(id: String) -> Result<Vec<instance_manager::InstanceServer>, String> {
    tauri::async_runtime::spawn_blocking(move || instance_manager::list_servers(&id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn save_instance_server(id: String, index: Option<usize>, name: String, address: String) -> Result<Vec<instance_manager::InstanceServer>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        instance_manager::save_server(&id, index, &name, &address)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn delete_instance_server(id: String, index: usize) -> Result<Vec<instance_manager::InstanceServer>, String> {
    tauri::async_runtime::spawn_blocking(move || instance_manager::delete_server(&id, index))
        .await
        .map_err(|e| e.to_string())?
}

fn validate_account(account: &Account) -> Result<(), String> {
    if account.username.trim().is_empty() {
        return Err("аккаунт без имени сохранить нельзя".into());
    }
    if !matches!(
        account.type_.as_str(),
        "offline" | "microsoft" | "elyby" | "xdaccount"
    ) {
        return Err("неизвестный тип аккаунта".into());
    }
    if account.token.trim().is_empty() {
        return Err("сервер не вернул токен аккаунта".into());
    }
    if account.type_ != "offline" && account.uuid.trim().is_empty() {
        return Err("сервер не вернул UUID аккаунта".into());
    }
    if account.type_ == "microsoft" && account.refresh_token.trim().is_empty() {
        return Err("Microsoft не вернул refresh token".into());
    }
    Ok(())
}

fn same_account(a: &Account, b: &Account) -> bool {
    a.type_ == b.type_
        && ((!a.uuid.trim().is_empty()
            && !b.uuid.trim().is_empty()
            && a.uuid.eq_ignore_ascii_case(b.uuid.trim()))
            || a.username.eq_ignore_ascii_case(b.username.trim()))
}

fn upsert_account(cfg: &mut AppConfig, mut account: Account) -> Result<(), String> {
    account.username = account.username.trim().chars().take(64).collect();
    validate_account(&account)?;
    if let Some(index) = cfg.accounts.iter().position(|a| same_account(a, &account)) {
        if account.avatar_url.is_empty() {
            account.avatar_url = cfg.accounts[index].avatar_url.clone();
        }
        cfg.accounts[index] = account;
        cfg.selected_account = index as i64;
    } else {
        cfg.accounts.push(account);
        cfg.selected_account = (cfg.accounts.len() - 1) as i64;
    }
    Ok(())
}

fn remove_account_at(cfg: &mut AppConfig, index: usize) -> Result<(), String> {
    if index >= cfg.accounts.len() {
        return Err("аккаунт не найден".into());
    }
    cfg.accounts.remove(index);
    if cfg.accounts.is_empty() {
        cfg.selected_account = 0;
    } else if (index as i64) < cfg.selected_account {
        cfg.selected_account -= 1;
    } else if (index as i64) == cfg.selected_account {
        cfg.selected_account = cfg
            .selected_account
            .min(cfg.accounts.len() as i64 - 1)
            .max(0);
    }
    Ok(())
}

#[tauri::command]
pub async fn add_offline_account(username: String, state: State<'_, ConfigState>) -> Result<AppConfig, String> {
    if username.trim().is_empty() {
        return Err("укажи ник офлайн-аккаунта".into());
    }
    let handle = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let account = microsoft_auth::offline(&username);
        update_config_result(&handle, |cfg| upsert_account(cfg, account))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn login_elyby(username: String, password: String, state: State<'_, ConfigState>) -> Result<AppConfig, String> {
    let account = microsoft_auth::elyby(&username, &password).await?;
    add_account(account, state.inner()).await
}

#[tauri::command]
pub async fn login_xdaccount(username: String, password: String, state: State<'_, ConfigState>) -> Result<AppConfig, String> {
    let account = microsoft_auth::xd_login(&username, &password).await?;
    add_account(account, state.inner()).await
}

#[tauri::command]
pub async fn register_xdaccount(username: String, password: String, state: State<'_, ConfigState>) -> Result<AppConfig, String> {
    let account = microsoft_auth::xd_register(&username, &password).await?;
    add_account(account, state.inner()).await
}

#[tauri::command]
pub async fn login_microsoft(state: State<'_, ConfigState>) -> Result<AppConfig, String> {
    let account = microsoft_auth::login().await?.into_account();
    add_account(account, state.inner()).await
}

async fn add_account(account: Account, state: &ConfigState) -> Result<AppConfig, String> {
    validate_account(&account)?;
    let handle = state.clone();
    tauri::async_runtime::spawn_blocking(move || {
        update_config_result(&handle, |cfg| upsert_account(cfg, account))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn remove_account(index: usize, state: State<'_, ConfigState>) -> Result<AppConfig, String> {
    let handle = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        update_config_result(&handle, |cfg| remove_account_at(cfg, index))
    })
    .await
    .map_err(|e| e.to_string())?
}

async fn fetch_account_avatar(account: Account) -> Option<(String, String)> {
    let username = account.username.clone();
    let token = (!account.token.trim().is_empty()).then(|| account.token.clone());
    let mut profile = None;
    if let Some(token) = token.as_deref() {
        profile = tokio::time::timeout(
            std::time::Duration::from_secs(8),
            services::xd_profile(Some(token), Some(&username)),
        )
        .await
        .ok()
        .and_then(Result::ok)
        .filter(|profile| profile.username.eq_ignore_ascii_case(&username));
    }
    if profile.is_none() {
        profile = tokio::time::timeout(
            std::time::Duration::from_secs(8),
            services::xd_profile(None, Some(&username)),
        )
        .await
        .ok()
        .and_then(Result::ok)
        .filter(|profile| profile.username.eq_ignore_ascii_case(&username));
    }
    profile.map(|profile| {
        (
            username,
            profile
                .avatar
                .filter(|url| paths::is_valid_avatar_url(url))
                .unwrap_or_default(),
        )
    })
}

#[tauri::command]
pub async fn refresh_account_avatars(state: State<'_, ConfigState>) -> Result<AppConfig, String> {
    let handle = state.inner().clone();
    let targets: Vec<Account> = handle
        .lock()
        .accounts
        .iter()
        .filter(|a| a.type_ == "xdaccount" && !a.username.trim().is_empty())
        .cloned()
        .collect();
    let mut targets = targets;
    let mut seen_usernames: Vec<String> = Vec::new();
    targets.retain(|account| {
        let key = account.username.to_lowercase();
        if seen_usernames.contains(&key) {
            false
        } else {
            seen_usernames.push(key);
            true
        }
    });
    let mut updates = Vec::new();
    // At most four profile requests in flight, each with its own timeout.
    for chunk in targets.chunks(4) {
        let mut tasks = Vec::new();
        for account in chunk.iter().cloned() {
            tasks.push(tauri::async_runtime::spawn(fetch_account_avatar(account)));
        }
        for task in tasks {
            if let Ok(Some(update)) = task.await {
                updates.push(update);
            }
        }
    }
    if updates.is_empty() {
        return Ok(handle.lock().redacted());
    }
    let changed = {
        let cfg = handle.lock();
        updates.iter().any(|(username, avatar_url)| {
            cfg.accounts.iter().any(|account| {
                account.type_ == "xdaccount"
                    && account.username.eq_ignore_ascii_case(username)
                    && account.avatar_url != *avatar_url
            })
        })
    };
    if !changed {
        return Ok(handle.lock().redacted());
    }
    update_config(&handle, |cfg| {
        for (username, avatar_url) in &updates {
            if let Some(account) = cfg.accounts.iter_mut().find(|account| {
                account.type_ == "xdaccount"
                    && account.username.eq_ignore_ascii_case(username)
            }) {
                account.avatar_url = avatar_url.clone();
            }
        }
    })
}

#[tauri::command]
pub async fn java_major(version: String) -> i32 {
    java::get_java_major(&version).await
}

#[tauri::command]
pub async fn modrinth_search(query: String, project_type: String, version: String, loader: String) -> Result<Vec<services::ModrinthHit>, String> {
    services::modrinth_search(&query, &project_type, &version, &loader, 25).await
}

#[tauri::command]
pub async fn modrinth_install(project_id: String, version: String, loader: String, instance_id: Option<String>) -> Result<String, String> {
    services::install_modrinth_project(&project_id, &version, &loader, instance_id.as_deref()).await
}

#[tauri::command]
pub async fn get_modrinth_versions() -> Result<Vec<String>, String> {
    services::modrinth_game_versions().await
}

fn backend_xd_token(state: &ConfigState, supplied: Option<String>) -> Option<String> {
    let cfg = state.lock();
    if !cfg.accounts.is_empty() {
        let selected = cfg
            .selected_account
            .clamp(0, cfg.accounts.len() as i64 - 1) as usize;
        let account = &cfg.accounts[selected];
        if account.type_ == "xdaccount" && !account.token.trim().is_empty() {
            return Some(account.token.clone());
        }
    }
    supplied.filter(|token| !token.trim().is_empty() && token != "***")
}

#[tauri::command]
pub async fn xd_mods(query: String, token: Option<String>, state: State<'_, ConfigState>) -> Result<Vec<services::ModItem>, String> {
    let token = backend_xd_token(state.inner(), token);
    services::xd_mods(&query, token.as_deref()).await
}

#[tauri::command]
pub async fn xd_download_mod(id: i64, instance_id: Option<String>) -> Result<String, String> {
    services::xd_download_mod(id, instance_id.as_deref()).await
}

#[tauri::command]
pub async fn gallery(kind: String) -> Result<Vec<services::GalleryItem>, String> {
    services::xd_gallery(&kind).await
}

#[tauri::command]
pub async fn profile(token: Option<String>, user: Option<String>, state: State<'_, ConfigState>) -> Result<services::ProfileData, String> {
    let token = backend_xd_token(state.inner(), token);
    let mut profile = services::xd_profile(token.as_deref(), user.as_deref()).await?;
    if let Some(avatar) = &profile.avatar {
        if !paths::is_valid_avatar_url(avatar) {
            profile.avatar = None;
        }
    }
    Ok(profile)
}

#[tauri::command]
pub async fn check_update() -> update::UpdateInfo {
    update::check().await
}

#[tauri::command]
pub async fn install_update(app: tauri::AppHandle) -> Result<(), String> {
    update::install(app).await
}

fn open_path(p: PathBuf) -> Result<(), String> {
    if !p.exists() {
        return Err("папка не найдена".into());
    }
    #[cfg(windows)]
    std::process::Command::new("explorer").arg(&p).spawn().map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    std::process::Command::new("open").arg(&p).spawn().map_err(|e| e.to_string())?;
    #[cfg(not(any(windows, target_os = "macos")))]
    std::process::Command::new("xdg-open").arg(&p).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn open_folder(path: Option<String>) -> Result<(), String> {
    let target = open_folder_target(path.as_deref())?;
    tauri::async_runtime::spawn_blocking(move || {
        // Only known launcher aliases reach this point, so creating the
        // folder is safe; arbitrary paths are rejected above.
        std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        open_path(target)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn open_url(url: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || microsoft_auth::open_url(&url))
        .await
        .map_err(|e| e.to_string())?
}

fn system_ram_mb() -> u64 {
    #[cfg(target_os = "windows")]
    {
        #[repr(C)]
        #[derive(Default)]
        struct MemoryStatusEx {
            length: u32,
            memory_load: u32,
            total_phys: u64,
            avail_phys: u64,
            total_page_file: u64,
            avail_page_file: u64,
            total_virtual: u64,
            avail_virtual: u64,
            avail_extended_virtual: u64,
        }
        extern "system" {
            fn GlobalMemoryStatusEx(status: *mut MemoryStatusEx) -> i32;
        }
        let mut status = MemoryStatusEx {
            length: std::mem::size_of::<MemoryStatusEx>() as u32,
            ..Default::default()
        };
        if unsafe { GlobalMemoryStatusEx(&mut status) } != 0 && status.total_phys > 0 {
            return status.total_phys / 1024 / 1024;
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(text) = std::fs::read_to_string("/proc/meminfo") {
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix("MemTotal:") {
                    if let Some(kb) = rest.split_whitespace().next().and_then(|v| v.parse::<u64>().ok()) {
                        if kb > 0 { return kb / 1024; }
                    }
                }
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(output) = std::process::Command::new("/usr/sbin/sysctl")
            .args(["-n", "hw.memsize"])
            .output()
        {
            if let Ok(bytes) = String::from_utf8_lossy(&output.stdout).trim().parse::<u64>() {
                if bytes > 0 { return bytes / 1024 / 1024; }
            }
        }
    }
    8192
}

// ---------- каталог Modrinth (browse как в Modrinth App) ----------

#[tauri::command]
pub async fn modrinth_browse(query: String, filters: String, index: String, offset: u32, limit: u32) -> Result<serde_json::Value, String> {
    crate::modrinth::search(&query, &filters, &index, offset, limit).await
}

#[tauri::command]
pub async fn modrinth_tags(kind: String) -> Result<serde_json::Value, String> {
    crate::modrinth::tags(&kind).await
}

#[tauri::command]
pub async fn modrinth_project(id: String) -> Result<serde_json::Value, String> {
    crate::modrinth::project(&id).await
}

#[tauri::command]
pub async fn modrinth_project_versions(id: String, loaders: Vec<String>, game_versions: Vec<String>) -> Result<Vec<services::ModrinthVersion>, String> {
    crate::modrinth::versions(&id, &loaders, &game_versions).await
}

#[tauri::command]
pub async fn modrinth_install_version(app: tauri::AppHandle, version_id: String, instance_id: String, world: Option<String>) -> Result<crate::modrinth::InstallResult, String> {
    crate::modrinth::install_version(Some(&app), &version_id, &instance_id, world.as_deref()).await
}

#[tauri::command]
pub async fn modrinth_install_modpack(app: tauri::AppHandle, version_id: String, icon: Option<String>) -> Result<instances::Instance, String> {
    crate::modrinth::install_modpack(Some(&app), &version_id, icon.as_deref().unwrap_or("chest")).await
}

#[tauri::command]
pub async fn modrinth_install_modpack_file(app: tauri::AppHandle, filename: String, data_base64: String, icon: Option<String>, state: State<'_, ConfigState>) -> Result<instances::Instance, String> {
    const MAX_MODPACK_BYTES: usize = 512 * 1024 * 1024;
    if data_base64.len() > base64_encoded_len_limit(MAX_MODPACK_BYTES) {
        return Err("файл модпака слишком большой".into());
    }
    let instance = crate::modrinth::install_modpack_from_bytes(Some(&app), &filename, &data_base64, icon.as_deref().unwrap_or("chest")).await?;
    let handle = state.inner().clone();
    let remembered = instance.clone();
    tauri::async_runtime::spawn_blocking(move || remember_instance(&handle, &remembered))
        .await
        .map_err(|e| e.to_string())??;
    Ok(instance)
}

#[tauri::command]
pub async fn modrinth_installed(instance_id: String) -> Result<std::collections::BTreeMap<String, crate::modrinth::InstalledProject>, String> {
    tauri::async_runtime::spawn_blocking(move || crate::modrinth::installed(&instance_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn set_fps_boost(app: tauri::AppHandle, instance_id: String, on: bool) -> Result<crate::fps_boost::FpsBoostResult, String> {
    crate::fps_boost::set_fps_boost(Some(&app), &instance_id, on).await
}

// ---------- внешние каталоги: Minecraft Inside, RuMinecraft, CurseForge ----------

#[tauri::command]
pub async fn source_browse(source: String, project_type: String, query: String, page: u32, per_page: u32, sort: String, game_version: String, loader: String) -> Result<serde_json::Value, String> {
    crate::sources::browse(&source, &project_type, &query, page, per_page, &sort, &game_version, &loader).await
}

#[tauri::command]
pub async fn source_project(source: String, project_type: String, id: String) -> Result<serde_json::Value, String> {
    crate::sources::project(&source, &project_type, &id).await
}

#[tauri::command]
pub async fn source_project_versions(source: String, project_type: String, id: String, loaders: Vec<String>, game_versions: Vec<String>) -> Result<Vec<services::ModrinthVersion>, String> {
    crate::sources::versions(&source, &project_type, &id, &loaders, &game_versions).await
}

#[tauri::command]
pub async fn source_install_version(app: tauri::AppHandle, source: String, project_type: String, project_id: String, version: services::ModrinthVersion, title: String, instance_id: String, world: Option<String>) -> Result<crate::modrinth::InstallResult, String> {
    crate::sources::install_version(Some(&app), &source, &project_type, &project_id, &version, &title, &instance_id, world.as_deref()).await
}

#[tauri::command]
pub async fn source_install_modpack(app: tauri::AppHandle, source: String, project_id: String, version: services::ModrinthVersion, title: String, icon: Option<String>) -> Result<instances::Instance, String> {
    crate::sources::install_modpack(Some(&app), &source, &project_id, &version, &title, icon.as_deref().unwrap_or("chest")).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_account(type_: &str, username: &str, token: &str) -> Account {
        Account {
            type_: type_.into(),
            username: username.into(),
            uuid: format!("uuid-{username}"),
            token: token.into(),
            refresh_token: if type_ == "microsoft" {
                "refresh".into()
            } else {
                String::new()
            },
            is_admin: false,
            avatar_url: String::new(),
            token_dpapi: String::new(),
            refresh_token_dpapi: String::new(),
            game_token: String::new(),
            game_token_dpapi: String::new(),
        }
    }

    #[test]
    fn delete_content_kind_is_allowlisted() {
        assert!(validate_delete_content_kind("mods").is_ok());
        assert!(validate_delete_content_kind("worlds").is_ok());
        assert!(validate_delete_content_kind("screenshots").is_err());
        assert!(validate_delete_content_kind("../mods").is_err());
    }

    #[test]
    fn open_folder_accepts_only_aliases() {
        assert!(open_folder_target(Some("@versions")).unwrap().ends_with("versions"));
        assert!(open_folder_target(None).unwrap().ends_with(".xdlauncher"));
        assert!(open_folder_target(Some("/tmp")).is_err());
        assert!(open_folder_target(Some("@unknown")).is_err());
    }

    #[test]
    fn base64_limit_covers_encoded_size() {
        assert!(base64_encoded_len_limit(3) >= 4);
        assert!(base64_encoded_len_limit(1024) > 1024);
    }

    #[test]
    fn upsert_dedupes_case_insensitively_and_keeps_avatar() {
        let mut cfg = AppConfig::default();
        let mut first = test_account("xdaccount", "Steve", "old");
        first.avatar_url = "https://xdlaunch.fun/avatars/a.png".into();
        upsert_account(&mut cfg, first).unwrap();
        upsert_account(&mut cfg, test_account("xdaccount", "steve", "new")).unwrap();
        assert_eq!(cfg.accounts.len(), 1);
        assert_eq!(cfg.accounts[0].token, "new");
        assert_eq!(cfg.accounts[0].avatar_url, "https://xdlaunch.fun/avatars/a.png");
        assert_eq!(cfg.selected_account, 0);
    }

    #[test]
    fn remove_account_adjusts_selection_and_rejects_bad_index() {
        let mut cfg = AppConfig::default();
        cfg.accounts = vec![
            test_account("offline", "A", "0"),
            test_account("offline", "B", "0"),
            test_account("offline", "C", "0"),
        ];
        cfg.selected_account = 2;
        remove_account_at(&mut cfg, 0).unwrap();
        assert_eq!(cfg.selected_account, 1);
        assert_eq!(cfg.accounts[1].username, "C");
        assert!(remove_account_at(&mut cfg, 99).is_err());
    }

    #[test]
    fn validate_account_rejects_empty_credentials() {
        assert!(validate_account(&test_account("xdaccount", "Steve", "")).is_err());
        let mut microsoft = test_account("microsoft", "Steve", "token");
        microsoft.refresh_token.clear();
        assert!(validate_account(&microsoft).is_err());
        assert!(validate_account(&test_account("offline", "Steve", "0")).is_ok());
    }

    #[test]
    fn xd_token_comes_from_backend_state_not_masked_frontend_value() {
        let mut cfg = AppConfig::default();
        cfg.accounts = vec![
            test_account("offline", "A", "0"),
            test_account("xdaccount", "B", "secret"),
        ];
        cfg.selected_account = 1;
        let state = ConfigState::new(cfg.clone());
        assert_eq!(
            backend_xd_token(&state, Some("***".into())),
            Some("secret".to_string())
        );
        cfg.selected_account = 0;
        let state = ConfigState::new(cfg);
        assert_eq!(backend_xd_token(&state, Some("***".into())), None);
    }
}
