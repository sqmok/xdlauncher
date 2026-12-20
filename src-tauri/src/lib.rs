mod commands;
mod constants;
mod discord_rpc;
mod fps_boost;
mod installers;
mod instance_manager;
mod instances;
mod java;
mod launch_command;
mod launch_core;
mod libraries;
mod microsoft_auth;
mod modrinth;
mod net;
mod paths;
mod services;
mod sources;
mod update;

use paths::ConfigState;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tauri::{webview::PageLoadEvent, WebviewUrl, WebviewWindowBuilder};

#[cfg(windows)]
fn acquire_single_instance() -> bool {
    use std::ffi::c_void;
    type Handle = *mut c_void;
    extern "system" {
        fn CreateMutexW(attributes: *mut c_void, initial_owner: i32, name: *const u16) -> Handle;
        fn GetLastError() -> u32;
        fn FindWindowW(class_name: *const u16, window_name: *const u16) -> Handle;
        fn ShowWindow(window: Handle, command: i32) -> i32;
        fn SetForegroundWindow(window: Handle) -> i32;
    }
    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }
    unsafe {
        let name = wide("Local\\xdlauncher-single-instance-v1");
        let mutex = CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr());
        if mutex.is_null() {
            return true;
        }
        if GetLastError() == 183 {
            let title = wide("xd launcher");
            let window = FindWindowW(std::ptr::null(), title.as_ptr());
            if !window.is_null() {
                ShowWindow(window, 9);
                SetForegroundWindow(window);
            }
            return false;
        }
        // The handle must live for the whole process; Windows releases it on exit.
        std::mem::forget(mutex);
        true
    }
}

#[cfg(unix)]
fn acquire_single_instance() -> bool {
    use std::os::unix::io::AsRawFd;
    static LOCK: std::sync::OnceLock<std::fs::File> = std::sync::OnceLock::new();
    let dir = paths::mc_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return true;
    }
    let file = match std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .open(dir.join(".instance.lock"))
    {
        Ok(file) => file,
        Err(_) => return true,
    };
    let locked = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0;
    if locked {
        // Файл должен жить весь процесс: закрытие сняло бы flock.
        let _ = LOCK.set(file);
    }
    locked
}

