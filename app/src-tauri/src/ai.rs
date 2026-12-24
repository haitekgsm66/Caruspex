//! The chat of the assistant with Claude (app/src/assistant/claude.ts). The
//! interface makes the request, this side adds the key and sends it: the key
//! never goes back to the interface, and nothing but this one address is
//! asked. Without a key nothing is ever sent.
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::settings::write_atomically;

const ADDRESS: &str = "https://api.anthropic.com/v1/messages?beta=true";

/// A whole conversation with its readings stays far below.
#[cfg(not(target_os = "ios"))]
const ANSWER_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Serialize)]
pub struct Answer {
    pub status: u16,
    pub body: String,
}

/// The key lies in a file of its own: the settings go to the interface and
/// into problem reports.
pub fn key_path(config_dir: &Path) -> PathBuf {
    config_dir.join("assistant-key.txt")
}

/// What was pasted, if it can be a key. It becomes a header, so nothing but
/// visible characters gets through.
fn clean(key: &str) -> Option<&str> {
    let key = key.trim();
    let fine =
        key.starts_with("sk-ant-") && key.len() <= 300 && key.bytes().all(|b| b.is_ascii_graphic());
    fine.then_some(key)
}

pub fn key(config_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(key_path(config_dir)).ok()?;
    clean(&text).map(str::to_string)
}

/// Keeps the key, or forgets it when `key` is empty. False: this is no key.
pub fn set_key(config_dir: &Path, key: &str) -> Result<bool, String> {
    let path = key_path(config_dir);
    if key.trim().is_empty() {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(true),
        };
    }
    let Some(key) = clean(key) else {
        return Ok(false);
    };
    std::fs::create_dir_all(config_dir).map_err(|e| e.to_string())?;
    write_atomically(&path, key.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let only_me = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(&path, only_me).map_err(|e| e.to_string())?;
    }
    Ok(true)
}

/// Sends one request. Blocks until the answer is there, for up to three
/// minutes. An error is a missing connection; what the service answers,
/// a refusal too, comes back as an answer.
#[cfg(not(target_os = "ios"))]
pub fn ask(key: &str, version: &str, beta: &str, body: &str) -> Result<Answer, String> {
    post(ADDRESS, key, version, beta, body)
}

#[cfg(target_os = "ios")]
pub fn ask(_key: &str, _version: &str, _beta: &str, _body: &str) -> Result<Answer, String> {
    Err("not available on iOS".into())
}

#[cfg(not(target_os = "ios"))]
fn post(url: &str, key: &str, version: &str, beta: &str, body: &str) -> Result<Answer, String> {
    use std::time::Duration;

    let mut request = crate::https::agent()
        .post(url)
        .header("Content-Type", "application/json")
        .header("x-api-key", key)
        .header("anthropic-version", version);
    if !beta.is_empty() {
        request = request.header("anthropic-beta", beta);
    }
    let mut response = request
        .config()
        .https_only(!cfg!(test))
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(180)))
        .build()
        .send(body)
        .map_err(|e| e.to_string())?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .with_config()
        .limit(ANSWER_BYTES)
        .read_to_string()
        .map_err(|e| e.to_string())?;
    Ok(Answer { status, body })
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn a_key_is_kept_and_forgotten() {
        let dir = std::env::temp_dir().join(format!("caruspex-ai-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(key(&dir), None);
        assert_eq!(set_key(&dir, "  sk-ant-abc\n"), Ok(true));
        assert_eq!(key(&dir).as_deref(), Some("sk-ant-abc"));
        // Not a key: the one there stays.
        for wrong in ["hello", "sk-ant-a b", "sk-ant-a\r\nx: y", "sk-ant-ü"] {
            assert_eq!(set_key(&dir, wrong), Ok(false), "{wrong}");
        }
        assert!(key(&dir).is_some());
        assert_eq!(set_key(&dir, ""), Ok(true));
        assert_eq!(set_key(&dir, ""), Ok(true));
        assert_eq!(key(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_key_goes_along_and_a_refusal_is_an_answer() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut got = String::new();
            let mut buffer = [0u8; 4096];
            while !got.ends_with("{\"a\":1}") {
                let n = stream.read(&mut buffer).unwrap();
                assert!(n > 0, "{got}");
                got.push_str(&String::from_utf8_lossy(&buffer[..n]));
            }
            stream
                .write_all(b"HTTP/1.1 401 No\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
                .unwrap();
            got.to_lowercase()
        });
        let answer = post(&url, "sk-ant-abc", "2023-06-01", "some-beta", "{\"a\":1}").unwrap();
        assert_eq!((answer.status, answer.body.as_str()), (401, "{}"));
        let got = server.join().unwrap();
        assert!(got.contains("x-api-key: sk-ant-abc"), "{got}");
        assert!(got.contains("anthropic-beta: some-beta"), "{got}");
    }
}
