//! HTTP-клиент и зеркала загрузки (порты Net.cs + Mirrors.cs).

use crate::constants::*;
use crate::paths::AppConfig;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
static AUTH_CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
static DOWNLOAD_SEMAPHORE: OnceLock<Arc<tokio::sync::Semaphore>> = OnceLock::new();
const MAX_TEXT_BYTES: u64 = 32 * 1024 * 1024;
const MAX_BYTES_BYTES: u64 = 128 * 1024 * 1024;
const MAX_DOWNLOAD_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const MAX_PARALLEL_DOWNLOADS: usize = 16;

fn build_client(authenticated: bool) -> Result<reqwest::Client, String> {
    // Авторизованные запросы не следуют редиректам вообще: reqwest не
    // удаляет пользовательские заголовки вида X-Token при смене origin,
    // а тело POST может содержать пароль или refresh token.
    let redirect = if authenticated {
        reqwest::redirect::Policy::custom(|attempt| {
            attempt.error("redirect blocked for authorized request")
        })
    } else {
        reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 10 {
                attempt.error("too many redirects")
            } else if attempt.previous().last().map(|u| u.scheme() == "https").unwrap_or(false)
                && attempt.url().scheme() != "https"
            {
                attempt.error("HTTPS downgrade redirect blocked")
            } else {
                attempt.follow()
            }
        })
    };
    reqwest::Client::builder()
        .user_agent(concat!("xd-launcher/", env!("CARGO_PKG_VERSION"), " (+https://xdlaunch.fun)"))
        .connect_timeout(Duration::from_secs(15))
        .pool_idle_timeout(Duration::from_secs(60))
        .tcp_nodelay(true)
        .http2_adaptive_window(true)
        .timeout(Duration::from_secs(120))
        .redirect(redirect)
        .build()
        .map_err(|e| format!("не удалось создать HTTP-клиент: {e}"))
}

fn client() -> Result<&'static reqwest::Client, String> {
    CLIENT.get_or_init(|| build_client(false)).as_ref().map_err(|e| e.clone())
}

fn auth_client() -> Result<&'static reqwest::Client, String> {
    AUTH_CLIENT.get_or_init(|| build_client(true)).as_ref().map_err(|e| e.clone())
}

/// Единый предел активных файловых загрузок и их временных файлов.
/// Разрешение берётся до отправки запроса и держится до конца записи.
pub(crate) async fn download_permit() -> Result<tokio::sync::OwnedSemaphorePermit, String> {
    let semaphore = DOWNLOAD_SEMAPHORE
        .get_or_init(|| Arc::new(tokio::sync::Semaphore::new(MAX_PARALLEL_DOWNLOADS)))
        .clone();
    semaphore.acquire_owned().await.map_err(|e| e.to_string())
}

pub(crate) fn is_sensitive_header(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "authorization" | "proxy-authorization" | "cookie" | "x-token" | "x-api-key" | "api-key"
    )
}

fn download_limit(expected_size: Option<u64>, max_bytes: u64) -> u64 {
    expected_size
        .filter(|size| *size > 0)
        .map(|size| size.min(max_bytes))
        .unwrap_or(max_bytes)
}

pub(crate) fn unique_suffix() -> String {
    use rand::Rng;
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{}-{seq}-{:032x}", std::process::id(), rand::thread_rng().gen::<u128>())
}

pub(crate) fn temp_path_for(dest: &Path) -> PathBuf {
    let parent = dest.parent().filter(|p| !p.as_os_str().is_empty()).map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
    let file_name = dest.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "download".to_string());
    parent.join(format!(".{file_name}.part-{}", unique_suffix()))
}

/// Rename поверх существующего файла. И std на Windows, и rename(2) на Unix
/// заменяют обычный файл без окна, в котором destination отсутствует.
pub(crate) fn replace_file(src: &Path, dest: &Path) -> Result<(), String> {
    std::fs::rename(src, dest).map_err(|e| e.to_string())
}

