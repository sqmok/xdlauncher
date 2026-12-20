//! Авторизация: offline, ely.by, xdaccount, Microsoft OAuth+PKCE.

use crate::constants::*;
use crate::net;
use crate::paths::{is_valid_avatar_url, Account};
use rand::Rng;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::time::Duration;

/// Named Microsoft login/refresh result. A tuple made it too easy to swap
/// username and token at the call site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MicrosoftAccount {
    pub username: String,
    pub uuid: String,
    pub token: String,
    pub refresh_token: String,
}

impl MicrosoftAccount {
    pub fn into_account(self) -> Account {
        Account {
            type_: "microsoft".into(),
            username: self.username,
            uuid: self.uuid,
            token: self.token,
            refresh_token: self.refresh_token,
            is_admin: false,
            avatar_url: String::new(),
            token_dpapi: String::new(),
            refresh_token_dpapi: String::new(),
            game_token: String::new(),
            game_token_dpapi: String::new(),
        }
    }
}

pub fn offline(username: &str) -> Account {
    let username = username.trim();
    Account {
        type_: "offline".into(),
        username: if username.is_empty() {
            "Player".into()
        } else {
            username.chars().take(64).collect()
        },
        uuid: String::new(),
        token: "0".into(),
        refresh_token: String::new(),
        is_admin: false,
        avatar_url: String::new(),
        token_dpapi: String::new(),
        refresh_token_dpapi: String::new(),
        game_token: String::new(),
        game_token_dpapi: String::new(),
    }
}

fn required_str<'a>(value: Option<&'a str>, message: &str) -> Result<&'a str, String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| message.to_string())
}

pub async fn elyby(username: &str, password: &str) -> Result<Account, String> {
    let username = username.trim();
    if username.is_empty() || password.is_empty() {
        return Err("укажи логин и пароль ely.by".into());
    }
    let body = serde_json::json!({
        "agent": {"name": "Minecraft", "version": 1},
        "username": username,
        "password": password,
        "requestUser": true,
    });
    let r = net::post_json("https://authserver.ely.by/auth/authenticate", body, 40, &[]).await?;
    let profile = r
        .get("selectedProfile")
        .ok_or("сервер ely.by не вернул профиль")?;
    Ok(Account {
        type_: "elyby".into(),
        username: required_str(
            profile.get("name").and_then(|n| n.as_str()),
            "сервер ely.by не вернул имя профиля",
        )?
        .chars()
        .take(64)
        .collect(),
        uuid: required_str(
            profile.get("id").and_then(|n| n.as_str()),
            "сервер ely.by не вернул UUID профиля",
        )?
        .to_string(),
        token: required_str(
            r.get("accessToken").and_then(|n| n.as_str()),
            "сервер ely.by не вернул токен",
        )?
        .to_string(),
        refresh_token: String::new(),
        is_admin: false,
        avatar_url: String::new(),
        token_dpapi: String::new(),
        refresh_token_dpapi: String::new(),
        game_token: String::new(),
        game_token_dpapi: String::new(),
    })
}

async fn xd_auth(path: &str, username: &str, password: &str) -> Result<Account, String> {
    let username = username.trim();
    if username.is_empty() || password.is_empty() {
        return Err("укажи логин и пароль xdaccount".into());
    }
    let r = net::post_json(
        &format!("{XDACCOUNT_API}{path}"),
        serde_json::json!({"username": username, "password": password}),
        40,
        &[],
    )
    .await?;
    if r.get("ok").and_then(|o| o.as_bool()) != Some(true) {
        let err = r.get("error").and_then(|e| e.as_str()).unwrap_or("ошибка");
        let detail = r.get("detail").and_then(|d| d.as_str()).unwrap_or("");
        return Err(format!("{err}{detail}"));
    }
    Ok(Account {
        type_: "xdaccount".into(),
        username: required_str(
            r.get("username").and_then(|u| u.as_str()),
            "сервер xdaccount не вернул имя профиля",
        )?
        .chars()
        .take(64)
        .collect(),
        uuid: required_str(
            r.get("uuid").and_then(|u| u.as_str()),
            "сервер xdaccount не вернул UUID профиля",
        )?
        .to_string(),
        token: required_str(
            r.get("token").and_then(|t| t.as_str()),
            "сервер xdaccount не вернул токен",
        )?
        .to_string(),
        refresh_token: String::new(),
        is_admin: r.get("is_admin").and_then(|b| b.as_bool()).unwrap_or(false),
        avatar_url: r
            .get("avatar")
            .and_then(|a| a.as_str())
            .filter(|url| is_valid_avatar_url(url))
            .unwrap_or("")
            .to_string(),
        token_dpapi: String::new(),
        refresh_token_dpapi: String::new(),
        game_token: String::new(),
        game_token_dpapi: String::new(),
    })
}

