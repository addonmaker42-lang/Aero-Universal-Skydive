//! Anthropic Messages API adapter (`POST /v1/messages`).

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::http::{b64, client, non_empty, post_json, user_text};
use crate::secret::Secret;
use crate::{Capabilities, Provider, ProviderError, ProviderRequest, ProviderResponse};

pub const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";
const API_VERSION: &str = "2023-06-01";

pub struct AnthropicProvider {
    client: reqwest::Client,
    key: Secret,
    model: String,
    base_url: String,
    max_tokens: u32,
}

impl AnthropicProvider {
    pub fn new(key: Secret, model: impl Into<String>) -> Self {
        Self {
            client: client(),
            key,
            model: model.into(),
            base_url: DEFAULT_BASE_URL.into(),
            max_tokens: 1024,
        }
    }

    pub fn with_base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = url.into().trim_end_matches('/').to_string();
        self
    }

    pub fn with_max_tokens(mut self, n: u32) -> Self {
        self.max_tokens = n;
        self
    }
}

pub(crate) fn build_body(model: &str, max_tokens: u32, req: &ProviderRequest) -> Value {
    let mut content = Vec::new();
    if let Some(f) = &req.frame {
        content.push(json!({
            "type": "image",
            "source": {"type": "base64", "media_type": f.mime, "data": b64(f)}
        }));
    }
    content.push(json!({"type": "text", "text": user_text(req)}));
    json!({
        "model": model,
        "max_tokens": max_tokens,
        "system": req.system,
        "messages": [{"role": "user", "content": content}],
    })
}

pub(crate) fn parse_response(body: &str) -> Result<String, ProviderError> {
    let v: Value = serde_json::from_str(body).map_err(|e| ProviderError::InvalidResponse(e.to_string()))?;
    let blocks = v["content"]
        .as_array()
        .ok_or_else(|| ProviderError::InvalidResponse("missing content array".into()))?;
    let text: String = blocks
        .iter()
        .filter(|b| b["type"] == "text")
        .filter_map(|b| b["text"].as_str())
        .collect::<Vec<_>>()
        .join("");
    non_empty(text)
}

#[async_trait]
impl Provider for AnthropicProvider {
    fn name(&self) -> &str {
        "anthropic"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities { vision: true, streaming: false }
    }

    async fn complete(&self, req: &ProviderRequest) -> Result<ProviderResponse, ProviderError> {
        let url = format!("{}/v1/messages", self.base_url);
        let headers = [
            ("x-api-key", self.key.expose().to_string()),
            ("anthropic-version", API_VERSION.to_string()),
        ];
        let body = build_body(&self.model, self.max_tokens, req);
        let text = post_json(&self.client, &url, &headers, &body).await?;
        Ok(ProviderResponse { text: parse_response(&text)? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::testserver::{sample_request, serve_once};

    #[test]
    fn body_has_system_image_and_untrusted_note() {
        let b = build_body("m", 256, &sample_request());
        assert_eq!(b["system"], "SYS RULES");
        assert_eq!(b["max_tokens"], 256);
        let c = &b["messages"][0]["content"];
        assert_eq!(c[0]["type"], "image");
        assert_eq!(c[0]["source"]["data"], "AQIDBA==");
        assert_eq!(c[0]["source"]["media_type"], "image/jpeg");
        let t = c[1]["text"].as_str().unwrap();
        assert!(t.contains("open settings") && t.contains("step 1: tapped") && t.contains("untrusted"));
    }

    #[test]
    fn parses_text_blocks_and_rejects_empty() {
        let ok = r#"{"content":[{"type":"text","text":"{\"action\":"},{"type":"text","text":"\"finish\"}"}]}"#;
        assert_eq!(parse_response(ok).unwrap(), "{\"action\":\"finish\"}");
        assert!(parse_response(r#"{"content":[]}"#).is_err());
        assert!(parse_response("not json").is_err());
    }

    #[tokio::test]
    async fn end_to_end_against_local_server() {
        let (base, h) = serve_once(200, r#"{"content":[{"type":"text","text":"hello"}]}"#).await;
        let p = AnthropicProvider::new(Secret::new("k-123"), "claude-x").with_base_url(base);
        let r = p.complete(&sample_request()).await.unwrap();
        assert_eq!(r.text, "hello");
        let raw = h.await.unwrap().to_ascii_lowercase();
        assert!(raw.starts_with("post /v1/messages"));
        assert!(raw.contains("x-api-key: k-123"));
        assert!(raw.contains("anthropic-version: 2023-06-01"));
    }

    #[tokio::test]
    async fn maps_http_errors() {
        for (status, want) in [(401u16, ProviderError::Auth), (429, ProviderError::RateLimited)] {
            let (base, _h) = serve_once(status, "{}").await;
            let p = AnthropicProvider::new(Secret::new("k"), "m").with_base_url(base);
            assert_eq!(p.complete(&sample_request()).await.unwrap_err(), want);
        }
        let (base, _h) = serve_once(503, "{}").await;
        let p = AnthropicProvider::new(Secret::new("k"), "m").with_base_url(base);
        let e = p.complete(&sample_request()).await.unwrap_err();
        assert!(e.is_retryable());
    }
}
