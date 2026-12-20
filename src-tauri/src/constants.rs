//! Константы лаунчера (порт Constants.cs).

pub const LAUNCHER_NAME: &str = "xd launcher";
pub const LAUNCHER_VERSION: &str = "5.1.0";

/// Базовые URL для обновлений (первый — основной).
pub const UPDATE_BASES: &[&str] = &[
    "https://xdlaunch.fun",
    "http://xdlaunch.work.gd",
];

pub const UPDATE_MANIFEST_PATH: &str = "/version.json";

/// API xdaccount.
pub const XDACCOUNT_API: &str = "https://xdlaunch.fun";

/// BMCLAPI — китайское зеркало.
pub const BMCLAPI_BASE: &str = "https://bmclapi2.bangbang93.com";

/// Microsoft OAuth client id зарегистрированного приложения xdlauncher.
pub const MS_CLIENT_ID: &str = "e59cd12d-39de-47e0-a576-3b636e544edd";
pub const MS_REDIRECT: &str = "http://localhost:25585";

/// Discord Rich Presence. Application ID берётся из Discord Developer Portal;
/// пустое значение означает, что приложение там ещё не создано, и RPC молча
/// выключен. Картинка с ключом `xdlauncher` загружается в Rich Presence →
/// Art Assets того же приложения.
pub const DISCORD_APPLICATION_ID: &str = "1582795379315974258";
pub const DISCORD_LARGE_IMAGE: &str = "xdlauncher";

pub const PINNED_VERSIONS: &[&str] = &[
    "1.21.8", "1.21.7", "1.21.6", "1.21.5", "1.21.4", "1.21.3", "1.21.2", "1.21.1", "1.21",
    "1.20.6", "1.20.5", "1.20.4", "1.20.3", "1.20.2", "1.20.1",
    "1.19.4", "1.19.3", "1.19.2", "1.18.2", "1.17.1", "1.16.5",
    "1.15.2", "1.14.4", "1.13.2", "1.12.2", "1.11.2", "1.10.2", "1.9.4", "1.8.9",
];

pub const MOJANG_MANIFEST: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
pub const MOJANG_LIB_BASE: &str = "https://libraries.minecraft.net/";
pub const RESOURCES_BASE: &str = "https://resources.download.minecraft.net";
pub const MAVEN_CENTRAL_BASE: &str = "https://repo1.maven.org/maven2/";

pub const FABRIC_META: &str = "https://meta.fabricmc.net/v2";
pub const FABRIC_META_MIRROR: &str = "https://bmclapi2.bangbang93.com/fabric-meta/v2";
pub const FABRIC_MAVEN: &str = "https://maven.fabricmc.net/";

pub const FORGE_MAVEN_BASE: &str = "https://maven.minecraftforge.net/";
pub const FORGE_METADATA_URL: &str =
    "https://maven.minecraftforge.net/net/minecraftforge/forge/maven-metadata.xml";

pub const NEOFORGE_BASE: &str = "https://maven.neoforged.net/releases/";
pub const NEOFORGE_METADATA_URL: &str =
    "https://maven.neoforged.net/releases/net/neoforged/neoforge/maven-metadata.xml";

pub const ADOPTIUM_API: &str = "https://api.adoptium.net/v3/assets/latest";

pub const AUTHLIB_META: &str = "https://authlib-injector.yushi.moe/artifact/latest.json";

/// Aikar's flags.
pub const OPTIMIZED_FLAGS: &[&str] = &[
    "-XX:+UseG1GC",
    "-XX:+ParallelRefProcEnabled",
    "-XX:MaxGCPauseMillis=200",
    "-XX:+UnlockExperimentalVMOptions",
    "-XX:+DisableExplicitGC",
    "-XX:+AlwaysPreTouch",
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
];
