//! Ядро запуска игры с изолированной папкой инстанса.

use crate::instances::{self, Instance};
use crate::java;
use crate::launch_command::{self, LaunchOptions};
use crate::microsoft_auth;
use crate::paths::{self, Account, AppConfig};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::AsyncReadExt;

pub struct LaunchContext {
    pub cfg: AppConfig,
    pub account: Account,
    pub mc_version: String,
    pub loader: String,
    pub instance: Instance,
    pub quick_play_kind: String,
    pub quick_play_value: String,
}

#[derive(Clone, serde::Serialize)]
pub struct ProgressPayload {
    pub value: i64,
    pub maximum: i64,
    pub status: String,
}

#[derive(Clone, serde::Serialize)]
pub struct LogPayload {
    pub line: String,
}

type LogRedactor = Arc<Mutex<Vec<String>>>;

fn register_secret(redactor: &LogRedactor, secret: &str) {
    if secret.len() < 8 || secret == "0" {
        return;
    }
    let mut secrets = redactor.lock().unwrap_or_else(|e| e.into_inner());
    if !secrets.iter().any(|value| value == secret) {
        secrets.push(secret.to_string());
    }
}

fn redact_secrets(line: String, secrets: &[String]) -> String {
    let mut line = line;
    for secret in secrets {
        if secret.len() >= 8 && secret != "0" {
            line = line.replace(secret, "***");
        }
    }
    line
}

fn make_log(app: &AppHandle, redactor: LogRedactor) -> crate::installers::Log {
    let app = app.clone();
    Arc::new(move |line: String| {
        let secrets = redactor.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let line = redact_secrets(line, &secrets);
        let _ = app.emit("log", LogPayload { line });
    })
}

fn progress(app: &AppHandle, status: &str) {
    let _ = app.emit("progress", ProgressPayload { value: -1, maximum: -1, status: status.to_string() });
}

fn launch_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

const MAX_LOG_LINES_PER_SECOND: usize = 200;
const MAX_LOG_BYTES_PER_SECOND: usize = 128 * 1024;
const MAX_LOG_BATCH_LINES: usize = 50;
const MAX_LOG_BATCH_BYTES: usize = 32 * 1024;
const MAX_CUSTOM_COMMAND_LOG_BYTES: usize = 128 * 1024;

struct OutputLimiter {
    window_start: Instant,
    lines: usize,
    bytes: usize,
    dropped: u64,
    total_bytes: usize,
    cap_total: bool,
}

impl OutputLimiter {
    fn new(cap_total: bool) -> Self {
        Self {
            window_start: Instant::now(),
            lines: 0,
            bytes: 0,
            dropped: 0,
            total_bytes: 0,
            cap_total,
        }
    }

    fn check(&mut self, len: usize, now: Instant) -> (bool, Option<u64>) {
        let mut summary = None;
        if now.duration_since(self.window_start) >= Duration::from_secs(1) {
            if self.dropped > 0 {
                summary = Some(self.dropped);
                self.dropped = 0;
            }
            self.window_start = now;
            self.lines = 0;
            self.bytes = 0;
        }
        if (self.cap_total && self.total_bytes.saturating_add(len) > MAX_CUSTOM_COMMAND_LOG_BYTES)
            || self.lines >= MAX_LOG_LINES_PER_SECOND
            || self.bytes.saturating_add(len) > MAX_LOG_BYTES_PER_SECOND
        {
            self.dropped += 1;
            return (false, summary);
        }
        self.lines += 1;
        self.bytes = self.bytes.saturating_add(len);
        self.total_bytes = self.total_bytes.saturating_add(len);
        (true, summary)
    }

    fn take_dropped(&mut self) -> u64 {
        std::mem::take(&mut self.dropped)
    }
}

fn queue_log_line(
    tx: &tokio::sync::mpsc::Sender<String>,
    prefix: &str,
    line: &[u8],
    truncated: bool,
    dropped: &AtomicU64,
) {
    let text = String::from_utf8_lossy(line);
    let text = text.trim_end_matches('\r');
    if text.trim().is_empty() {
        return;
    }
    let mut out = format!("{prefix} {text}");
    if truncated {
        out.push_str(" … [строка обрезана]");
    }
    // Pipe никогда не блокируется из-за UI: при переполнении ограниченной
    // очереди строки отбрасываются и учитываются в счётчике.
    if tx.try_send(out).is_err() {
        dropped.fetch_add(1, Ordering::Relaxed);
    }
}