pub async fn xd_login(username: &str, password: &str) -> Result<Account, String> {
    xd_auth("/api/login", username, password).await
}

pub async fn xd_register(username: &str, password: &str) -> Result<Account, String> {
    xd_auth("/api/register", username, password).await
}

/// Веб-токен xdaccount нельзя передавать игре после разделения scope:
/// для Yggdrasil сервер выдаёт отдельный короткоживущий игровой токен.
pub async fn xd_game_token(web_token: &str) -> Result<String, String> {
    let web_token = web_token.trim();
    if web_token.is_empty() {
        return Err("нет веб-токена xdaccount для получения игрового токена".into());
    }
    let r = net::post_json(
        &format!("{XDACCOUNT_API}/api/game-token"),
        serde_json::json!({}),
        40,
        &[("X-Token", web_token)],
    )
    .await?;
    if r.get("ok").and_then(|o| o.as_bool()) != Some(true) {
        let err = r.get("error").and_then(|e| e.as_str()).unwrap_or("ошибка");
        let detail = r.get("detail").and_then(|d| d.as_str()).unwrap_or("");
        return Err(format!("{err}{detail}"));
    }
    required_str(
        r.get("game_token").and_then(|t| t.as_str()),
        "сервер xdaccount не вернул игровой токен",
    )
    .map(str::to_string)
}

// ---------- Открытие ссылок ----------

