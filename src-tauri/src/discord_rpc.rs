//! Discord Rich Presence через локальный IPC Discord.
//!
//! Никаких токенов и сетевых запросов: лаунчер подключается к именованному
//! каналу уже запущенного Discord (`discord-ipc-0` … `discord-ipc-9`) и
//! отправляет SET_ACTIVITY. Если Discord закрыт или Application ID ещё не
//! задан, модуль молча ждёт и периодически пробует подключиться снова.

use crate::constants::{DISCORD_APPLICATION_ID, DISCORD_LARGE_IMAGE};
use serde_json::{json, Map, Value};
use std::io::{self, Read, Write};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

trait ReadWrite: Read + Write {}
impl<T: Read + Write> ReadWrite for T {}
type Pipe = Box<dyn ReadWrite + Send>;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Presence {
    details: String,
    state: String,
    start: Option<i64>,
}

impl Presence {
    fn idle() -> Self {
        Self {
            details: "В лаунчере".into(),
            state: "Выбирает сборку".into(),
            start: Some(now_seconds()),
        }
    }

    fn playing(instance_name: &str, mc_version: &str, loader: &str) -> Self {
        let name = clean_text(instance_name);
        let details = if name.is_empty() { "Minecraft".into() } else { name };
        let loader = loader_label(loader);
        let version = clean_text(mc_version);
        let state = if version.is_empty() {
            loader.to_string()
        } else {
            format!("Minecraft {version} • {loader}")
        };
        Self { details, state, start: Some(now_seconds()) }
    }

    fn activity(&self) -> Value {
        let mut activity = Map::new();
        activity.insert("type".into(), json!(0));
        activity.insert("details".into(), json!(truncate(&self.details, 128)));
        activity.insert("state".into(), json!(truncate(&self.state, 128)));
        if let Some(start) = self.start {
            activity.insert("timestamps".into(), json!({ "start": start }));
        }
        if !DISCORD_LARGE_IMAGE.trim().is_empty() {
            activity.insert(
                "assets".into(),
                json!({
                    "large_image": DISCORD_LARGE_IMAGE,
                    "large_text": "xdlauncher"
                }),
            );
        }
        activity.insert(
            "buttons".into(),
            json!([{ "label": "Открыть xdlauncher", "url": "https://xdlaunch.fun" }]),
        );
        activity.insert("instance".into(), json!(false));
        Value::Object(activity)
    }
}

enum Message {
    SetEnabled(bool),
    Playing { id: String, presence: Presence },
    Finished { id: String },
}

static SENDER: OnceLock<Sender<Message>> = OnceLock::new();

pub fn init(enabled: bool) {
    let (tx, rx) = mpsc::channel::<Message>();
    if SENDER.set(tx).is_err() {
        return;
    }
    std::thread::Builder::new()
        .name("discord-rpc".into())
        .spawn(move || Manager::new(enabled).run(rx))
        .ok();
}

pub fn set_enabled(enabled: bool) {
    send(Message::SetEnabled(enabled));
}

pub fn playing_started(instance_id: &str, instance_name: &str, mc_version: &str, loader: &str) {
    send(Message::Playing {
        id: instance_id.to_string(),
        presence: Presence::playing(instance_name, mc_version, loader),
    });
}

pub fn playing_finished(instance_id: &str) {
    send(Message::Finished { id: instance_id.to_string() });
}

fn send(message: Message) {
    if let Some(tx) = SENDER.get() {
        let _ = tx.send(message);
    }
}

struct Manager {
    enabled: bool,
    idle: Presence,
    playing: Vec<(String, Presence)>,
    pipe: Option<Pipe>,
    last_sent: Option<Option<Presence>>,
    next_connect: Instant,
    nonce: u64,
}

impl Manager {
    fn new(enabled: bool) -> Self {
        Self {
            enabled,
            idle: Presence::idle(),
            playing: Vec::new(),
            pipe: None,
            last_sent: None,
            next_connect: Instant::now(),
            nonce: 0,
        }
    }

    fn current(&self) -> Presence {
        self.playing
            .last()
            .map(|(_, presence)| presence.clone())
            .unwrap_or_else(|| self.idle.clone())
    }