pub(crate) fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 { break; }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// SHA-1 нужен только для сверки с метаданными Mojang; отдельной зависимости в
/// Cargo.toml нет, а менять его эта задача не разрешает.
pub(crate) fn sha1_file(path: &Path) -> Result<String, String> {
    struct Sha1 { h: [u32; 5], buf: [u8; 64], buf_len: usize, total: u64 }
    impl Sha1 {
        fn process(&mut self, chunk: &[u8]) {
            let mut w = [0u32; 80];
            for i in 0..16 { w[i] = u32::from_be_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]); }
            for i in 16..80 { w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1); }
            let (mut a, mut b, mut c, mut d, mut e) = (self.h[0], self.h[1], self.h[2], self.h[3], self.h[4]);
            for i in 0..80 {
                let (f, k) = match i {
                    0..=19 => ((b & c) | ((!b) & d), 0x5a827999),
                    20..=39 => (b ^ c ^ d, 0x6ed9eba1),
                    40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdc),
                    _ => (b ^ c ^ d, 0xca62c1d6),
                };
                let tmp = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(w[i]);
                e = d; d = c; c = b.rotate_left(30); b = a; a = tmp;
            }
            self.h[0] = self.h[0].wrapping_add(a); self.h[1] = self.h[1].wrapping_add(b);
            self.h[2] = self.h[2].wrapping_add(c); self.h[3] = self.h[3].wrapping_add(d);
            self.h[4] = self.h[4].wrapping_add(e);
        }
        fn update(&mut self, mut data: &[u8]) {
            self.total = self.total.wrapping_add(data.len() as u64);
            if self.buf_len > 0 {
                let take = (64 - self.buf_len).min(data.len());
                self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
                self.buf_len += take;
                data = &data[take..];
                if self.buf_len == 64 {
                    let block = self.buf;
                    self.process(&block);
                    self.buf_len = 0;
                }
            }
            while data.len() >= 64 {
                self.process(&data[..64]);
                data = &data[64..];
            }
            if !data.is_empty() {
                self.buf[..data.len()].copy_from_slice(data);
                self.buf_len = data.len();
            }
        }
        fn finalize(mut self) -> String {
            let bit_len = self.total.wrapping_mul(8);
            self.update(&[0x80]);
            while self.buf_len != 56 { self.update(&[0]); }
            self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
            let block = self.buf;
            self.process(&block);
            self.h.iter().map(|x| format!("{x:08x}")).collect()
        }
    }
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut sha = Sha1 { h: [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0], buf: [0u8; 64], buf_len: 0, total: 0 };
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut chunk).map_err(|e| e.to_string())?;
        if n == 0 { break; }
        sha.update(&chunk[..n]);
    }
    Ok(sha.finalize())
}

pub(crate) fn file_hash_matches(path: &Path, expected: &str) -> bool {
    let expected = expected.trim().to_ascii_lowercase();
    if !expected.chars().all(|c| c.is_ascii_hexdigit()) { return false; }
    let actual = match expected.len() {
        40 => sha1_file(path),
        64 => sha256_file(path),
        _ => return false,
    };
    actual.map(|a| a == expected).unwrap_or(false)
}

pub fn is_ru(cfg: &AppConfig) -> bool { cfg.mirror.eq_ignore_ascii_case("ru") }

pub fn meta_url(cfg: &AppConfig, url: &str) -> String {
    if is_ru(cfg) { url.replace("https://piston-meta.mojang.com", BMCLAPI_BASE) } else { url.to_string() }
}

pub fn client_jar_url(cfg: &AppConfig, version_id: &str, official: &str) -> String {
    if is_ru(cfg) { format!("{BMCLAPI_BASE}/version/{version_id}/client") } else { official.to_string() }
}

pub fn asset_url(cfg: &AppConfig, hh: &str, hash: &str) -> String {
    if is_ru(cfg) { format!("{BMCLAPI_BASE}/assets/{hh}/{hash}") } else { format!("{RESOURCES_BASE}/{hh}/{hash}") }
}

