//! Пути лаунчера (порт Paths.cs) + конфиг (порт AppConfig.cs).

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

pub fn mc_dir() -> PathBuf {
    dirs_home().join(".xdlauncher")
}

fn dirs_home() -> PathBuf {
    ["USERPROFILE", "HOME"]
        .iter()
        .find_map(|name| {
            std::env::var(name)
                .ok()
                .filter(|value| !value.trim().is_empty())
        })
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_path() -> PathBuf {
    mc_dir().join("xdlauncher_config.json")
}

pub fn authlib_path() -> PathBuf {
    mc_dir().join("authlib-injector.jar")
}

pub fn versions_dir() -> PathBuf {
    mc_dir().join("versions")
}
pub fn assets_dir() -> PathBuf {
    mc_dir().join("assets")
}
pub fn libraries_dir() -> PathBuf {
    mc_dir().join("libraries")
}
pub fn runtime_dir() -> PathBuf {
    mc_dir().join("runtime")
}
pub fn mods_dir() -> PathBuf {
    mc_dir().join("mods")
}
pub fn resourcepacks_dir() -> PathBuf {
    mc_dir().join("resourcepacks")
}
pub fn shaderpacks_dir() -> PathBuf {
    mc_dir().join("shaderpacks")
}
pub fn instances_dir() -> PathBuf {
    mc_dir().join("instances")
}
pub fn instance_dir(id: &str) -> PathBuf {
    instances_dir().join(id)
}
pub fn instance_game_dir(id: &str) -> PathBuf {
    instance_dir(id).join(".minecraft")
}

pub fn ensure_dirs() {
    let _ = fs::create_dir_all(mc_dir());
    let _ = fs::create_dir_all(versions_dir());
    let _ = fs::create_dir_all(libraries_dir());
    let _ = fs::create_dir_all(assets_dir());
    let _ = fs::create_dir_all(instances_dir());
}

pub fn version_json_path(id: &str) -> PathBuf {
    versions_dir().join(id).join(format!("{id}.json"))
}

pub fn version_jar_path(id: &str) -> PathBuf {
    versions_dir().join(id).join(format!("{id}.jar"))
}

pub fn natives_dir(id: &str) -> PathBuf {
    versions_dir().join(id).join("natives")
}

pub fn is_version_installed(id: &str) -> bool {
    version_json_path(id).is_file()
}

pub fn installed_versions() -> Vec<String> {
    let mut result = Vec::new();
    if let Ok(entries) = fs::read_dir(versions_dir()) {
        for e in entries.flatten() {
            if e.path().is_dir() {
                let name = e.file_name().to_string_lossy().to_string();
                if version_json_path(&name).is_file() {
                    result.push(name);
                }
            }
        }
    }
    result.sort();
    result
}

// ---------- Конфиг ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", default)]
pub struct Account {
    #[serde(rename = "type")]
    pub type_: String,
    pub username: String,    pub uuid: String,
    pub token: String,
    pub refresh_token: String,
    /// DPAPI-blob (base64) of `token`; on disk the plaintext stays empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub token_dpapi: String,
    /// DPAPI-blob (base64) of `refresh_token`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub refresh_token_dpapi: String,
    /// Отдельный Yggdrasil-токен xdaccount для игры; `token` остаётся веб-токеном.
    pub game_token: String,
    /// DPAPI-blob (base64) of `game_token`; on disk the plaintext stays empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub game_token_dpapi: String,
    pub is_admin: bool,
    pub avatar_url: String,
}

impl Default for Account {
    fn default() -> Self {
        Self {
            type_: String::new(),
            username: String::new(),
            uuid: String::new(),
            token: String::new(),
            refresh_token: String::new(),
            is_admin: false,
            avatar_url: String::new(),
            token_dpapi: String::new(),
            refresh_token_dpapi: String::new(),
            game_token: String::new(),
            game_token_dpapi: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", default)]
pub struct AppConfig {
    pub ram: i64,
    pub java_auto: bool,
    pub java_path: String,
    pub java_args: String,
    pub optimized: bool,
    pub wrapper: String,
    pub console: bool,
    pub accent: String,
    pub resolution_w: i64,
    pub resolution_h: i64,
    pub gpu: String,
    pub background: String,
    pub accounts: Vec<Account>,
    pub selected_account: i64,
    pub last_version: String,
    pub last_loader: String,
    pub selected_instance: String,
    pub skin_local: String,
    pub cape_local: String,
    pub theme: String,
    pub mirror: String,
    pub menu_size: i64,
    pub developer_mode: bool,
    pub accent_2: String,
    pub text_color: String,
    pub muted_color: String,
    pub panel_color: String,
    pub bg_color_2: String,
    pub danger_color: String,
    pub success_color: String,
    pub background_mode: String,
    pub background_image: String,
    pub background_fit: String,
    pub background_dim: i64,
    pub background_blur: i64,
    pub gradient_angle: i64,
    pub grid_opacity: i64,
    pub glow_strength: i64,
    pub font_family: String,
    pub heading_font: String,
    pub custom_font_name: String,
    pub custom_font_data: String,
    pub custom_font_selection_migrated: bool,
    pub ui_scale: i64,
    pub heading_scale: i64,
    pub letter_spacing: i64,
    pub uppercase_headings: bool,
    pub outline_headings: bool,
    pub corner_radius: i64,
    pub border_width: i64,
    pub card_opacity: i64,
    pub blur_amount: i64,
    pub shadow_strength: i64,
    pub card_style: String,
    pub button_style: String,
    pub sidebar_position: String,
    pub menu_style: String,
    pub compact_mode: bool,
    pub show_account_card: bool,
    pub show_footer: bool,
    pub show_titlebar_subtitle: bool,
    pub show_version_pill: bool,
    pub animations_enabled: bool,
    pub animation_speed: i64,
    pub liquid_speed: i64,
    pub custom_name: String,
    pub custom_subtitle: String,
    pub hero_title: String,
    pub hero_subtitle: String,
    pub custom_css: String,
    pub custom_css_enabled: bool,
    pub dev_show_fps: bool,
    pub dev_vsync: bool,
    pub dev_anti_freeze: bool,
    pub dev_low_memory: bool,
    pub dev_verbose_logs: bool,
    pub dev_confirm_close: bool,
    pub discord_rpc: bool,
    pub legacy_palette_migrated: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            ram: 4096,
            java_auto: true,
            java_path: String::new(),
            java_args: String::new(),
            optimized: true,
            wrapper: String::new(),
            console: false,
            accent: "#ff4d00".into(),
            resolution_w: 925,
            resolution_h: 350,
            gpu: "default".into(),
            background: "#140f0c".into(),
            accounts: Vec::new(),
            selected_account: 0,
            last_version: String::new(),
            last_loader: "vanilla".into(),
            selected_instance: String::new(),
            skin_local: String::new(),
            cape_local: String::new(),
            theme: "varim".into(),
            mirror: "eu".into(),
            menu_size: 100,
            developer_mode: false,
            accent_2: "#ff7a33".into(),
            text_color: "#f5ecdc".into(),
            muted_color: "#cdb69e".into(),
            panel_color: "#201511".into(),
            bg_color_2: "#2a160d".into(),
            danger_color: "#ff5a3c".into(),
            success_color: "#ffb347".into(),
            background_mode: "gradient".into(),
            background_image: String::new(),
            background_fit: "cover".into(),
            background_dim: 35,
            background_blur: 0,
            gradient_angle: 150,
            grid_opacity: 35,
            glow_strength: 60,
            font_family: "unbounded".into(),
            heading_font: "unbounded".into(),
            custom_font_name: String::new(),
            custom_font_data: String::new(),
            custom_font_selection_migrated: false,
            ui_scale: 100,
            heading_scale: 100,
            letter_spacing: 0,
            uppercase_headings: true,
            outline_headings: true,
            corner_radius: 10,
            border_width: 1,
            card_opacity: 72,
            blur_amount: 0,
            shadow_strength: 45,
            card_style: "solid".into(),
            button_style: "solid".into(),
            sidebar_position: "left".into(),
            menu_style: "full".into(),
            compact_mode: false,
            show_account_card: true,
            show_footer: true,
            show_titlebar_subtitle: true,
            show_version_pill: true,
            animations_enabled: true,
            animation_speed: 100,
            liquid_speed: 100,
            custom_name: "xd launcher".into(),
            custom_subtitle: "Minecraft launcher".into(),
            hero_title: "Твой Minecraft — в один клик".into(),
            hero_subtitle: "Версии, загрузчики, моды и аккаунты в одном месте. Выбери сборку — лаунчер сам всё скачает, подготовит Java и запустит игру.".into(),
            custom_css: String::new(),
            custom_css_enabled: false,
            dev_show_fps: false,
            dev_vsync: false,
            dev_anti_freeze: true,
            dev_low_memory: true,
            dev_verbose_logs: false,
            dev_confirm_close: false,
            discord_rpc: true,
            legacy_palette_migrated: false,
        }
    }
}

fn is_hex_color(value: &str) -> bool {
    value.len() == 7 && value.starts_with('#') && value[1..].chars().all(|c| c.is_ascii_hexdigit())
}

fn ensure_color(value: &mut String, fallback: &str) {
    if !is_hex_color(value) {
        *value = fallback.into();
    }
}

/// Same avatar URL contract as the frontend regex
/// `^https://xdlaunch.fun/avatars/[^?#]+$`.
pub fn is_valid_avatar_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://xdlaunch.fun/avatars/") else {
        return false;
    };
    !rest.is_empty()
        && !rest.chars().any(|c| {
            c == '?' || c == '#' || c == '\\' || c.is_whitespace() || c.is_control()
        })
}