fn flush_log_batch(batch: &mut Vec<String>, batch_bytes: &mut usize, log: &crate::installers::Log) {
    if !batch.is_empty() {
        log(batch.join("\n"));
        batch.clear();
        *batch_bytes = 0;
    }
}

async fn drain_pipe<R>(mut reader: R, prefix: String, log: crate::installers::Log, cap_total: bool)
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(256);
    let channel_dropped = Arc::new(AtomicU64::new(0));
    let reader_dropped = channel_dropped.clone();
    let reader_prefix = prefix.clone();
    tokio::spawn(async move {
        let mut buf = [0u8; 8192];
        let mut line: Vec<u8> = Vec::new();
        let mut truncated = false;
        loop {
            match reader.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => {
                    for &b in &buf[..n] {
                        if b == b'\n' {
                            queue_log_line(&tx, &reader_prefix, &line, truncated, &reader_dropped);
                            line.clear();
                            truncated = false;
                        } else if line.len() < 8192 {
                            line.push(b);
                        } else {
                            truncated = true;
                        }
                    }
                }
                Err(_) => break,
            }
        }
        if !line.is_empty() {
            queue_log_line(&tx, &reader_prefix, &line, truncated, &reader_dropped);
        }
    });

    let mut limiter = OutputLimiter::new(cap_total);
    let mut batch: Vec<String> = Vec::new();
    let mut batch_bytes = 0usize;
    loop {
        match tokio::time::timeout(Duration::from_millis(100), rx.recv()).await {
            Ok(Some(line)) => {
                let (allowed, summary) = limiter.check(line.len(), Instant::now());
                if let Some(dropped) = summary {
                    flush_log_batch(&mut batch, &mut batch_bytes, &log);
                    log(format!("{prefix} пропущено {dropped} строк вывода (ограничение скорости лога)"));
                }
                if allowed {
                    batch_bytes = batch_bytes.saturating_add(line.len() + 1);
                    batch.push(line);
                    if batch.len() >= MAX_LOG_BATCH_LINES || batch_bytes >= MAX_LOG_BATCH_BYTES {
                        flush_log_batch(&mut batch, &mut batch_bytes, &log);
                    }
                }
            }
            Ok(None) => break,
            Err(_) => flush_log_batch(&mut batch, &mut batch_bytes, &log),
        }
    }
    flush_log_batch(&mut batch, &mut batch_bytes, &log);
    let dropped = limiter.take_dropped() + channel_dropped.load(Ordering::Relaxed);
    if dropped > 0 {
        log(format!("{prefix} пропущено {dropped} строк вывода (ограничение скорости лога)"));
    }
}

async fn run_custom_command(command_text: &str, game_dir: &Path, label: &str, log: &crate::installers::Log) {
    let command_text = command_text.trim();
    if command_text.is_empty() { return; }
    log(format!("выполняю {label}-команду инстанса..."));
    let mut command = if cfg!(windows) {
        let mut c = tokio::process::Command::new("cmd");
        c.args(["/C", command_text]);
        c
    } else {
        let mut c = tokio::process::Command::new("sh");
        c.args(["-c", command_text]);
        c
    };
    command.current_dir(game_dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            log(format!("не удалось выполнить {label}-команду: {e}"));
            return;
        }
    };
    let stdout_task = child.stdout.take().map(|s| tokio::spawn(drain_pipe(s, format!("[{label}]"), log.clone(), true)));
    let stderr_task = child.stderr.take().map(|s| tokio::spawn(drain_pipe(s, format!("[{label}]"), log.clone(), true)));
    match tokio::time::timeout(Duration::from_secs(120), child.wait()).await {
        Ok(Ok(status)) => {
            if !status.success() {
                log(format!("{label}-команда завершилась с кодом {}", status.code().unwrap_or(-1)));
            }
        }
        Ok(Err(e)) => log(format!("не удалось дождаться {label}-команды: {e}")),
        Err(_) => {
            log(format!("{label}-команда не завершилась за 120 секунд и была остановлена"));
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
    }
    for task in [stdout_task, stderr_task].into_iter().flatten() {
        let _ = tokio::time::timeout(Duration::from_secs(5), task).await;
    }
}

fn same_account(a: &Account, b: &Account) -> bool {
    a.type_ == b.type_
        && ((!a.uuid.is_empty() && a.uuid == b.uuid)
            || a.username.eq_ignore_ascii_case(&b.username))
}