#[cfg(not(any(windows, unix)))]
fn acquire_single_instance() -> bool {
    true
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if !acquire_single_instance() {
        return;
    }
    let cfg = paths::load_config();
    discord_rpc::init(cfg.discord_rpc);
    // dev_vsync is the frontend's decorative-animation limit, not a GPU
    // VSync switch. Only an explicit developer FPS session may lift the
    // WebView frame-rate cap.
    let unlimited_fps = cfg.developer_mode && cfg.dev_show_fps && !cfg.dev_vsync;
    let anti_freeze = cfg.dev_anti_freeze;
    let low_memory = cfg.dev_low_memory;
    let page_loaded = Arc::new(AtomicBool::new(false));
    let page_loaded_for_load = Arc::clone(&page_loaded);
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(ConfigState::new(cfg))
        .on_page_load(move |window, payload| {
            if payload.event() == PageLoadEvent::Finished {
                page_loaded_for_load.store(true, Ordering::SeqCst);
                let _ = window.show();
                let _ = window.set_focus();
            }
        })
        .setup(move |app| {
            let mut width: f64 = 1180.0;
            let mut height: f64 = 760.0;
            let mut min_width: f64 = 980.0;
            let mut min_height: f64 = 640.0;
            if let Ok(Some(monitor)) = app.primary_monitor() {
                let scale = monitor.scale_factor().max(0.5);
                let work_area = monitor.work_area();
                let available_width = work_area.size.width as f64 / scale;
                let available_height = work_area.size.height as f64 / scale;
                width = width.min((available_width * 0.94).max(360.0));
                height = height.min((available_height * 0.92).max(420.0));
                min_width = min_width.min(width);
                min_height = min_height.min(height);
            }
            let mut builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title("xd launcher")
                .inner_size(width, height)
                .min_inner_size(min_width, min_height)
                .resizable(true)
                .decorations(false)
                .visible(true);
            let mut disabled_features = vec!["msWebOOUI", "msPdfOOUI", "msSmartScreenProtection", "Translate", "MediaRouter", "OptimizationHints", "AutofillServerCommunication", "CertificateTransparencyComponentUpdater", "InterestFeedContentSuggestions"];
            if anti_freeze {
                disabled_features.push("CalculateNativeWinOcclusion");
            }
            let mut browser_args = format!("--disable-features={}", disabled_features.join(","));
            if unlimited_fps {
                browser_args.push_str(" --disable-frame-rate-limit");
            }
            if low_memory {
                browser_args.push_str(" --renderer-process-limit=1 --disable-extensions --disable-component-update --disable-domain-reliability --disable-client-side-phishing-detection --disable-gpu-shader-disk-cache --disk-cache-size=16777216 --media-cache-size=8388608 --enable-low-end-device-mode");
            }
            // Аргументы выше — флаги WebView2/Chromium и имеют смысл только
            // в Windows; на Linux/macOS WebKit их не понимает.
            #[cfg(windows)]
            {
                builder = builder.additional_browser_args(&browser_args);
            }
            #[cfg(not(windows))]
            let _ = &browser_args;
            let window = builder.build()?;
            let fallback_window = window.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(3));
                // Загруженная страница ещё не означает видимое окно: show()
                // из on_page_load может не сработать, и тогда лаунчер висит
                // невидимым. Проверяем именно видимость, страницу не
                // перезагружаем — reload только продлевает старт.
                if fallback_window.is_visible().unwrap_or(false) {
                    return;
                }
                let _ = fallback_window.show();
                let _ = fallback_window.set_focus();
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_bootstrap,
            commands::get_release_versions,
            commands::save_config,
            commands::launch_game,
            commands::list_instances,
            commands::create_instance,
            commands::update_instance,
            commands::duplicate_instance,
            commands::delete_instance,
            commands::select_instance,
            commands::get_instance_content,
            commands::toggle_instance_content,
            commands::delete_instance_content,
            commands::open_instance_folder,
            commands::export_instance,
            commands::import_instance,
            commands::import_instance_file,
            commands::get_loader_versions,
            commands::modrinth_install_modpack_file,
            commands::list_instance_files,
            commands::read_instance_file,
            commands::write_instance_file,
            commands::create_instance_entry,
            commands::rename_instance_entry,
            commands::delete_instance_entry,
            commands::duplicate_instance_entry,
            commands::upload_instance_file,
            commands::open_instance_entry,
            commands::list_instance_logs,
            commands::read_instance_log,
            commands::delete_instance_log,
            commands::list_instance_servers,
            commands::save_instance_server,
            commands::delete_instance_server,
            commands::add_offline_account,
            commands::login_elyby,
            commands::login_xdaccount,
            commands::register_xdaccount,
            commands::login_microsoft,
            commands::remove_account,
            commands::refresh_account_avatars,
            commands::java_major,
            commands::modrinth_search,
            commands::modrinth_install,
            commands::get_modrinth_versions,
            commands::modrinth_browse,
            commands::modrinth_tags,
            commands::modrinth_project,
            commands::modrinth_project_versions,
            commands::modrinth_install_version,
            commands::modrinth_install_modpack,
            commands::modrinth_installed,
            commands::set_fps_boost,
            commands::source_browse,
            commands::source_project,
            commands::source_project_versions,
            commands::source_install_version,
            commands::source_install_modpack,
            commands::xd_mods,
            commands::xd_download_mod,
            commands::gallery,
            commands::profile,
            commands::check_update,
            commands::install_update,
            commands::open_folder,
            commands::open_url,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