impl AppConfig {
    pub fn validate(&mut self) {
        self.ram = self.ram.clamp(1024, 65536);
        if self.resolution_w < 320 {
            self.resolution_w = 925;
        }
        self.resolution_w = self.resolution_w.min(7680);
        if self.resolution_h < 240 {
            self.resolution_h = 350;
        }
        self.resolution_h = self.resolution_h.min(4320);
        let max_selected = self.accounts.len().saturating_sub(1) as i64;
        self.selected_account = self.selected_account.clamp(0, max_selected);
        if self.theme == "dark" {
            self.theme = "varim".into();
        }
        if !matches!(self.theme.as_str(), "varim" | "midnight" | "forest" | "ocean" | "candy" | "mono" | "light" | "custom") {
            self.theme = "varim".into();
        }
        if !matches!(self.gpu.as_str(), "default" | "discrete" | "integrated") {
            self.gpu = "default".into();
        }
        if self.mirror != "eu" && self.mirror != "ru" {
            self.mirror = "eu".into();
        }
        self.menu_size = self.menu_size.clamp(10, 200);
        ensure_color(&mut self.accent, "#ff4d00");
        ensure_color(&mut self.accent_2, "#ff7a33");
        ensure_color(&mut self.background, "#140f0c");
        ensure_color(&mut self.bg_color_2, "#2a160d");
        ensure_color(&mut self.panel_color, "#201511");
        ensure_color(&mut self.text_color, "#f5ecdc");
        ensure_color(&mut self.muted_color, "#cdb69e");
        ensure_color(&mut self.danger_color, "#ff5a3c");
        ensure_color(&mut self.success_color, "#ffb347");
        if !matches!(self.background_mode.as_str(), "gradient" | "image" | "solid") { self.background_mode = "gradient".into(); }
        if !matches!(self.background_fit.as_str(), "cover" | "contain" | "auto") { self.background_fit = "cover".into(); }
        if !(self.background_image.is_empty() || self.background_image.starts_with("https://") || self.background_image.starts_with("data:image/"))
            || self.background_image.len() > 11_200_000
            || self.background_image.chars().any(|c| c.is_control() || c == '"' || c == '\\')
        { self.background_image.clear(); }
        if !matches!(self.font_family.as_str(), "unbounded" | "segoe" | "arial" | "verdana" | "georgia" | "consolas" | "comic" | "custom") { self.font_family = "unbounded".into(); }
        if !matches!(self.heading_font.as_str(), "unbounded" | "arial-black" | "segoe" | "impact" | "georgia" | "consolas" | "verdana" | "custom") { self.heading_font = "unbounded".into(); }
        self.custom_font_name = self.custom_font_name.trim().chars().filter(|c| !c.is_control() && *c != '/' && *c != '\\').take(120).collect();
        let valid_custom_font = self.custom_font_data.is_empty() || (self.custom_font_data.len() <= 11_200_000
            && ["data:font/ttf;base64,", "data:font/otf;base64,", "data:font/woff;base64,", "data:font/woff2;base64,"].iter().any(|prefix| self.custom_font_data.starts_with(prefix))
            && self.custom_font_data.split(',').nth(1).map_or(false, |data| !data.is_empty() && data.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=')));
        if !valid_custom_font { self.custom_font_data.clear(); }
        if self.custom_font_data.is_empty() {
            self.custom_font_name.clear();
            if self.font_family == "custom" { self.font_family = "unbounded".into(); }
            if self.heading_font == "custom" { self.heading_font = "unbounded".into(); }
        }
        if !matches!(self.card_style.as_str(), "solid" | "glass" | "flat" | "outline") { self.card_style = "solid".into(); }
        if !matches!(self.button_style.as_str(), "solid" | "outline" | "ghost") { self.button_style = "solid".into(); }
        if !matches!(self.sidebar_position.as_str(), "left" | "right") { self.sidebar_position = "left".into(); }
        if !matches!(self.menu_style.as_str(), "full" | "icons" | "text") { self.menu_style = "full".into(); }
        self.background_dim = self.background_dim.clamp(0, 90);
        self.background_blur = self.background_blur.clamp(0, 30);
        self.gradient_angle = self.gradient_angle.clamp(0, 360);
        self.grid_opacity = self.grid_opacity.clamp(0, 100);
        self.glow_strength = self.glow_strength.clamp(0, 100);
        self.ui_scale = self.ui_scale.clamp(50, 150);
        self.heading_scale = self.heading_scale.clamp(50, 180);
        self.letter_spacing = self.letter_spacing.clamp(-2, 12);
        self.corner_radius = self.corner_radius.clamp(0, 32);
        self.border_width = self.border_width.clamp(0, 4);
        self.card_opacity = self.card_opacity.clamp(0, 100);
        self.blur_amount = self.blur_amount.clamp(0, 30);
        self.shadow_strength = self.shadow_strength.clamp(0, 100);
        self.animation_speed = self.animation_speed.clamp(10, 300);
        self.liquid_speed = self.liquid_speed.clamp(10, 200);
        for (value, fallback, max) in [(&mut self.custom_name, "xd launcher", 40usize), (&mut self.custom_subtitle, "Minecraft launcher", 60usize), (&mut self.hero_title, "Твой Minecraft — в один клик", 90usize), (&mut self.hero_subtitle, "Версии, загрузчики, моды и аккаунты в одном месте.", 240usize)] {
            let trimmed = value.trim().to_string();
            *value = if trimmed.is_empty() { fallback.into() } else { trimmed.chars().take(max).collect() };
        }
        self.custom_css = self.custom_css.chars().take(20000).collect();
        self.java_path = self.java_path.trim().chars().take(500).collect();
        self.java_args = self.java_args.trim().chars().take(4000).collect();
        self.wrapper = self.wrapper.trim().chars().take(500).collect();
        for account in &mut self.accounts {
            account.type_ = account.type_.trim().to_lowercase();
            account.username = account.username.trim().chars().take(64).collect();
            if account.type_ != "xdaccount" || !is_valid_avatar_url(&account.avatar_url) {
                account.avatar_url.clear();
            }
        }
        // Drop nameless entries and duplicates from old/hand-edited
        // configs, keeping the selected account pointing at the same login.
        let selected_original = self.selected_account;
        let original_len = self.accounts.len();
        let mut deduped: Vec<Account> = Vec::new();
        let mut new_selected = 0i64;
        let mut last_surviving = 0i64;
        for (index, account) in std::mem::take(&mut self.accounts).into_iter().enumerate() {
            if account.username.is_empty() {
                continue;
            }
            let duplicate = deduped.iter().position(|existing| {
                existing.type_ == account.type_
                    && if !existing.uuid.trim().is_empty() && !account.uuid.trim().is_empty() {
                        existing.uuid.eq_ignore_ascii_case(account.uuid.trim())
                    } else {
                        existing.username.eq_ignore_ascii_case(&account.username)
                    }
            });
            if let Some(position) = duplicate {
                if deduped[position].token.trim().is_empty() && !account.token.trim().is_empty() {
                    let avatar = deduped[position].avatar_url.clone();
                    let game_token = deduped[position].game_token.clone();
                    let game_token_dpapi = deduped[position].game_token_dpapi.clone();
                    deduped[position] = account;
                    if deduped[position].avatar_url.is_empty() {
                        deduped[position].avatar_url = avatar;
                    }
                    if deduped[position].game_token.trim().is_empty() {
                        deduped[position].game_token = game_token;
                    }
                    if deduped[position].game_token_dpapi.trim().is_empty() {
                        deduped[position].game_token_dpapi = game_token_dpapi;
                    }
                } else {
                    if deduped[position].refresh_token.trim().is_empty() {
                        deduped[position].refresh_token = account.refresh_token;
                    }
                    if deduped[position].game_token.trim().is_empty() {
                        deduped[position].game_token = account.game_token;
                    }
                    if deduped[position].game_token_dpapi.trim().is_empty() {
                        deduped[position].game_token_dpapi = account.game_token_dpapi;
                    }
                    if deduped[position].avatar_url.is_empty() {
                        deduped[position].avatar_url = account.avatar_url;
                    }
                }
                last_surviving = position as i64;
                if index as i64 == selected_original {
                    new_selected = position as i64;
                }
            } else {
                last_surviving = deduped.len() as i64;
                if index as i64 == selected_original {
                    new_selected = deduped.len() as i64;
                }
                deduped.push(account);
            }
        }
        self.accounts = deduped;
        self.selected_account = if self.accounts.is_empty() {
            0
        } else if selected_original >= original_len as i64 {
            last_surviving
        } else {
            new_selected.clamp(0, self.accounts.len() as i64 - 1)
        };
        self.last_version = self.last_version.trim().chars().take(40).collect();
        if !self.last_version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+')) {
            self.last_version.clear();
        }
        if !matches!(
            self.last_loader.as_str(),
            "vanilla" | "fabric" | "forge" | "neoforge" | "optifine"
        ) {
            self.last_loader = "vanilla".into();
        }
        self.selected_instance = self.selected_instance.trim().to_string();
        if self.selected_instance.len() > 80
            || !self.selected_instance.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        {
            self.selected_instance.clear();
        }
    }
}

impl AppConfig {
    /// Copy safe to send to the WebView: account secrets never leave Rust.
    pub fn redacted(&self) -> Self {
        let mut copy = self.clone();
        for account in &mut copy.accounts {
            account.token.clear();
            account.refresh_token.clear();
            account.game_token.clear();
            account.token_dpapi.clear();
            account.refresh_token_dpapi.clear();
            account.game_token_dpapi.clear();
        }
        copy
    }