fn load_stored_config() -> Option<AppConfig> {
    let text = std::fs::read_to_string(paths::config_path()).ok()?;
    let mut cfg: AppConfig = serde_json::from_str(&text).ok()?;
    paths::restore_account_secrets(&mut cfg);
    cfg.validate();
    Some(cfg)
}

/// Аккаунт берётся из живого состояния приложения, а не из снимка в
/// LaunchContext: там лежит уже ротированный refresh token прошлого запуска.
fn reconcile_account(app: &AppHandle, account: &Account) -> Account {
    if let Some(state) = app.try_state::<paths::ConfigState>() {
        let cfg = state.lock();
        if let Some(found) = cfg.accounts.iter().find(|a| same_account(a, account)) {
            return found.clone();
        }
    }
    load_stored_config()
        .and_then(|cfg| cfg.accounts.into_iter().find(|a| same_account(a, account)))
        .unwrap_or_else(|| account.clone())
}

/// Обновлённый аккаунт пишется в живое состояние и в сохранённый конфиг, а не
/// в effective-копию с настройками инстанса: иначе RAM/Java/args инстанса
/// становились глобальными, а ротированный refresh token терялся.
fn persist_refreshed_account(app: &AppHandle, old: &Account, fresh: &Account) -> Result<(), String> {
    if let Some(state) = app.try_state::<paths::ConfigState>() {
        // Lock держится и на записи файла: иначе параллельный save_config мог
        // быть перезаписан устаревшим снимком.
        let _mutation = state.mutation_guard();
        let mut cfg = state.lock();
        if let Some(slot) = cfg.accounts.iter_mut().find(|a| same_account(a, old)) {
            *slot = fresh.clone();
        } else {
            cfg.accounts.push(fresh.clone());
        }
        return paths::save_config(&cfg);
    }
    let mut stored = load_stored_config()
        .ok_or("сохранённый конфиг отсутствует или повреждён")?;
    if let Some(slot) = stored.accounts.iter_mut().find(|a| same_account(a, old)) {
        *slot = fresh.clone();
    } else {
        stored.accounts.push(fresh.clone());
    }
    paths::save_config(&stored)
}

/// Запуск игры. Возвращает статус ("running" — игра работает в фоне, "exited" с кодом).
pub async fn run(app: AppHandle, ctx: LaunchContext) -> Result<String, String> {
    // Установка версий, Java, библиотек и natives идёт в общие каталоги:
    // параллельные запуски не должны писать их одновременно.
    let _guard = launch_lock().lock().await;
    let instance_id = ctx.instance.id.clone();
    let instance_name = ctx.instance.name.clone();
    let running_guard = instances::try_begin_running_instance(&instance_id)
        .map_err(|e| format!("инстанс {instance_name}: {e}"))?;
    run_inner(app, ctx, running_guard).await
}

