//! The way of the assistant's chat (app/src/assistant/claude.ts) to the
//! server of the publisher, which asks Claude (server/asistan). The program
//! knows no key, and nothing but this one address is asked.
use std::path::{Path, PathBuf};

use serde::Serialize;

const BRAND: &str = include_str!("../../../brand.json");

/// For tests only: a server on this very computer.
const TEST_URL_ENV: &str = "CARUSPEX_ASSISTANT_URL";

/// A whole answer stays far below.
#[cfg(not(target_os = "ios"))]
const ANSWER_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Serialize)]
pub struct Answer {
    pub status: u16,
    pub body: String,
}

/// A trial version kept the user's own key here. Nobody reads it any more, so
/// it must not lie around.
pub fn old_key_path(config_dir: &Path) -> PathBuf {
    config_dir.join("assistant-key.txt")
}

fn on_this_computer(url: &str) -> bool {
    url.starts_with("http://127.0.0.1:")
}

fn address() -> Result<String, String> {
    if let Some(url) = std::env::var(TEST_URL_ENV)
        .ok()
        .filter(|url| on_this_computer(url))
    {
        return Ok(url);
    }
    let brand: serde_json::Value = serde_json::from_str(BRAND).map_err(|e| e.to_string())?;
    let url = brand["assistant"].as_str().unwrap_or_default();
    if url.starts_with("https://") {
        Ok(url.to_string())
    } else {
        Err("no server".into())
    }
}

/// Sends one request. Blocks until the answer is there, for up to two and a
/// half minutes. An error is a missing connection; what the server answers, a
/// refusal too, comes back as an answer.
pub fn ask(body: &str) -> Result<Answer, String> {
    post(&address()?, body)
}

#[cfg(target_os = "ios")]
fn post(_url: &str, _body: &str) -> Result<Answer, String> {
    Err("not available on iOS".into())
}

#[cfg(not(target_os = "ios"))]
fn post(url: &str, body: &str) -> Result<Answer, String> {
    use std::time::Duration;

    let mut response = crate::https::agent()
        .post(url)
        .header("Content-Type", "application/json")
        .config()
        .https_only(!on_this_computer(url))
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(150)))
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
    fn the_brand_names_a_server() {
        assert!(address().unwrap().starts_with("https://"));
    }

    #[test]
    fn a_refusal_is_an_answer() {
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
                .write_all(b"HTTP/1.1 403 No\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
                .unwrap();
        });
        let answer = post(&url, "{\"a\":1}").unwrap();
        assert_eq!((answer.status, answer.body.as_str()), (403, "{}"));
        server.join().unwrap();
    }
}