    /// A config coming back from the WebView has blank/masked secrets.
    /// Restore the real ones from the current state instead of overwriting
    /// them, and never let an accidentally empty account list erase logins.
    pub fn preserve_secrets_from(&mut self, existing: &AppConfig) {
        if self.accounts.is_empty() && !existing.accounts.is_empty() {
            self.accounts = existing.accounts.clone();
            self.selected_account = existing.selected_account;
            return;
        }
        for account in &mut self.accounts {
            // DPAPI blobs are backend-only; never trust WebView-supplied ones.
            account.token_dpapi.clear();
            account.refresh_token_dpapi.clear();
            account.game_token_dpapi.clear();
            let blank = account.token.trim().is_empty() || account.token == "***";
            let refresh_blank =
                account.refresh_token.trim().is_empty() || account.refresh_token == "***";
            let game_blank =
                account.game_token.trim().is_empty() || account.game_token == "***";
            if !blank && !refresh_blank && !game_blank {
                continue;
            }
            let found = existing.accounts.iter().find(|old| {
                old.type_ == account.type_
                    && ((!account.uuid.trim().is_empty()
                        && old.uuid.eq_ignore_ascii_case(account.uuid.trim()))
                        || old.username.eq_ignore_ascii_case(account.username.trim()))
            });
            if let Some(old) = found {
                if blank {
                    account.token = old.token.clone();
                    if account.token.is_empty() {
                        // Decryption failed earlier; keep the blob so a save
                        // cannot erase the only copy of the secret.
                        account.token_dpapi = old.token_dpapi.clone();
                    }
                }
                if refresh_blank {
                    account.refresh_token = old.refresh_token.clone();
                    if account.refresh_token.is_empty() {
                        account.refresh_token_dpapi = old.refresh_token_dpapi.clone();
                    }
                }
                if game_blank {
                    account.game_token = old.game_token.clone();
                    if account.game_token.is_empty() {
                        account.game_token_dpapi = old.game_token_dpapi.clone();
                    }
                }
            } else {
                // A masked placeholder with no matching stored account is
                // not a credential and must never be persisted as one.
                if blank {
                    account.token.clear();
                }
                if refresh_blank {
                    account.refresh_token.clear();
                }
                if game_blank {
                    account.game_token.clear();
                }
            }
        }
    }