pub fn library_base(cfg: &AppConfig) -> String {
    if is_ru(cfg) { format!("{BMCLAPI_BASE}/libraries/") } else { MOJANG_LIB_BASE.to_string() }
}

fn timeout(sec: u64) -> Duration { Duration::from_secs(sec.max(1)) }

async fn read_bytes_capped(resp: reqwest::Response, url: &str, max: u64) -> Result<Vec<u8>, String> {
    if resp.content_length().map(|n| n > max).unwrap_or(false) {
        return Err(format!("{url}: ответ слишком большой"));
    }
    use futures_util::StreamExt;
    let mut stream = resp.bytes_stream();
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| e.to_string())?;
        if bytes.len() as u64 + chunk.len() as u64 > max {
            return Err(format!("{url}: ответ слишком большой"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn read_text(resp: reqwest::Response, url: &str) -> Result<String, String> {
    let bytes = read_bytes_capped(resp, url, MAX_TEXT_BYTES).await?;
    String::from_utf8(bytes).map_err(|e| format!("{url}: ответ не UTF-8: {e}"))
}

async fn read_json(resp: reqwest::Response, url: &str) -> Result<serde_json::Value, String> {
    let text = read_text(resp, url).await?;
    serde_json::from_str(&text).map_err(|e| format!("json {url}: {e}"))
}

pub async fn get_string(url: &str, timeout_sec: u64) -> Result<String, String> {
    let resp = client()?.get(url).timeout(timeout(timeout_sec)).send().await
        .and_then(|r| r.error_for_status()).map_err(|e| format!("{url}: {e}"))?;
    read_text(resp, url).await
}

pub async fn get_json(url: &str, timeout_sec: u64) -> Result<serde_json::Value, String> {
    let text = get_string(url, timeout_sec).await?;
    serde_json::from_str(&text).map_err(|e| format!("json {url}: {e}"))
}

pub async fn try_get_json(url: &str, timeout_sec: u64) -> Option<serde_json::Value> { get_json(url, timeout_sec).await.ok() }
pub async fn try_get_string(url: &str, timeout_sec: u64) -> Option<String> { get_string(url, timeout_sec).await.ok() }

async fn save_response_limited<F: FnMut(u64, u64)>(
    resp: reqwest::Response,
    dest: &Path,
    mut on_progress: F,
    expected_size: Option<u64>,
    max_bytes: u64,
) -> Result<u64, String> {
    if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let total = resp.content_length();
    let limit = download_limit(expected_size, max_bytes);
    if total.map(|n| n > limit).unwrap_or(false) {
        return Err(format!("скачивание {} превышает ожидаемый размер или лимит", dest.display()));
    }
    if let (Some(expected), Some(total)) = (expected_size.filter(|n| *n > 0), total) {
        if total != expected {
            return Err(format!(
                "размер скачивания {} не совпал: сервер обещал {total}, ожидалось {expected}",
                dest.display()
            ));
        }
    }
    let tmp = temp_path_for(dest);
    let result = async {
        use futures_util::StreamExt;
        use tokio::io::AsyncWriteExt;
        let mut stream = resp.bytes_stream();
        let mut file = tokio::fs::File::create(&tmp).await.map_err(|e| e.to_string())?;
        let mut done = 0u64;
        let mut last = 0u64;
        while let Some(chunk) = stream.next().await {
            let bytes = chunk.map_err(|e| e.to_string())?;
            done = done.checked_add(bytes.len() as u64).ok_or("скачивание слишком большое")?;
            if done > limit { return Err(format!("скачивание {} превышает ожидаемый размер или лимит", dest.display())); }
            file.write_all(&bytes).await.map_err(|e| e.to_string())?;
            let total_n = total.unwrap_or(0);
            if done - last >= 128 * 1024 || (total_n > 0 && done >= total_n) {
                last = done;
                on_progress(done, total_n);
            }
        }
        if let Some(total) = total {
            if done != total {
                return Err(format!("неполное скачивание {}: получено {done} из {total} байт", dest.display()));
            }
        }
        if let Some(expected) = expected_size.filter(|n| *n > 0) {
            if done != expected {
                return Err(format!(
                    "размер скачивания {} не совпал: получено {done}, ожидалось {expected}",
                    dest.display()
                ));
            }
        }
        file.flush().await.map_err(|e| e.to_string())?;
        file.sync_all().await.map_err(|e| e.to_string())?;
        drop(file);
        replace_file(&tmp, dest)?;
        Ok::<u64, String>(done)
    }.await;
    if result.is_err() { let _ = std::fs::remove_file(&tmp); }
    result
}

pub async fn download(url: &str, dest: &Path, timeout_sec: u64) -> Result<(), String> {
    download_limited(url, dest, timeout_sec, None).await
}

pub(crate) async fn download_limited(
    url: &str,
    dest: &Path,
    timeout_sec: u64,
    expected_size: Option<u64>,
) -> Result<(), String> {
    let _permit = download_permit().await?;
    let resp = client()?.get(url).timeout(timeout(timeout_sec)).send().await
        .and_then(|r| r.error_for_status()).map_err(|e| format!("{url}: {e}"))?;
    save_response_limited(resp, dest, |_, _| {}, expected_size, MAX_DOWNLOAD_BYTES).await.map(|_| ())
}

pub async fn download_with_progress(url: &str, dest: &Path, timeout_sec: u64, on_progress: impl FnMut(u64, u64)) -> Result<(), String> {
    download_with_progress_limited(url, dest, timeout_sec, None, MAX_DOWNLOAD_BYTES, on_progress).await
}

pub(crate) async fn download_with_progress_limited(
    url: &str,
    dest: &Path,
    timeout_sec: u64,
    expected_size: Option<u64>,
    max_bytes: u64,
    on_progress: impl FnMut(u64, u64),
) -> Result<(), String> {
    let _permit = download_permit().await?;
    let resp = client()?.get(url).timeout(timeout(timeout_sec)).send().await
        .and_then(|r| r.error_for_status()).map_err(|e| format!("{url}: {e}"))?;
    save_response_limited(resp, dest, on_progress, expected_size, max_bytes).await.map(|_| ())
}

pub async fn post_json(url: &str, body: serde_json::Value, timeout_sec: u64, headers: &[(&str, &str)]) -> Result<serde_json::Value, String> {
    let mut req = auth_client()?.post(url).timeout(timeout(timeout_sec));
    for (k, v) in headers { req = req.header(*k, *v); }
    let resp = req.json(&body).send().await.and_then(|r| r.error_for_status()).map_err(|e| format!("{url}: {e}"))?;
    read_json(resp, url).await
}

pub async fn post_form(url: &str, form: &[(&str, &str)], timeout_sec: u64) -> Result<serde_json::Value, String> {
    let resp = auth_client()?.post(url).timeout(timeout(timeout_sec)).form(form).send().await
        .and_then(|r| r.error_for_status()).map_err(|e| format!("{url}: {e}"))?;
    read_json(resp, url).await
}

pub async fn get_json_with_token(url: &str, token: &str, timeout_sec: u64) -> Result<serde_json::Value, String> {
    let resp = auth_client()?.get(url).timeout(timeout(timeout_sec)).header("X-Token", token).send().await
        .and_then(|r| r.error_for_status()).map_err(|e| format!("{url}: {e}"))?;
    read_json(resp, url).await
}

pub async fn get_json_bearer(url: &str, bearer: &str, timeout_sec: u64) -> Result<serde_json::Value, String> {
    let resp = auth_client()?.get(url).timeout(timeout(timeout_sec)).header("Authorization", bearer).send().await
        .and_then(|r| r.error_for_status()).map_err(|e| format!("{url}: {e}"))?;
    read_json(resp, url).await
}

pub async fn get_bytes(url: &str, timeout_sec: u64) -> Result<Vec<u8>, String> {
    let resp = client()?.get(url).timeout(timeout(timeout_sec)).send().await
        .and_then(|r| r.error_for_status()).map_err(|e| format!("{url}: {e}"))?;
    read_bytes_capped(resp, url, MAX_BYTES_BYTES).await
}

#[derive(Debug, Clone)]
pub struct DownloadInfo {
    pub final_url: String,
    pub content_type: String,
    pub content_disposition: String,
    pub size: u64,
}

pub async fn get_string_with_headers(url: &str, timeout_sec: u64, headers: &[(&str, &str)]) -> Result<String, String> {
    let client = if headers.iter().any(|(name, _)| is_sensitive_header(name)) {
        auth_client()?
    } else {
        client()?
    };
    let mut req = client.get(url).timeout(timeout(timeout_sec));
    for (k, v) in headers { req = req.header(*k, *v); }
    let resp = req.send().await.and_then(|r| r.error_for_status()).map_err(|e| format!("{url}: {e}"))?;
    read_text(resp, url).await
}

pub async fn get_json_with_headers(url: &str, timeout_sec: u64, headers: &[(&str, &str)]) -> Result<serde_json::Value, String> {
    let text = get_string_with_headers(url, timeout_sec, headers).await?;
    serde_json::from_str(&text).map_err(|e| format!("json {url}: {e}"))
}

pub async fn post_form_string_with_headers(url: &str, form: &[(&str, &str)], timeout_sec: u64, headers: &[(&str, &str)]) -> Result<String, String> {
    let mut req = auth_client()?.post(url).timeout(timeout(timeout_sec));
    for (k, v) in headers { req = req.header(*k, *v); }
    let resp = req.form(form).send().await.and_then(|r| r.error_for_status()).map_err(|e| format!("{url}: {e}"))?;
    read_text(resp, url).await
}

pub async fn download_with_headers(url: &str, dest: &Path, timeout_sec: u64, headers: &[(&str, &str)]) -> Result<DownloadInfo, String> {
    let _permit = download_permit().await?;
    let client = if headers.iter().any(|(name, _)| is_sensitive_header(name)) {
        auth_client()?
    } else {
        client()?
    };
    let mut req = client.get(url).timeout(timeout(timeout_sec));
    for (k, v) in headers { req = req.header(*k, *v); }
    let resp = req.send().await.and_then(|r| r.error_for_status()).map_err(|e| format!("{url}: {e}"))?;
    let final_url = resp.url().to_string();
    let content_type = resp.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let content_disposition = resp.headers().get(reqwest::header::CONTENT_DISPOSITION).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let size = save_response_limited(resp, dest, |_, _| {}, None, MAX_DOWNLOAD_BYTES).await?;
    Ok(DownloadInfo { final_url, content_type, content_disposition, size })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sha1_and_sha256_known_vectors() {
        let p = std::env::temp_dir().join(format!("xd-hash-{}", unique_suffix()));
        std::fs::write(&p, b"abc").unwrap();
        assert_eq!(sha1_file(&p).unwrap(), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert!(file_hash_matches(&p, "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD"));
        std::fs::write(&p, b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq").unwrap();
        assert_eq!(sha1_file(&p).unwrap(), "84983e441c3bd26ebaae4aa1f95129e5e54670f1");
        assert!(!file_hash_matches(&p, &"0".repeat(40)));
        let _ = std::fs::remove_file(p);
    }
    #[test]
    fn replace_existing_and_unique_temps() {
        let dir = std::env::temp_dir().join(format!("xd-replace-{}", unique_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("f.jar");
        std::fs::write(&dest, b"old").unwrap();
        let tmp = temp_path_for(&dest);
        assert_ne!(tmp, temp_path_for(&dest));
        std::fs::write(&tmp, b"new").unwrap();
        replace_file(&tmp, &dest).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn client_build_and_download_limits() {
        assert!(client().is_ok());
        assert!(auth_client().is_ok());
        assert_eq!(download_limit(Some(10), 100), 10);
        assert_eq!(download_limit(Some(1000), 100), 100);
        assert_eq!(download_limit(None, 100), 100);
        assert!(is_sensitive_header("X-Token"));
        assert!(is_sensitive_header("authorization"));
        assert!(!is_sensitive_header("Referer"));
    }
}