async fn run_inner(
    app: AppHandle,
    ctx: LaunchContext,
    running_guard: instances::InstanceOperationGuard,
) -> Result<String, String> {
    paths::ensure_dirs();
    let instance = ctx.instance.clone();
    let game_dir = instances::ensure_dirs(&instance.id)?;
    let redactor: LogRedactor = Arc::new(Mutex::new(Vec::new()));
    register_secret(&redactor, &ctx.account.token);
    register_secret(&redactor, &ctx.account.refresh_token);
    register_secret(&redactor, &ctx.account.game_token);
    let log = make_log(&app, redactor.clone());
    let cfg = ctx.cfg.clone();
    log(format!("инстанс: {} ({})", instance.name, game_dir.to_string_lossy()));

    let launch_id = launch_command::ensure_version_installed(&cfg, &ctx.mc_version, &ctx.loader, &instance.loader_version, log.clone()).await?;

    log("проверяю библиотеки и natives...".into());
    crate::libraries::ensure_launch_libraries(&cfg, &launch_id, &log).await?;

    let mut account = reconcile_account(&app, &ctx.account);
    if account.type_ == "microsoft" && !account.refresh_token.is_empty() {
        match microsoft_auth::complete_refresh(&account.refresh_token).await {
            Ok(fresh) => {
                let old = account.clone();
                account.token = fresh.token;
                account.uuid = fresh.uuid;
                account.username = fresh.username;
                account.refresh_token = fresh.refresh_token;
                if let Err(e) = persist_refreshed_account(&app, &old, &account) {
                    log(format!("не удалось сохранить обновлённый аккаунт Microsoft: {e}"));
                }
            }
            Err(e) => log(format!("не удалось обновить токен Microsoft (может работать старый): {e}")),
        }
    }
    if account.type_ == "xdaccount" && !account.token.trim().is_empty() {
        match microsoft_auth::xd_game_token(&account.token).await {
            Ok(game_token) => {
                account.game_token = game_token;
                if let Err(e) = persist_refreshed_account(&app, &account, &account) {
                    log(format!("не удалось сохранить игровой токен xdaccount: {e}"));
                }
            }
            Err(e) => {
                if account.game_token.trim().is_empty() {
                    log(format!(
                        "не удалось получить отдельный игровой токен xdaccount, пробую токен аккаунта: {e}"
                    ));
                } else {
                    log("не удалось обновить игровой токен xdaccount, использую сохранённый".into());
                }
            }
        }
    }

    register_secret(&redactor, &account.token);
    register_secret(&redactor, &account.refresh_token);
    register_secret(&redactor, &account.game_token);
    let mut java_path: Option<PathBuf> = if cfg.java_path.trim().is_empty() {
        None
    } else {
        Some(PathBuf::from(cfg.java_path.trim()))
    };
    if cfg.java_auto {
        let major = java::get_java_major(&launch_id).await;
        log(format!("автоопределение Java: для {launch_id} нужна Java {major}, обеспечиваю её..."));
        match java::ensure_java(&cfg, major, log.clone()).await {
            Ok(p) => {
                log(format!("Java {major}: {}", p.display()));
                java_path = Some(p);
            }
            Err(e) => {
                let manual_ok = match &java_path {
                    Some(path) => java::get_installed_major(path).await == major,
                    None => false,
                };
                if manual_ok {
                    log(format!("не удалось авто-установить Java {major}, использую указанную вручную: {e}"));
                } else {
                    return Err(format!("не удалось подготовить Java {major}: {e}. Проверь интернет или укажи подходящую Java вручную в настройках."));
                }
            }
        }
    } else {
        launch_command::check_java(&cfg, &launch_id, java_path.as_ref(), log.clone()).await?;
        if java_path.is_none() { java_path = Some(PathBuf::from("java")); }
    }

    let jvm = launch_command::build_jvm_args(&cfg, &account).await?;
    let cmd = launch_command::build_command(
        &launch_id,
        jvm,
        LaunchOptions {
            username: account.username.clone(),
            uuid: account.uuid.clone(),
            token: if account.type_ == "xdaccount" && !account.game_token.trim().is_empty() {
                account.game_token.clone()
            } else {
                account.token.clone()
            },
            account_type: account.type_.clone(),
            java_path: java_path.clone(),
            resolution_w: cfg.resolution_w,
            resolution_h: cfg.resolution_h,
            game_dir: game_dir.clone(),
            server_address: instance.server_address.clone(),
            quick_play_kind: ctx.quick_play_kind.clone(),
            quick_play_value: ctx.quick_play_value.clone(),
        },
        &cfg.wrapper,
        log.clone(),
    ).await?;
    if cmd.is_empty() || cmd[0].is_empty() {
        return Err("не удалось собрать команду запуска игры".into());
    }

    run_custom_command(&instance.pre_launch_command, &game_dir, "pre-launch", &log).await;
    log("запускаю игру...".into());
    progress(&app, "запуск...");

    let mut command = tokio::process::Command::new(&cmd[0]);
    command.args(&cmd[1..]);
    command.current_dir(&game_dir);
    command.stdin(std::process::Stdio::null());
    if cfg.console {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NEW_CONSOLE: u32 = 0x00000010;
            command.creation_flags(CREATE_NEW_CONSOLE);
        }
    } else {
        command.stdout(std::process::Stdio::piped());
        command.stderr(std::process::Stdio::piped());
    }

    let mut child = command.spawn().map_err(|e| format!("не удалось запустить процесс игры: {e}"))?;
    instances::mark_launched(&instance.id);
    crate::discord_rpc::playing_started(&instance.id, &instance.name, &ctx.mc_version, &ctx.loader);
    let started = Instant::now();
    if let Some(stdout) = child.stdout.take() {
        tokio::spawn(drain_pipe(stdout, "[игра]".to_string(), log.clone(), false));
    }
    if let Some(stderr) = child.stderr.take() {
        tokio::spawn(drain_pipe(stderr, "[игра]".to_string(), log.clone(), false));
    }

    match tokio::time::timeout(Duration::from_secs(5), child.wait()).await {
        Ok(Ok(status)) => {
            let code = status.code().unwrap_or(-1);
            instances::record_playtime(&instance.id, started.elapsed().as_secs() as i64);
            run_custom_command(&instance.post_exit_command, &game_dir, "post-exit", &log).await;
            progress(&app, &format!("игра завершилась вскоре после запуска (код {code})"));
            let snippet = crash_snippet(&game_dir);
            if !snippet.is_empty() {
                log(format!("хвост лога игры:\n{snippet}"));
            }
            crate::discord_rpc::playing_finished(&instance.id);
            Ok(format!("exited:{code}"))
        }
        Ok(Err(e)) => {
            let _ = child.kill().await;
            crate::discord_rpc::playing_finished(&instance.id);
            Err(format!("не удалось дождаться завершения игры: {e}"))
        }
        Err(_) => {
            progress(&app, "игра запущена");
            let app2 = app.clone();
            let instance_id = instance.id.clone();
            let post_command = instance.post_exit_command.clone();
            let game_dir2 = game_dir.clone();
            let log2 = log.clone();
            tokio::spawn(async move {
                let status = child.wait().await;
                let code = status.ok().and_then(|s| s.code()).unwrap_or(-1);
                instances::record_playtime(&instance_id, started.elapsed().as_secs() as i64);
                run_custom_command(&post_command, &game_dir2, "post-exit", &log2).await;
                // Guard освобождается только после выхода игры и post-exit.
                drop(running_guard);
                crate::discord_rpc::playing_finished(&instance_id);
                let _ = app2.emit("progress", ProgressPayload {
                    value: 0,
                    maximum: 0,
                    status: format!("игра завершилась (код {code})"),
                });
            });
            Ok("running".into())
        }
    }
}