    fn migrate_legacy_palette(&mut self) {
        if self.legacy_palette_migrated {
            return;
        }
        // Mark even a custom palette as migrated, so deliberately choosing
        // the old preset later is not migrated away on every save/restart.
        self.legacy_palette_migrated = true;
        let legacy = [
            self.accent.as_str(),
            self.accent_2.as_str(),
            self.background.as_str(),
            self.bg_color_2.as_str(),
            self.panel_color.as_str(),
            self.text_color.as_str(),
            self.muted_color.as_str(),
            self.danger_color.as_str(),
            self.success_color.as_str(),
        ];
        let expected = [
            "#ff4d00", "#ff7a33", "#140f0c", "#2a160d", "#201511", "#f5ecdc", "#cdb69e",
            "#ff5a3c", "#ffb347",
        ];
        if !legacy
            .iter()
            .zip(expected.iter())
            .all(|(actual, want)| actual.eq_ignore_ascii_case(want))
        {
            return;
        }
        self.accent = "#1bd96a".into();
        self.accent_2 = "#1bd96a".into();
        self.background = "#16181c".into();
        self.bg_color_2 = "#262a31".into();
        self.panel_color = "#262a31".into();
        self.text_color = "#ffffff".into();
        self.muted_color = "#96a2b0".into();
        self.danger_color = "#ff496e".into();
        self.success_color = "#1bd96a".into();
        self.background_mode = "solid".into();
        self.grid_opacity = 0;
        self.glow_strength = 0;
        self.heading_font = "unbounded".into();
        self.uppercase_headings = false;
        self.outline_headings = false;
        self.corner_radius = 12;
        self.card_opacity = 100;
        self.shadow_strength = 10;
        self.show_titlebar_subtitle = false;
    }
}

/// Global config state. `mutation` serializes whole read-modify-write
/// operations; `config` only guards the value itself. Both recover from
/// poisoning instead of making every later command panic.
#[derive(Clone)]
pub struct ConfigState {
    config: std::sync::Arc<std::sync::Mutex<AppConfig>>,
    mutation: std::sync::Arc<std::sync::Mutex<()>>,
}

impl ConfigState {
    pub fn new(cfg: AppConfig) -> Self {
        Self {
            config: std::sync::Arc::new(std::sync::Mutex::new(cfg)),
            mutation: std::sync::Arc::new(std::sync::Mutex::new(())),
        }
    }

    pub fn lock(&self) -> std::sync::MutexGuard<'_, AppConfig> {
        self.config.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn mutation_guard(&self) -> std::sync::MutexGuard<'_, ()> {
        self.mutation.lock().unwrap_or_else(|e| e.into_inner())
    }
}

static CONFIG_LOAD_BLOCKED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static CONFIG_TMP_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn config_save_guard() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn unique_suffix() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let counter = CONFIG_TMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{}-{nanos}-{counter}", std::process::id())
}

fn quarantine_config(text: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(mc_dir()).map_err(|e| e.to_string())?;
    // Deterministic name: the same damaged config must not create a new
    // backup copy on every launch before the user fixes or saves it.
    let mut hash_a: u64 = 0xcbf29ce484222325;
    let mut hash_b: u64 = 0x84222325cbf29ce4;
    for byte in text.bytes() {
        hash_a ^= u64::from(byte);
        hash_a = hash_a.wrapping_mul(0x100000001b3);
        hash_b = hash_b.rotate_left(5) ^ u64::from(byte);
        hash_b = hash_b.wrapping_mul(0x100000001b3);
    }
    let path = mc_dir().join(format!(
        "xdlauncher_config.json.corrupt-{}-{hash_a:016x}{hash_b:016x}.json",
        text.len()
    ));
    // The quarantine copy must not become a second plaintext copy of the
    // account secrets; the original file stays untouched for manual repair.
    let safe_text = sanitize_config_text_for_quarantine(text);
    if path.is_file()
        && fs::read_to_string(&path).map(|existing| existing == safe_text).unwrap_or(false)
    {
        return Ok(path);
    }
    fs::write(&path, safe_text).map_err(|e| e.to_string())?;
    Ok(path)
}