fn validate_open_url(url: &str) -> Result<String, String> {
    let url = url.trim();
    if url.is_empty()
        || url.len() > 8192
        || url.chars().any(|c| {
            c.is_whitespace() || c.is_control() || matches!(c, '"' | '<' | '>' | '\\')
        })
    {
        return Err("можно открывать только корректные http(s)-ссылки".into());
    }
    let lower = url.to_ascii_lowercase();
    let rest = if lower.starts_with("https://") {
        &url[8..]
    } else if lower.starts_with("http://") {
        &url[7..]
    } else {
        return Err("можно открывать только http(s)-ссылки".into());
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err("в ссылке не указан корректный адрес сайта".into());
    }
    let (host, port) = if let Some(after_bracket) = authority.strip_prefix('[') {
        let Some((host, after)) = after_bracket.split_once(']') else {
            return Err("в ссылке не указан корректный адрес сайта".into());
        };
        if after.is_empty() {
            (host, None)
        } else if let Some(port) = after.strip_prefix(':') {
            (host, Some(port))
        } else {
            return Err("в ссылке не указан корректный адрес сайта".into());
        }
    } else {
        match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    if let Some(port) = port {
        if port.parse::<u16>().map_or(true, |port| port == 0) {
            return Err("в ссылке указан некорректный порт".into());
        }
    }
    let host_ok = host.eq_ignore_ascii_case("localhost")
        || host.contains(':')
        || (host.contains('.')
            && !host.starts_with(['.', '-'])
            && !host.ends_with(['.', '-'])
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-'));
    if !host_ok {
        return Err("в ссылке не указан корректный адрес сайта".into());
    }
    Ok(url.to_string())
}

/// Открывает http(s)-ссылку в системном браузере без cmd.exe, поэтому `&`
/// в ссылке не может стать разделителем команд.
pub fn open_url(url: &str) -> Result<(), String> {
    let url = validate_open_url(url)?;
    tauri_plugin_opener::open_url(url, None::<&str>).map_err(|e| e.to_string())
}

// ---------- Microsoft ----------

fn base64url(data: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(data)
}

fn urlencode_component(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn is_configured_client_id(id: &str) -> bool {
    id.len() == 36
        && id.chars().enumerate().all(|(index, c)| {
            let hyphen_position = matches!(index, 8 | 13 | 18 | 23);
            hyphen_position == (c == '-') && (c == '-' || c.is_ascii_hexdigit())
        })
        && id.chars().any(|c| c != '0' && c != '-')
}

/// Полный вход Microsoft: сначала занимает redirect-порт, затем открывает
/// браузер и только после этого ждёт redirect.
pub async fn login() -> Result<MicrosoftAccount, String> {
    if !is_configured_client_id(MS_CLIENT_ID) {
        return Err(
            "Вход через Microsoft пока недоступен в этой сборке: не настроен идентификатор приложения Microsoft. Используй другой способ входа."
                .into(),
        );
    }
    let alphabet: Vec<char> = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-._~"
        .chars()
        .collect();
    let (verifier, state) = {
        let mut rng = rand::thread_rng();
        let verifier: String = (0..64)
            .map(|_| alphabet[rng.gen_range(0..alphabet.len())])
            .collect();
        let state: String = (0..32).map(|_| format!("{:x}", rng.gen_range(0..16))).collect();
        (verifier, state)
    };
    let challenge = base64url(&Sha256::digest(verifier.as_bytes()));
    let login_url = format!(
        "https://login.live.com/oauth20_authorize.srf?client_id={}&response_type=code&redirect_uri={}&scope=XboxLive.signin%20offline_access&state={}&code_challenge={}&code_challenge_method=S256&prompt=select_account",
        urlencode_component(MS_CLIENT_ID),
        urlencode_component(MS_REDIRECT),
        urlencode_component(&state),
        urlencode_component(&challenge)
    );

    let listener = bind_redirect_listener(25585).await?;
    open_url(&login_url)
        .map_err(|e| format!("не удалось открыть браузер для входа Microsoft: {e}"))?;
    let path = wait_for_redirect(listener, 300, &state).await?;
    let pars = parse_query(&path);
    if pars.get("state").map(String::as_str) != Some(state.as_str()) {
        return Err("ошибка проверки state — вход отменён".into());
    }
    let code = pars
        .get("code")
        .filter(|c| !c.is_empty())
        .ok_or_else(|| {
            format!(
                "вход не удался: {}",
                pars.get("error_description")
                    .cloned()
                    .unwrap_or_else(|| "нет кода".to_string())
            )
        })?;
    login_with_code(code, &verifier).await
}

async fn login_with_code(code: &str, verifier: &str) -> Result<MicrosoftAccount, String> {
    let tokens = net::post_form(
        "https://login.live.com/oauth20_token.srf",
        &[
            ("grant_type", "authorization_code"),
            ("client_id", MS_CLIENT_ID),
            ("code", code),
            ("redirect_uri", MS_REDIRECT),
            ("code_verifier", verifier),
            ("scope", "XboxLive.signin offline_access"),
        ],
        60,
    )
    .await?;
    let access = required_str(
        tokens.get("access_token").and_then(|t| t.as_str()),
        "OAuth не вернул access_token",
    )?
    .to_string();
    let refresh = required_str(
        tokens.get("refresh_token").and_then(|t| t.as_str()),
        "OAuth не вернул refresh_token",
    )?
    .to_string();
    chain(access, refresh).await
}

pub async fn complete_refresh(refresh_token: &str) -> Result<MicrosoftAccount, String> {
    if refresh_token.trim().is_empty() {
        return Err("у аккаунта Microsoft нет refresh token".into());
    }
    if !is_configured_client_id(MS_CLIENT_ID) {
        return Err(
            "Обновление входа Microsoft недоступно в этой сборке: не настроен идентификатор приложения Microsoft."
                .into(),
        );
    }
    let tokens = net::post_form(
        "https://login.live.com/oauth20_token.srf",
        &[
            ("grant_type", "refresh_token"),
            ("client_id", MS_CLIENT_ID),
            ("refresh_token", refresh_token),
            ("scope", "XboxLive.signin offline_access"),
        ],
        120,
    )
    .await?;
    let access = required_str(
        tokens.get("access_token").and_then(|t| t.as_str()),
        "refresh не вернул access_token",
    )?
    .to_string();
    let refresh = tokens
        .get("refresh_token")
        .and_then(|t| t.as_str())
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .unwrap_or(refresh_token)
        .to_string();
    chain(access, refresh).await
}

async fn chain(ms_access: String, refresh: String) -> Result<MicrosoftAccount, String> {
    // 1) Xbox Live
    let xbl = net::post_json(
        "https://user.auth.xboxlive.com/user/authenticate",
        serde_json::json!({
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT",
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": ms_access,
            }
        }),
        60,
        &[("x-xbl-contract-version", "1")],
    )
    .await?;
    let xbl_token = required_str(
        xbl.get("Token").and_then(|t| t.as_str()),
        "Xbox Live не вернул токен",
    )?
    .to_string();

    // 2) XSTS
    let xsts = net::post_json(
        "https://xsts.auth.xboxlive.com/xsts/authorize",
        serde_json::json!({
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT",
            "Properties": {
                "SandboxId": "RETAIL",
                "UserTokens": [xbl_token],
            }
        }),
        60,
        &[("x-xbl-contract-version", "1")],
    )
    .await?;
    let xsts_token = required_str(
        xsts.get("Token").and_then(|t| t.as_str()),
        "XSTS не вернул токен (нет подписки Java Edition?)",
    )?
    .to_string();
    let uhs = required_str(
        xsts.get("DisplayClaims")
            .and_then(|d| d.get("xui"))
            .and_then(|x| x.as_array())
            .and_then(|a| a.first())
            .and_then(|f| f.get("uhs"))
            .and_then(|u| u.as_str()),
        "XSTS не вернул идентификатор пользователя",
    )?
    .to_string();

    // 3) Minecraft
    let mc_login = net::post_json(
        "https://api.minecraftservices.com/authentication/login_with_xbox",
        serde_json::json!({"identityToken": format!("XBL3.0 x={uhs};{xsts_token}")}),
        60,
        &[],
    )
    .await?;
    let mc_token = required_str(
        mc_login.get("access_token").and_then(|t| t.as_str()),
        "Minecraft не вернул токен",
    )?
    .to_string();

    // 4) Профиль обязателен: аккаунт без имени и UUID сохранять нельзя.
    let profile = net::get_json_bearer(
        "https://api.minecraftservices.com/minecraft/profile",
        &format!("Bearer {mc_token}"),
        60,
    )
    .await
    .map_err(|e| format!("Microsoft не вернул профиль Minecraft: {e}"))?;
    let uuid = required_str(
        profile.get("id").and_then(|u| u.as_str()),
        "Microsoft не вернул UUID профиля Minecraft",
    )?
    .to_string();
    let username = required_str(
        profile.get("name").and_then(|u| u.as_str()),
        "Microsoft не вернул имя профиля Minecraft",
    )?
    .chars()
    .take(64)
    .collect();
    Ok(MicrosoftAccount {
        username,
        uuid,
        token: mc_token,
        refresh_token: refresh,
    })
}

async fn bind_redirect_listener(port: u16) -> Result<tokio::net::TcpListener, String> {
    tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .map_err(|e| {
            format!(
                "не удалось открыть локальный порт {port} для входа Microsoft (возможно, вход уже запущен): {e}"
            )
        })
}

/// Мини-HTTP-сервер redirect. Случайные локальные запросы, favicon и запросы
/// с чужим state не съедают единственную попытку входа.
async fn wait_for_redirect(
    listener: tokio::net::TcpListener,
    timeout_sec: u64,
    expected_state: &str,
) -> Result<String, String> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout_sec);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("вход не выполнен: истёк таймаут ожидания".into());
        }
        let accepted = tokio::time::timeout(remaining, listener.accept()).await;
        let stream = match accepted {
            Err(_) => return Err("вход не выполнен: истёк таймаут ожидания".into()),
            Ok(Err(_)) => {
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
            Ok(Ok((stream, _))) => stream,
        };
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("вход не выполнен: истёк таймаут ожидания".into());
        }
        let handled = tokio::time::timeout(
            Duration::from_secs(5).min(remaining),
            handle_redirect_connection(stream, expected_state),
        )
        .await;
        if let Ok(Some(path)) = handled {
            return Ok(path);
        }
    }
}