fn read_head_lines(path: &Path, max_lines: usize) -> String {
    use std::io::Read as _;
    let Ok(file) = std::fs::File::open(path) else { return String::new() };
    let mut buf = Vec::new();
    let _ = file.take(256 * 1024).read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).lines().take(max_lines).collect::<Vec<_>>().join("\n")
}

fn read_tail_lines(path: &Path, max_lines: usize) -> String {
    use std::io::{Read as _, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else { return String::new() };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(256 * 1024);
    if file.seek(SeekFrom::Start(start)).is_err() { return String::new(); }
    let mut buf = Vec::new();
    let _ = file.read_to_end(&mut buf);
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<&str> = text.lines().collect();
    if start > 0 && !lines.is_empty() { lines.remove(0); }
    let from = lines.len().saturating_sub(max_lines);
    lines[from..].join("\n")
}

fn crash_snippet(game_dir: &Path) -> String {
    if let Ok(entries) = std::fs::read_dir(game_dir.join("crash-reports")) {
        let mut files: Vec<_> = entries.flatten().filter(|e| {
            let n = e.file_name().to_string_lossy().to_lowercase();
            n.starts_with("crash-") && n.ends_with(".txt")
        }).collect();
        files.sort_by_key(|e| std::cmp::Reverse(e.metadata().and_then(|m| m.modified()).ok()));
        if let Some(f) = files.first() {
            if let Ok(meta) = f.metadata() {
                if let Ok(modified) = meta.modified() {
                    if modified.elapsed().unwrap_or_default() < Duration::from_secs(180) {
                        let text = read_head_lines(&f.path(), 60);
                        if !text.is_empty() {
                            return format!("crash: {}\n{text}", f.file_name().to_string_lossy());
                        }
                    }
                }
            }
        }
    }
    read_tail_lines(&game_dir.join("logs/latest.log"), 40)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_read_is_bounded_and_drops_partial_line() {
        let path = std::env::temp_dir().join(format!("xd-tail-{}.log", crate::net::unique_suffix()));
        let mut text = String::new();
        for i in 0..20000 { text.push_str(&format!("line-{i}\n")); }
        std::fs::write(&path, text).unwrap();
        let tail = read_tail_lines(&path, 3);
        assert_eq!(tail, "line-19997\nline-19998\nline-19999");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn log_redaction_and_output_limiter() {
        let secret = "secret-token-value".to_string();
        assert_eq!(
            redact_secrets(format!("token={secret} again {secret}"), &[secret]),
            "token=*** again ***"
        );
        let mut limiter = OutputLimiter::new(false);
        let now = Instant::now();
        for _ in 0..MAX_LOG_LINES_PER_SECOND {
            assert!(limiter.check(1, now).0);
        }
        assert!(!limiter.check(1, now).0);
        let (allowed, summary) = limiter.check(1, now + Duration::from_secs(1));
        assert!(allowed);
        assert_eq!(summary, Some(1));
    }
}