fn coerce_like(default: &serde_json::Value, value: serde_json::Value) -> Option<serde_json::Value> {
    use serde_json::Value;
    if value.is_null() {
        return None;
    }
    match default {
        Value::Bool(_) => match value {
            Value::Bool(flag) => Some(Value::Bool(flag)),
            Value::String(text) => text.trim().parse::<bool>().ok().map(Value::Bool),
            Value::Number(number) => {
                Some(Value::Bool(number.as_i64().map_or(false, |n| n != 0)))
            }
            _ => None,
        },
        Value::Number(_) => {
            if let Some(number) = value.as_i64() {
                Some(Value::from(number))
            } else if let Some(number) = value.as_f64() {
                number
                    .is_finite()
                    .then(|| Value::from(number.trunc() as i64))
            } else if let Some(text) = value.as_str() {
                text.trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|number| number.is_finite())
                    .map(|number| Value::from(number.trunc() as i64))
            } else {
                None
            }
        }
        Value::String(_) => match value {
            Value::String(_) => Some(value),
            Value::Number(number) => Some(Value::String(number.to_string())),
            Value::Bool(flag) => Some(Value::String(flag.to_string())),
            _ => None,
        },
        _ => None,
    }
}

fn merge_account_value(
    value: serde_json::Value,
) -> Result<(serde_json::Value, bool), String> {
    use serde_json::Value;
    let object = match value {
        Value::Object(object) => object,
        _ => return Err("account entry is not an object".into()),
    };
    let mut merged = match serde_json::to_value(Account::default()) {
        Ok(Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    let mut recovered = false;
    for (key, value) in object {
        let Some(default) = merged.get(&key).cloned() else {
            // Unknown fields are forward compatibility, not corruption:
            // ignore them without quarantining the file on every launch.
            continue;
        };
        match coerce_like(&default, value) {
            Some(coerced) => {
                merged.insert(key, coerced);
            }
            None => recovered = true,
        }
    }
    Ok((Value::Object(merged), recovered))
}

/// Tolerant field-by-field config parse. Missing fields keep defaults,
/// mistyped scalar fields fall back individually, and only structural
/// damage (bad JSON, non-object root, malformed account list) is fatal.
fn merge_config_value(
    value: serde_json::Value,
) -> Result<(AppConfig, bool), String> {
    use serde_json::Value;
    let object = match value {
        Value::Object(object) => object,
        _ => return Err("config root is not an object".into()),
    };
    let mut merged = match serde_json::to_value(AppConfig::default()) {
        Ok(Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    let mut recovered = false;
    for (key, value) in object {
        if key == "accounts" {
            let items = match value {
                Value::Null => {
                    recovered = true;
                    continue;
                }
                Value::Array(items) => items,
                _ => return Err("accounts is not an array".into()),
            };
            let mut accounts = Vec::with_capacity(items.len());
            for item in items {
                let (account, account_recovered) = merge_account_value(item)?;
                recovered |= account_recovered;
                accounts.push(account);
            }
            merged.insert(key, Value::Array(accounts));
            continue;
        }
        let Some(default) = merged.get(&key).cloned() else {
            // Unknown fields are forward compatibility, not corruption:
            // ignore them without quarantining the file on every launch.
            continue;
        };
        match coerce_like(&default, value) {
            Some(coerced) => {
                merged.insert(key, coerced);
            }
            None => recovered = true,
        }
    }
    let cfg = serde_json::from_value(Value::Object(merged)).map_err(|e| e.to_string())?;
    Ok((cfg, recovered))
}

/// Parse a config object received from the WebView with the same tolerant
/// field-by-field rules as the on-disk config (float/string numbers,
/// missing new fields, unknown fields).
pub fn config_from_value(value: serde_json::Value) -> Result<AppConfig, String> {
    let (mut cfg, _) = merge_config_value(value)?;
    cfg.migrate_legacy_palette();
    cfg.validate();
    Ok(cfg)
}

/// DPAPI-шифрование секретов аккаунтов для текущего пользователя Windows.
/// В JSON остаются только base64-блобы `token_dpapi`/`refresh_token_dpapi`;
/// открытый токен живёт только в памяти backend.
#[cfg(windows)]
fn dpapi_transform(input: &[u8], protect: bool) -> Result<Vec<u8>, String> {
    use std::ffi::c_void;

    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(
            data_in: *mut DataBlob,
            description: *const u16,
            optional_entropy: *mut DataBlob,
            reserved: *mut c_void,
            prompt: *mut c_void,
            flags: u32,
            data_out: *mut DataBlob,
        ) -> i32;
        fn CryptUnprotectData(
            data_in: *mut DataBlob,
            description: *mut *mut u16,
            optional_entropy: *mut DataBlob,
            reserved: *mut c_void,
            prompt: *mut c_void,
            flags: u32,
            data_out: *mut DataBlob,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
        fn GetLastError() -> u32;
    }

    // CRYPTPROTECT_UI_FORBIDDEN: никогда не показывать UI из backend.
    const UI_FORBIDDEN: u32 = 0x1;
    let mut input_blob = DataBlob {
        cb_data: u32::try_from(input.len())
            .map_err(|_| "секрет слишком большой для DPAPI".to_string())?,
        pb_data: input.as_ptr() as *mut u8,
    };
    let mut output_blob = DataBlob {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    let ok = unsafe {
        if protect {
            CryptProtectData(
                &mut input_blob,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                UI_FORBIDDEN,
                &mut output_blob,
            )
        } else {
            CryptUnprotectData(
                &mut input_blob,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                UI_FORBIDDEN,
                &mut output_blob,
            )
        }
    };
    if ok == 0 {
        return Err(format!("DPAPI вернул ошибку {}", unsafe { GetLastError() }));
    }
    if output_blob.pb_data.is_null() {
        return Err("DPAPI вернул пустой результат".into());
    }
    let result = unsafe {
        std::slice::from_raw_parts(output_blob.pb_data, output_blob.cb_data as usize).to_vec()
    };
    unsafe {
        LocalFree(output_blob.pb_data as *mut c_void);
    }
    Ok(result)
}

#[cfg(windows)]
fn protect_secret(secret: &str) -> Result<String, String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    Ok(STANDARD.encode(dpapi_transform(secret.as_bytes(), true)?))
}

/// На Linux/macOS сам секрет шифруется ChaCha20-Poly1305, а ключ шифрования
/// лежит в системном хранилище: Secret Service на Linux, Keychain на macOS.
/// В конфиге остаётся только блоб вида keyring:v1:<base64(nonce+ciphertext)>.
#[cfg(unix)]
fn secret_key(create: bool) -> Result<[u8; 32], String> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Option<[u8; 32]>>> =
        std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| std::sync::Mutex::new(None));
    let mut guard = cache.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(key) = *guard {
        return Ok(key);
    }
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let entry = keyring::Entry::new("fun.xdlaunch.xdlauncher", "config-secret-key")
        .map_err(|error| format!("системное хранилище секретов недоступно: {error}"))?;
    let key: [u8; 32] = match entry.get_password() {
        Ok(encoded) => {
            let bytes = STANDARD
                .decode(encoded.trim())
                .map_err(|_| "ключ шифрования в системном хранилище повреждён".to_string())?;
            bytes
                .try_into()
                .map_err(|_| "ключ шифрования в системном хранилище повреждён".to_string())?
        }
        Err(keyring::Error::NoEntry) if create => {
            use rand::RngCore as _;
            let mut key = [0u8; 32];
            rand::rngs::OsRng.fill_bytes(&mut key);
            entry
                .set_password(&STANDARD.encode(key))
                .map_err(|error| {
                    format!("не удалось сохранить ключ шифрования в системном хранилище: {error}")
                })?;
            key
        }
        Err(keyring::Error::NoEntry) => {
            return Err("ключ шифрования аккаунтов не найден в системном хранилище".into());
        }
        Err(error) => {
            return Err(format!("системное хранилище секретов недоступно: {error}"));
        }
    };
    *guard = Some(key);
    Ok(key)
}

#[cfg(unix)]
fn protect_secret(secret: &str) -> Result<String, String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use chacha20poly1305::{
        aead::{Aead, KeyInit},
        ChaCha20Poly1305, Key, Nonce,
    };
    use rand::RngCore as _;
    let key = secret_key(true)?;
    let mut nonce = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let cipher = ChaCha20Poly1305::new(Key::from_slice(&key));
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce), secret.as_bytes())
        .map_err(|_| "не удалось зашифровать секрет аккаунта".to_string())?;
    let mut payload = nonce.to_vec();
    payload.extend_from_slice(&ciphertext);
    Ok(format!("keyring:v1:{}", STANDARD.encode(payload)))
}