async fn handle_redirect_connection(
    mut stream: tokio::net::TcpStream,
    expected_state: &str,
) -> Option<String> {
    use tokio::io::AsyncReadExt;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match stream.read(&mut chunk).await {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() > 32768 || buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            Err(_) => return None,
        }
    }
    if buf.is_empty() {
        return None;
    }
    let raw = String::from_utf8_lossy(&buf);
    let first_line = raw.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("/");
    if method != "GET" {
        respond(&mut stream, "405 Method Not Allowed", "Method not allowed").await;
        return None;
    }
    let (route, query) = path.split_once('?').unwrap_or((path, ""));
    if route != "/" {
        respond(&mut stream, "404 Not Found", "Not found").await;
        return None;
    }
    let pars = parse_query_str(query);
    if pars.get("state").map(String::as_str) != Some(expected_state) {
        respond(&mut stream, "400 Bad Request", "Invalid state").await;
        return None;
    }
    let has_code = pars.get("code").map_or(false, |code| !code.is_empty());
    let has_error = pars.get("error").map_or(false, |error| !error.is_empty());
    if !has_code && !has_error {
        respond(&mut stream, "400 Bad Request", "Missing code").await;
        return None;
    }
    let html = "<html><body style='font-family:sans-serif;text-align:center;padding-top:60px'><h2>Готово! Возвращайся в xd launcher.</h2><p>Можешь закрыть эту вкладку.</p></body></html>";
    respond(&mut stream, "200 OK", html).await;
    Some(path.to_string())
}