    fn run(mut self, rx: mpsc::Receiver<Message>) {
        self.sync();
        loop {
            let timeout = if self.enabled && self.pipe.is_none() && valid_application_id() {
                self.next_connect
                    .saturating_duration_since(Instant::now())
                    .clamp(Duration::from_millis(100), Duration::from_secs(15))
            } else {
                Duration::from_secs(3600)
            };
            match rx.recv_timeout(timeout) {
                Ok(message) => {
                    self.handle(message);
                    self.sync();
                }
                Err(RecvTimeoutError::Timeout) => self.sync(),
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    }

    fn handle(&mut self, message: Message) {
        match message {
            Message::SetEnabled(enabled) => self.enabled = enabled,
            Message::Playing { id, presence } => {
                self.playing.retain(|(existing, _)| existing != &id);
                self.playing.push((id, presence));
            }
            Message::Finished { id } => {
                self.playing.retain(|(existing, _)| existing != &id);
            }
        }
    }

    fn sync(&mut self) {
        if !valid_application_id() {
            return;
        }
        if self.pipe.is_none() {
            if !self.enabled || Instant::now() < self.next_connect {
                return;
            }
            match connect() {
                Some(pipe) => {
                    self.pipe = Some(pipe);
                    self.last_sent = None;
                }
                None => {
                    self.next_connect = Instant::now() + Duration::from_secs(15);
                    return;
                }
            }
        }
        let desired = if self.enabled { Some(self.current()) } else { None };
        if self.last_sent.as_ref() == Some(&desired) {
            return;
        }
        self.nonce = self.nonce.wrapping_add(1);
        let payload = json!({
            "cmd": "SET_ACTIVITY",
            "args": {
                "pid": std::process::id(),
                "activity": desired.as_ref().map(|presence| presence.activity())
            },
            "nonce": format!("xdlauncher-{}-{}", std::process::id(), self.nonce)
        });
        let sent = match self.pipe.as_mut() {
            Some(pipe) => write_frame(pipe, 1, &payload),
            None => return,
        };
        match sent {
            Ok(()) => self.last_sent = Some(desired),
            Err(_) => {
                self.pipe = None;
                self.last_sent = None;
                self.next_connect = Instant::now() + Duration::from_secs(15);
            }
        }
    }
}

fn valid_application_id() -> bool {
    let id = DISCORD_APPLICATION_ID.trim();
    id.len() >= 17 && id.chars().all(|c| c.is_ascii_digit())
}

fn connect() -> Option<Pipe> {
    let mut pipe = connect_pipe()?;
    let handshake = json!({ "v": 1, "client_id": DISCORD_APPLICATION_ID.trim() });
    write_frame(&mut pipe, 0, &handshake).ok()?;
    // Discord отвечает READY; ответ нужно прочитать, чтобы канал не забивался.
    read_frame(&mut pipe).ok()?;
    Some(pipe)
}

fn connect_pipe() -> Option<Pipe> {
    #[cfg(windows)]
    {
        for index in 0..10 {
            let path = format!(r"\\.\pipe\discord-ipc-{index}");
            if let Ok(file) = std::fs::OpenOptions::new().read(true).write(true).open(path) {
                return Some(Box::new(file));
            }
        }
    }
    #[cfg(unix)]
    {
        let mut bases: Vec<std::path::PathBuf> = Vec::new();
        for key in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"] {
            if let Ok(value) = std::env::var(key) {
                if !value.trim().is_empty() {
                    bases.push(std::path::PathBuf::from(value));
                }
            }
        }
        bases.push(std::path::PathBuf::from("/tmp"));
        for base in bases {
            for index in 0..10 {
                let path = base.join(format!("discord-ipc-{index}"));
                if let Ok(stream) = std::os::unix::net::UnixStream::connect(path) {
                    return Some(Box::new(stream));
                }
            }
        }
    }
    None
}

fn write_frame(pipe: &mut Pipe, opcode: u32, payload: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(payload).map_err(io::Error::other)?;
    pipe.write_all(&opcode.to_le_bytes())?;
    pipe.write_all(&(body.len() as u32).to_le_bytes())?;
    pipe.write_all(&body)?;
    pipe.flush()
}

fn read_frame(pipe: &mut Pipe) -> io::Result<Value> {
    let mut header = [0u8; 8];
    pipe.read_exact(&mut header)?;
    let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    if len > 1_000_000 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "discord ipc frame too large"));
    }
    let mut body = vec![0u8; len];
    pipe.read_exact(&mut body)?;
    serde_json::from_slice(&body).map_err(io::Error::other)
}

fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn loader_label(loader: &str) -> &'static str {
    match loader.trim().to_ascii_lowercase().as_str() {
        "fabric" => "Fabric",
        "forge" => "Forge",
        "neoforge" => "NeoForge",
        "optifine" => "OptiFine",
        _ => "Vanilla",
    }
}

fn clean_text(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            let _ = chars.next();
        } else if !c.is_control() {
            out.push(c);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_string();
    }
    value.chars().take(max_chars.saturating_sub(1)).collect::<String>() + "…"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playing_presence_cleans_minecraft_formatting() {
        let presence = Presence::playing("§aМой §lинстанс", "1.21.11", "fabric");
        assert_eq!(presence.details, "Мой инстанс");
        assert_eq!(presence.state, "Minecraft 1.21.11 • Fabric");
        let activity = presence.activity();
        assert_eq!(activity["assets"]["large_image"], "xdlauncher");
        assert_eq!(activity["buttons"][0]["url"], "https://xdlaunch.fun");
    }

    #[test]
    fn truncate_keeps_unicode_whole() {
        assert_eq!(truncate("абвгд", 4), "абв…");
    }
}