#[cfg(not(any(windows, unix)))]
fn protect_secret(_secret: &str) -> Result<String, String> {
    Err("системное хранилище секретов недоступно на этой платформе".into())
}

#[cfg(windows)]
fn unprotect_secret(encoded: &str) -> Result<String, String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let blob = STANDARD
        .decode(encoded.trim())
        .map_err(|_| "повреждённый DPAPI-блоб в конфиге".to_string())?;
    let bytes = dpapi_transform(&blob, false)?;
    String::from_utf8(bytes).map_err(|_| "DPAPI вернул не UTF-8 секрет".to_string())
}

#[cfg(unix)]
fn unprotect_secret(encoded: &str) -> Result<String, String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use chacha20poly1305::{
        aead::{Aead, KeyInit},
        ChaCha20Poly1305, Key, Nonce,
    };
    let payload = encoded
        .trim()
        .strip_prefix("keyring:v1:")
        .ok_or_else(|| "неизвестный формат зашифрованного секрета аккаунта".to_string())?;
    let bytes = STANDARD
        .decode(payload)
        .map_err(|_| "повреждённый блоб секрета аккаунта в конфиге".to_string())?;
    if bytes.len() <= 12 {
        return Err("повреждённый блоб секрета аккаунта в конфиге".into());
    }
    let (nonce, ciphertext) = bytes.split_at(12);
    let key = secret_key(false)?;
    let cipher = ChaCha20Poly1305::new(Key::from_slice(&key));
    let plain = cipher
        .decrypt(Nonce::from_slice(nonce), ciphertext)
        .map_err(|_| "не удалось расшифровать секрет аккаунта".to_string())?;
    String::from_utf8(plain).map_err(|_| "расшифрованный секрет аккаунта не UTF-8".to_string())
}

#[cfg(not(any(windows, unix)))]
fn unprotect_secret(_encoded: &str) -> Result<String, String> {
    Err("системное хранилище секретов недоступно на этой платформе".into())
}

/// Расшифровать DPAPI-блобы в память. При ошибке аккаунт и сам блоб
/// сохраняются: следующее сохранение не сотрёт единственную копию секрета.
pub(crate) fn restore_account_secrets(cfg: &mut AppConfig) {
    for account in &mut cfg.accounts {
        if account.token.is_empty() && !account.token_dpapi.is_empty() {
            match unprotect_secret(&account.token_dpapi) {
                Ok(secret) => {
                    account.token = secret;
                    account.token_dpapi.clear();
                }
                Err(error) => eprintln!(
                    "xdlauncher: не удалось расшифровать токен аккаунта {} ({error}); зашифрованная копия сохранена",
                    account.username
                ),
            }
        } else {
            // Открытый токен старого конфига новее любого блоба; блоб будет
            // пересоздан при миграции, а очистка в памяти не даёт старому
            // блобу воскреснуть после намеренного сброса токена.
            account.token_dpapi.clear();
        }
        if account.refresh_token.is_empty() && !account.refresh_token_dpapi.is_empty() {
            match unprotect_secret(&account.refresh_token_dpapi) {
                Ok(secret) => {
                    account.refresh_token = secret;
                    account.refresh_token_dpapi.clear();
                }
                Err(error) => eprintln!(
                    "xdlauncher: не удалось расшифровать refresh token аккаунта {} ({error}); зашифрованная копия сохранена",
                    account.username
                ),
            }
        } else {
            account.refresh_token_dpapi.clear();
        }
        if account.game_token.is_empty() && !account.game_token_dpapi.is_empty() {
            match unprotect_secret(&account.game_token_dpapi) {
                Ok(secret) => {
                    account.game_token = secret;
                    account.game_token_dpapi.clear();
                }
                Err(error) => eprintln!(
                    "xdlauncher: не удалось расшифровать игровой токен аккаунта {} ({error}); зашифрованная копия сохранена",
                    account.username
                ),
            }
        } else {
            account.game_token_dpapi.clear();
        }
    }
}

fn has_plaintext_secrets(cfg: &AppConfig) -> bool {
    cfg.accounts
        .iter()
        .any(|account| {
            !account.token.is_empty()
                || !account.refresh_token.is_empty()
                || !account.game_token.is_empty()
        })
}

/// Копия конфига для записи на диск: секреты заменены зашифрованными блобами.
/// Ошибка шифрования прерывает сохранение до записи файла, поэтому
/// существующий конфиг с аккаунтами не теряется.
fn config_for_disk(cfg: &AppConfig) -> Result<AppConfig, String> {
    let mut disk = cfg.clone();
    for account in &mut disk.accounts {
        if !account.token.is_empty() {
            account.token_dpapi = protect_secret(&account.token)?;
            account.token.clear();
        }
        if !account.refresh_token.is_empty() {
            account.refresh_token_dpapi = protect_secret(&account.refresh_token)?;
            account.refresh_token.clear();
        }
        if !account.game_token.is_empty() {
            account.game_token_dpapi = protect_secret(&account.game_token)?;
            account.game_token.clear();
        }
        // Пустой открытый секрет при существующем блобе означает, что
        // расшифровка не удалась: блоб не трогаем.
    }
    Ok(disk)
}