async fn respond(stream: &mut tokio::net::TcpStream, status: &str, body: &str) {
    use tokio::io::AsyncWriteExt;
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(body.as_bytes()).await;
    let _ = stream.flush().await;
}

fn parse_query(path: &str) -> HashMap<String, String> {
    parse_query_str(path.split_once('?').map(|(_, query)| query).unwrap_or(""))
}

fn parse_query_str(query: &str) -> HashMap<String, String> {
    let mut pars = HashMap::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        if let Some((key, value)) = pair.split_once('=') {
            pars.insert(urldecode(key), urldecode(value));
        }
    }
    pars
}

fn urldecode(value: &str) -> String {
    let src = value.as_bytes();
    let mut bytes = Vec::with_capacity(src.len());
    let mut i = 0;
    while i < src.len() {
        match src[i] {
            b'%' if i + 2 < src.len() => {
                let hex = std::str::from_utf8(&src[i + 1..i + 3]).unwrap_or("");
                if let Ok(decoded) = u8::from_str_radix(hex, 16) {
                    bytes.push(decoded);
                    i += 3;
                } else {
                    bytes.push(src[i]);
                    i += 1;
                }
            }
            b'+' => {
                bytes.push(b' ');
                i += 1;
            }
            byte => {
                bytes.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_decoder_handles_truncated_and_invalid_sequences() {
        assert_eq!(urldecode("%1"), "%1");
        assert_eq!(urldecode("%"), "%");
        assert_eq!(urldecode("%zz"), "%zz");
        assert_eq!(urldecode("a+b%20c"), "a b c");
        assert_eq!(urldecode("%D1%81%D1%82%D0%B8%D0%B2"), "стив");
        assert_eq!(urldecode("стив%20x"), "стив x");
    }

    #[test]
    fn open_url_validation_rejects_non_http_and_missing_host() {
        assert!(validate_open_url("https://example.com/path?x=1&y=2").is_ok());
        assert!(validate_open_url("http://localhost:25585/?code=1").is_ok());
        assert!(validate_open_url("javascript:alert(1)").is_err());
        assert!(validate_open_url("https://").is_err());
        assert!(validate_open_url("https://exa mple.com").is_err());
        assert!(validate_open_url("https://user@example.com").is_err());
        assert!(validate_open_url("file:///C:/Windows").is_err());
    }

    #[test]
    fn placeholder_client_id_is_not_configured() {
        assert!(!is_configured_client_id(
            "00000000-0000-0000-0000-000000000000"
        ));
        assert!(!is_configured_client_id(""));
        assert!(is_configured_client_id(
            "123e4567-e89b-12d3-a456-426614174000"
        ));
    }

    #[test]
    fn query_parser_decodes_code_and_state() {
        let pars = parse_query("/?code=a%2Bb&state=x+y");
        assert_eq!(pars.get("code").map(String::as_str), Some("a+b"));
        assert_eq!(pars.get("state").map(String::as_str), Some("x y"));
    }
}
