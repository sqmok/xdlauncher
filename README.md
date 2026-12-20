# xd launcher

**xd launcher** (xdlauncher) is a free, open-source Minecraft launcher for Windows and Linux, built with **Rust + Tauri 2** and **Vue 3**. It combines Prism-style isolated instances with a Modrinth-App-style mod catalog, one-click Fabric / Forge / NeoForge / OptiFine installs, automatic Java, and a fully themeable interface.

🌐 **Website & downloads:** [xdlaunch.fun](https://xdlaunch.fun) · 📦 **Releases:** [GitHub Releases](https://github.com/sqmok/xdlauncher/releases) · 📄 **License:** [MIT](LICENSE)

[Русская версия ниже](#xd-launcher--по-русски)

## Screenshots

| Home | Mod catalog |
|:---:|:---:|
| ![Home: continue playing and instance library](docs/screenshots/home.png) | ![Catalog: Modrinth, Minecraft Inside, RuMinecraft, CurseForge](docs/screenshots/catalog.png) |
| **Mod page** | **Settings & themes** |
| ![Mod page with description and install button](docs/screenshots/mod-page.png) | ![Settings: themes and color palette](docs/screenshots/settings.png) |

## Features

- **Isolated instances** — every instance has its own game folder, mods, worlds, configs and logs. Create, duplicate, group, import and export instances; import Modrinth `.mrpack` modpacks.
- **Mod loaders** — Vanilla, Fabric, Forge, NeoForge and OptiFine, installed automatically, including `inheritsFrom` versions, libraries, natives and assets.
- **Content catalogs** — browse and install mods, resource packs, data packs, shaders and modpacks from **Modrinth**, **CurseForge**, **Minecraft Inside** and **RuMinecraft**, with required dependencies resolved automatically.
- **Accounts** — Microsoft (OAuth 2.0 + PKCE → Xbox Live → XSTS → Minecraft), offline, ely.by and xdaccount (via authlib-injector), with skins and capes.
- **Automatic Java** — picks the required Java major version and downloads an Adoptium runtime if needed; Aikar's JVM flags available.
- **FPS Boost** — one toggle installs performance mods for your loader/version, applies a GC profile and lighter graphics settings, and fully reverts its own changes when turned off.
- **Instance tools** — built-in file manager and text editor, game logs and crash reports, server list editor, enable/disable/delete installed content.
- **Download mirrors** — Mojang or BMCLAPI mirrors for regions where official servers are slow or blocked.
- **Customization** — preset themes (dark, light, colorful), custom color palette with HEX input and eyedropper.
- **Discord Rich Presence**, single-instance window, built-in auto-updater with SHA-256 verification.
- **Security-minded** — strict CSP, minimal Tauri capabilities, account tokens stored with Windows DPAPI / system keyring on Linux & macOS, path-traversal checks, imported instances never inherit custom Java paths, JVM args or launch hooks.

## Download

Get the installer from [xdlaunch.fun](https://xdlaunch.fun) or from [GitHub Releases](https://github.com/sqmok/xdlauncher/releases):

| Platform | Package |
|---|---|
| Windows 10/11 x64 | `xd-launcher_<version>_x64-setup.exe` (NSIS) |
| Linux x86_64 | `.AppImage` (auto-updates) or `.deb` |
| macOS 11+ | code and bundle config ready; no published DMG yet |

## Building from source

Requirements: [Rust](https://rustup.rs) (stable), [Node.js](https://nodejs.org) 20+, and the [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS.

```bash
npm install
npm run tauri dev      # development mode (starts Vite automatically)
npm run tauri build    # release build: installer in src-tauri/target/release/bundle/
```

## Tech stack

| Layer | Technology |
|---|---|
| Backend | Rust, Tauri 2, tokio, reqwest |
| Frontend | Vue 3, Vite, marked + DOMPurify |
| Installer | NSIS (Windows), AppImage / deb (Linux), DMG (macOS) |

### Project structure

```
src-tauri/src/
  lib.rs              app entry, window, command registration
  commands.rs         Tauri commands (frontend API)
  instances.rs        isolated instances, import/export
  instance_manager.rs instance file manager, logs, servers
  installers.rs       Vanilla / Fabric / Forge / NeoForge / OptiFine
  libraries.rs        Maven coordinates, libraries, natives, assets
  launch_command.rs   launch command builder
  launch_core.rs      game process, logs, crash reports
  java.rs             Java detection and Adoptium auto-install
  microsoft_auth.rs   Microsoft / ely.by / xdaccount / offline auth
  modrinth.rs         Modrinth catalog and modpacks
  services.rs         Modrinth + xdaccount API helpers
  sources.rs          CurseForge, Minecraft Inside, RuMinecraft
  fps_boost.rs        reversible FPS Boost mode
  discord_rpc.rs      Discord Rich Presence
  net.rs              HTTP client and mirrors
  paths.rs            paths, config, secret storage
  update.rs           auto-updater
src/                  Vue 3 frontend (App.vue, components/, styles.css)
```

## Disclaimer

xd launcher is an independent project. Minecraft is a trademark of Mojang Synergies AB. Not an official Minecraft product; not approved by or associated with Mojang, Microsoft or Modrinth.

---

# xd launcher — по-русски

**xd launcher** (xdlauncher) — бесплатный Minecraft-лаунчер с открытым исходным кодом для Windows и Linux на **Rust + Tauri 2** и **Vue 3**. Изолированные инстансы, каталог модов Modrinth / CurseForge / Minecraft Inside / RuMinecraft, установка Fabric, Forge, NeoForge и OptiFine в один клик, автоматическая Java, Буст FPS и полная кастомизация интерфейса.

🌐 **Сайт и загрузка:** [xdlaunch.fun](https://xdlaunch.fun)

### Возможности

- Отдельные инстансы со своими модами, мирами и настройками; импорт и экспорт, модпаки `.mrpack`.
- Vanilla, Fabric, Forge, NeoForge, OptiFine — автоматическая установка.
- Моды, ресурспаки, датапаки, шейдеры и модпаки из Modrinth, CurseForge, Minecraft Inside и RuMinecraft с автоматическими зависимостями.
- Аккаунты: Microsoft, офлайн, ely.by, xdaccount; скины и плащи.
- Автоматическая установка нужной Java (Adoptium), флаги Aikar.
- Буст FPS: моды производительности и облегчённая графика одним переключателем, полностью обратимо.
- Файловый менеджер инстанса, логи и crash-репорты, список серверов.
- Зеркала Mojang ↔ BMCLAPI — работает без VPN.
- Темы, своя палитра, Discord Rich Presence, автообновление с проверкой SHA-256.

### Сборка

```bash
npm install
npm run tauri dev      # режим разработки
npm run tauri build    # релизная сборка
```

Лицензия — [MIT](LICENSE).