fn sanitize_config_text_for_quarantine(text: &str) -> String {
    let stripped = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(stripped) else {
        return "{\"quarantine_note\":\"повреждённый конфиг не скопирован целиком, чтобы не дублировать секреты аккаунтов; оригинал остался в xdlauncher_config.json\"}".into();
    };
    if let Some(accounts) = value.get_mut("accounts").and_then(|v| v.as_array_mut()) {
        for account in accounts {
            if let Some(object) = account.as_object_mut() {
                for key in [
                    "token",
                    "refresh_token",
                    "game_token",
                    "token_dpapi",
                    "refresh_token_dpapi",
                    "game_token_dpapi",
                ] {
                    object.insert(key.into(), serde_json::Value::String(String::new()));
                }
            }
        }
    }
    serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".into())
}

pub fn load_config() -> AppConfig {
    let _ = fs::create_dir_all(mc_dir());
    let text = match fs::read_to_string(config_path()) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let mut cfg = AppConfig::default();
            cfg.migrate_legacy_palette();
            cfg.validate();
            return cfg;
        }
        Err(error) => {
            CONFIG_LOAD_BLOCKED.store(true, std::sync::atomic::Ordering::SeqCst);
            eprintln!("xdlauncher: cannot read config, saving disabled: {error}");
            let mut cfg = AppConfig::default();
            cfg.validate();
            return cfg;
        }
    };
    let stripped = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let parsed = serde_json::from_str::<serde_json::Value>(stripped)
        .map_err(|e| e.to_string())
        .and_then(merge_config_value);
    match parsed {
        Ok((mut cfg, recovered)) => {
            if recovered {
                match quarantine_config(&text) {
                    Ok(path) => eprintln!(
                        "xdlauncher: recovered config fields, original backed up to {}",
                        path.display()
                    ),
                    Err(error) => {
                        CONFIG_LOAD_BLOCKED.store(true, std::sync::atomic::Ordering::SeqCst);
                        eprintln!(
                            "xdlauncher: config needed recovery but backup failed, saving disabled: {error}"
                        );
                    }
                }
            }
            let needs_secret_migration = has_plaintext_secrets(&cfg);
            restore_account_secrets(&mut cfg);
            cfg.migrate_legacy_palette();
            cfg.validate();
            if needs_secret_migration
                && !CONFIG_LOAD_BLOCKED.load(std::sync::atomic::Ordering::SeqCst)
            {
                // Миграция старых открытых токенов в DPAPI. При ошибке
                // исходный файл не изменён, аккаунты остаются в памяти,
                // а следующее успешное сохранение повторит шифрование.
                if let Err(error) = save_config(&cfg) {
                    eprintln!(
                        "xdlauncher: не удалось перенести токены в DPAPI, существующий конфиг не изменён: {error}"
                    );
                }
            }
            cfg
        }
        Err(error) => {
            CONFIG_LOAD_BLOCKED.store(true, std::sync::atomic::Ordering::SeqCst);
            match quarantine_config(&text) {
                Ok(path) => eprintln!(
                    "xdlauncher: config is damaged ({error}), quarantined to {}, saving disabled",
                    path.display()
                ),
                Err(backup_error) => eprintln!(
                    "xdlauncher: config is damaged ({error}) and quarantine failed: {backup_error}"
                ),
            }
            let mut cfg = AppConfig::default();
            cfg.validate();
            cfg
        }
    }
}

