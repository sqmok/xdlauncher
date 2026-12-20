# XdLauncher-Tauri — xd launcher на Rust + Tauri 2 + Vue 3

🌐 **Сайт и загрузка:** [xdlaunch.fun](https://xdlaunch.fun)

## Скриншоты

| Главная | Каталог модов |
|:---:|:---:|
| ![Главная: продолжить играть и библиотека инстансов](docs/screenshots/home.png) | ![Каталог: Modrinth, Minecraft Inside, RuMinecraft, CurseForge](docs/screenshots/catalog.png) |
| **Страница мода** | **Настройки и темы** |
| ![Страница мода с описанием и установкой](docs/screenshots/mod-page.png) | ![Настройки: темы и палитра](docs/screenshots/settings.png) |

Полный перенос WPF-лаунчера `XdLauncher` (C#) на **Rust / Tauri 2** с фронтендом на **Vue 3 + Vite**.

## Структура

```
XdLauncher-Tauri/
├── src-tauri/               Rust backend
│   └── src/
│       ├── main.rs          точка входа, регистрация команд
│       ├── constants.rs     Constants.cs — URL, флаги, версии
│       ├── paths.rs         Paths.cs + AppConfig.cs — пути, конфиг, аккаунты
│       ├── net.rs           Net.cs + Mirrors.cs — HTTP-клиент, зеркала (BMCLAPI)
│       ├── libraries.rs     Lib.cs — Maven, библиотеки, natives, assets
│       ├── installers.rs    Vanilla/Fabric/Forge/NeoForge/OptiFine/Authlib
│       ├── java.rs          JavaRuntime.cs — Adoptium авто-Java
│       ├── launch_command.rs LaunchCommand.cs + Shlex.cs — сборка команды
│       ├── launch_core.rs   LaunchCore.cs — процесс запуска, лог, crash-репорты
│       ├── microsoft_auth.rs MicrosoftAuth.cs — OAuth2+PKCE, Xbox Live, XSTS
│       ├── services.rs      Modrinth.cs + XdApi.cs
│       ├── update.rs        UpdateService.cs — проверка обновлений
│       └── commands.rs      Tauri-команды (API для фронтенда)
├── src/                     Vue 3 фронтенд
│   ├── App.vue              боковое меню + прогресс-бар
│   ├── api.js               invoke/listen-обёртка
│   └── components/
│       ├── TabPlay.vue      запуск, список версий, лог
│       ├── TabAccounts.vue  offline / Microsoft / ely.by / xdaccount
│       ├── TabMods.vue      Modrinth + xdaccount (моды/ресурспаки/шейдеры)
│       ├── TabSettings.vue  RAM, Java, JVM-флаги, зеркало, разрешение
│       └── TabAbout.vue     версия, проверка обновлений
└── package.json             Vite + Vue
```

## Сборка и запуск

```bash
# режим разработки (Tauri запустит vite сам)
cd src-tauri && cargo tauri dev   # или: npm run dev + cargo run

# релизная сборка (NSIS-установщик)
npm run build
cd src-tauri && cargo tauri build
```

Быстрая проверка:
```bash
npm install
npm run build        # фронтенд -> dist/
cd src-tauri
cargo build          # backend
```

## Что перенесено (все возможности C#-версии)

- ✅ Vanilla / Fabric / Forge / NeoForge / OptiFine установка и запуск
- ✅ Наследование `inheritsFrom`, сборка `-cp`, natives, assets (с зеркалами)
- ✅ Авто-Java (Adoptium), проверка major-версии, Aikar-флаги
- ✅ Офлайн / ely.by / xdaccount авторизация, authlib-injector
- ✅ Microsoft OAuth2+PKCE (localhost redirect), Xbox Live → XSTS → Minecraft
- ✅ Зеркала Mojang ↔ BMCLAPI (режим "ru" без VPN)
- ✅ Modrinth: поиск и установка модов/ресурспаков/шейдеров
- ✅ xdaccount API: моды, скины, плащи, профиль
- ✅ Проверка обновлений через version.json
- ✅ Лог игры (stdout/stderr), crash-репорты, отдельная консоль
- ✅ Конфиг `~/.xdlauncher/xdlauncher_config.json` (совместим со старым форматом)

## Настройка перед публикацией

1. `src-tauri/src/constants.rs` → `MS_CLIENT_ID`: вписать Client ID приложения Azure/Entra
   (redirect `http://localhost:25585`).
2. Иконка `src-tauri/icons/icon.ico` — замените на настоящую.
3. Обновление: оставить `version.json` + установщик на `xdlaunch.fun`.
