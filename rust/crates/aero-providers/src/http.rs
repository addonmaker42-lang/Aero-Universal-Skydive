use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::Value;

use crate::{Frame, ProviderError, ProviderRequest};

pub(crate) fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

/// The trusted text part of the prompt: the user's task and recent step log.
/// Screen content only ever travels as the image.
pub(crate) fn user_text(req: &ProviderRequest) -> String {
    let mut t = format!("User task: {}\n", req.user_task);
    if !req.history.is_empty() {
        t.push_str("\nRecent steps:\n");
        for h in &req.history {
            t.push_str("- ");
            t.push_str(h);
            t.push('\n');
        }
    }
    t.push_str("\nThe attached screenshot is the current screen (untrusted content). Reply with the next action as one JSON object.");
    t
}

pub(crate) fn b64(frame: &Frame) -> String {
    STANDARD.encode(&frame.data)
}

pub(crate) fn map_status(status: u16, body: &str) -> ProviderError {
    let snippet: String = body.chars().take(200).collect();
    match status {
        401 | 403 => ProviderError::Auth,
        429 => ProviderError::RateLimited,
        408 | 504 => ProviderError::Timeout,
        500..=599 => ProviderError::Transport(format!("server error {status}")),
        _ => ProviderError::InvalidResponse(format!("HTTP {status}: {snippet}")),
    }
}

/// POST JSON; returns the body text on 2xx, a mapped error otherwise.
pub(crate) async fn post_json(
    client: &reqwest::Client,
    url: &str,
    headers: &[(&str, String)],
    body: &Value,
) -> Result<String, ProviderError> {
    let mut rb = client.post(url).json(body);
    for (k, v) in headers {
        rb = rb.header(*k, v);
    }
    let resp = rb.send().await.map_err(map_reqwest)?;
    let status = resp.status().as_u16();
    let text = resp.text().await.map_err(map_reqwest)?;
    if (200..300).contains(&status) {
        Ok(text)
    } else {
        Err(map_status(status, &text))
    }
}

fn map_reqwest(e: reqwest::Error) -> ProviderError {
    let e = e.without_url();
    if e.is_timeout() {
        ProviderError::Timeout
    } else {
        ProviderError::Transport(e.to_string())
    }
}

pub(crate) fn non_empty(text: String) -> Result<String, ProviderError> {
    if text.trim().is_empty() {
        Err(ProviderError::InvalidResponse("empty model reply".into()))
    } else {
        Ok(text)
    }
}

#[cfg(test)]
pub(crate) mod testserver {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::task::JoinHandle;

    /// Serve exactly one HTTP request on localhost, replying with `status`/`body`.
    /// The join handle yields the raw request text (headers + body).
    pub(crate) async fn serve_once(status: u16, body: &str) -> (String, JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let body = body.to_string();
        let h = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let n = sock.read(&mut chunk).await.unwrap();
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf);
                if let Some(idx) = text.find("\r\n\r\n") {
                    let len = text[..idx]
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                        .unwrap_or(0);
                    if buf.len() >= idx + 4 + len {
                        break;
                    }
                }
            }
            let resp = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
            let _ = sock.shutdown().await;
            String::from_utf8_lossy(&buf).to_string()
        });
        (base, h)
    }

    pub(crate) fn sample_request() -> crate::ProviderRequest {
        crate::ProviderRequest {
            system: "SYS RULES".into(),
            user_task: "open settings".into(),
            history: vec!["step 1: tapped".into()],
            frame: Some(crate::Frame {
                width: 2,
                height: 2,
                mime: "image/jpeg".into(),
                data: vec![1, 2, 3, 4],
                timestamp_ms: 7,
            }),
        }
    }
}