pub fn save_config(cfg: &AppConfig) -> Result<(), String> {
    if CONFIG_LOAD_BLOCKED.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(
            "конфиг повреждён и сохранён в резервной копии в папке .xdlauncher; исправь или удали xdlauncher_config.json и перезапусти лаунчер"
                .into(),
        );
    }
    let _guard = config_save_guard();
    fs::create_dir_all(mc_dir()).map_err(|e| e.to_string())?;
    let disk_cfg = config_for_disk(cfg)?;
    let text = serde_json::to_string_pretty(&disk_cfg).map_err(|e| e.to_string())?;
    let path = config_path();
    let tmp = path.with_file_name(format!(".config.json.part-{}", unique_suffix()));
    let result = (|| -> Result<(), String> {
        use std::io::Write as _;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| e.to_string())?;
        file.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        // Конфиг содержит ссылки на секреты аккаунтов: на Unix оставляем
        // доступ только владельцу.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
        }
        // Rename replaces the destination atomically; never delete the old
        // config first, or a crash in between loses it entirely.
        fs::rename(&tmp, &path).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(type_: &str, username: &str, token: &str) -> Account {
        Account {
            type_: type_.into(),
            username: username.into(),
            uuid: "uuid-1".into(),
            token: token.into(),
            refresh_token: "refresh-secret".into(),
            is_admin: false,
            avatar_url: String::new(),
            token_dpapi: String::new(),
            refresh_token_dpapi: String::new(),
            game_token: String::new(),
            game_token_dpapi: String::new(),
        }
    }

    #[test]
    fn tolerant_merge_recovers_mistyped_fields_individually() {
        let (mut cfg, recovered) = merge_config_value(serde_json::json!({
            "ram": "8192",
            "resolution_w": 925.5,
            "resolution_h": "",
            "dev_vsync": null,
            "developer_mode": "true",
            "future_field": 123,
            "accounts": [{
                "type": "xdaccount",
                "username": " Steve ",
                "token": "secret",
                "avatar_url": "https://xdlaunch.fun/avatars/a.png?x=1"
            }]
        }))
        .unwrap();
        assert!(recovered);
        assert_eq!(cfg.ram, 8192);
        assert_eq!(cfg.resolution_w, 925);
        assert_eq!(cfg.resolution_h, 350);
        assert!(!cfg.dev_vsync);
        assert!(cfg.developer_mode);
        assert_eq!(cfg.accounts.len(), 1);
        cfg.validate();
        assert_eq!(cfg.accounts[0].username, "Steve");
        assert!(cfg.accounts[0].avatar_url.is_empty());
    }

    #[test]
    fn structural_damage_is_an_error_not_a_default() {
        assert!(merge_config_value(serde_json::json!([1, 2])).is_err());
        assert!(merge_config_value(serde_json::json!({"accounts": {}})).is_err());
        assert!(merge_config_value(serde_json::json!({"accounts": [42]})).is_err());
    }

    #[test]
    fn redacted_config_keeps_secrets_only_in_backend() {
        let mut cfg = AppConfig::default();
        cfg.accounts.push(account("microsoft", "Steve", "secret"));
        let redacted = cfg.redacted();
        assert!(redacted.accounts[0].token.is_empty());
        assert!(redacted.accounts[0].refresh_token.is_empty());
        let mut incoming = redacted;
        incoming.preserve_secrets_from(&cfg);
        assert_eq!(incoming.accounts[0].token, "secret");
        assert_eq!(incoming.accounts[0].refresh_token, "refresh-secret");
    }

    #[test]
    fn empty_account_list_from_ui_does_not_erase_logins() {
        let mut existing = AppConfig::default();
        existing.accounts.push(account("xdaccount", "Steve", "secret"));
        existing.selected_account = 0;
        let mut incoming = AppConfig::default();
        incoming.preserve_secrets_from(&existing);
        assert_eq!(incoming.accounts.len(), 1);
        assert_eq!(incoming.accounts[0].token, "secret");
    }

    #[test]
    fn validate_clamps_upper_bounds_and_selection() {
        let mut cfg = AppConfig::default();
        cfg.ram = i64::MAX;
        cfg.resolution_w = 999_999;
        cfg.resolution_h = 999_999;
        cfg.liquid_speed = 999_999;
        cfg.selected_account = 99;
        cfg.accounts.push(account("offline", "Steve", "0"));
        cfg.validate();
        assert_eq!(cfg.ram, 65536);
        assert_eq!(cfg.resolution_w, 7680);
        assert_eq!(cfg.resolution_h, 4320);
        assert_eq!(cfg.liquid_speed, 200);
        assert_eq!(cfg.selected_account, 0);
    }

    #[test]
    fn avatar_url_matches_frontend_contract() {
        assert!(is_valid_avatar_url("https://xdlaunch.fun/avatars/a.png"));
        assert!(!is_valid_avatar_url("https://xdlaunch.fun/avatars/a.png?x=1"));
        assert!(!is_valid_avatar_url("https://xdlaunch.fun/avatars/"));
        assert!(!is_valid_avatar_url("https://example.com/avatars/a.png"));
    }

    #[test]
    fn legacy_palette_migration_runs_only_once() {
        let mut cfg = AppConfig::default();
        cfg.migrate_legacy_palette();
        assert_eq!(cfg.accent, "#1bd96a");
        assert!(cfg.legacy_palette_migrated);

        cfg.accent = "#ff4d00".into();
        cfg.accent_2 = "#ff7a33".into();
        cfg.background = "#140f0c".into();
        cfg.bg_color_2 = "#2a160d".into();
        cfg.panel_color = "#201511".into();
        cfg.text_color = "#f5ecdc".into();
        cfg.muted_color = "#cdb69e".into();
        cfg.danger_color = "#ff5a3c".into();
        cfg.success_color = "#ffb347".into();
        cfg.migrate_legacy_palette();
        assert_eq!(cfg.accent, "#ff4d00");
    }

    #[test]
    fn validate_dedupes_accounts_and_keeps_selected_login() {
        let mut cfg = AppConfig::default();
        cfg.accounts = vec![
            account("offline", "Steve", "0"),
            account("offline", "steve", "0"),
            account("xdaccount", "Alex", "secret"),
            account("offline", "", "0"),
        ];
        cfg.selected_account = 2;
        cfg.validate();
        assert_eq!(cfg.accounts.len(), 2);
        assert_eq!(cfg.selected_account, 1);
        assert_eq!(cfg.accounts[1].username, "Alex");
    }

    #[test]
    fn quarantine_copy_never_contains_account_secrets() {
        let safe = sanitize_config_text_for_quarantine(
            r#"{"accounts":[{"username":"Steve","token":"secret-token","refresh_token":"secret-refresh","token_dpapi":"blob"}]}"#,
        );
        assert!(!safe.contains("secret-token"));
        assert!(!safe.contains("secret-refresh"));
        assert!(!safe.contains("blob"));
        let damaged = sanitize_config_text_for_quarantine("{\"token\":\"secret-token\"");
        assert!(!damaged.contains("secret-token"));
    }

    #[test]
    fn disk_config_preserves_blob_when_secret_cannot_be_decrypted() {
        let mut cfg = AppConfig::default();
        let mut acc = account("microsoft", "Steve", "");
        acc.refresh_token.clear();
        acc.token_dpapi = "existing-blob".into();
        cfg.accounts.push(acc);
        let disk = config_for_disk(&cfg).unwrap();
        assert!(disk.accounts[0].token.is_empty());
        assert_eq!(disk.accounts[0].token_dpapi, "existing-blob");
    }

    #[test]
    fn preserve_secrets_keeps_undecryptable_blob() {
        let mut existing = AppConfig::default();
        let mut acc = account("microsoft", "Steve", "");
        acc.refresh_token.clear();
        acc.token_dpapi = "existing-blob".into();
        existing.accounts.push(acc);
        let mut incoming = AppConfig::default();
        let mut incoming_acc = account("microsoft", "Steve", "");
        incoming_acc.refresh_token.clear();
        incoming_acc.token_dpapi = "webview-supplied".into();
        incoming.accounts.push(incoming_acc);
        incoming.preserve_secrets_from(&existing);
        assert_eq!(incoming.accounts[0].token_dpapi, "existing-blob");
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_disk_config_hides_and_restores_secrets() {
        let mut cfg = AppConfig::default();
        cfg.accounts.push(account("microsoft", "Steve", "secret-token"));
        let disk = config_for_disk(&cfg).unwrap();
        let serialized = serde_json::to_string(&disk).unwrap();
        assert!(!serialized.contains("secret-token"));
        assert!(!serialized.contains("refresh-secret"));
        assert!(disk.accounts[0].token.is_empty());
        assert!(disk.accounts[0].refresh_token.is_empty());
        assert!(!disk.accounts[0].token_dpapi.is_empty());
        assert!(!disk.accounts[0].refresh_token_dpapi.is_empty());
        let mut restored = disk;
        restore_account_secrets(&mut restored);
        assert_eq!(restored.accounts[0].token, "secret-token");
        assert_eq!(restored.accounts[0].refresh_token, "refresh-secret");
        assert!(restored.accounts[0].token_dpapi.is_empty());
        let redacted = restored.redacted();
        assert!(redacted.accounts[0].token_dpapi.is_empty());
        assert!(redacted.accounts[0].refresh_token_dpapi.is_empty());
    }
}
