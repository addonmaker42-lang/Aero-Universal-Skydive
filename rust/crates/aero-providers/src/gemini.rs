//! Google Gemini adapter (`models/{model}:generateContent`).

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::http::{b64, client, non_empty, post_json, user_text};
use crate::secret::Secret;
use crate::{Capabilities, Provider, ProviderError, ProviderRequest, ProviderResponse};

pub const DEFAULT_BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta";

pub struct GeminiProvider {
    client: reqwest::Client,
    key: Secret,
    model: String,
    base_url: String,
}

impl GeminiProvider {
    pub fn new(key: Secret, model: impl Into<String>) -> Self {
        Self { client: client(), key, model: model.into(), base_url: DEFAULT_BASE_URL.into() }
    }

    pub fn with_base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = url.into().trim_end_matches('/').to_string();
        self
    }
}

pub(crate) fn build_body(req: &ProviderRequest) -> Value {
    let mut parts = vec![json!({"text": user_text(req)})];
    if let Some(f) = &req.frame {
        parts.push(json!({"inline_data": {"mime_type": f.mime, "data": b64(f)}}));
    }
    json!({
        "systemInstruction": {"parts": [{"text": req.system}]},
        "contents": [{"role": "user", "parts": parts}],
    })
}

pub(crate) fn parse_response(body: &str) -> Result<String, ProviderError> {
    let v: Value = serde_json::from_str(body).map_err(|e| ProviderError::InvalidResponse(e.to_string()))?;
    let parts = v["candidates"][0]["content"]["parts"]
        .as_array()
        .ok_or_else(|| ProviderError::InvalidResponse("missing candidates[0].content.parts".into()))?;
    let text: String = parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("");
    non_empty(text)
}

#[async_trait]
impl Provider for GeminiProvider {
    fn name(&self) -> &str {
        "gemini"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities { vision: true, streaming: false }
    }

    async fn complete(&self, req: &ProviderRequest) -> Result<ProviderResponse, ProviderError> {
        let url = format!("{}/models/{}:generateContent", self.base_url, self.model);
        // Key goes in a header, never in the URL, so it cannot leak through logs or errors.
        let headers = [("x-goog-api-key", self.key.expose().to_string())];
        let text = post_json(&self.client, &url, &headers, &build_body(req)).await?;
        Ok(ProviderResponse { text: parse_response(&text)? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::testserver::{sample_request, serve_once};

    #[test]
    fn body_shape() {
        let b = build_body(&sample_request());
        assert_eq!(b["systemInstruction"]["parts"][0]["text"], "SYS RULES");
        assert_eq!(b["contents"][0]["parts"][1]["inline_data"]["data"], "AQIDBA==");
    }

    #[test]
    fn parses_parts() {
        let ok = r#"{"candidates":[{"content":{"parts":[{"text":"a"},{"text":"b"}]}}]}"#;
        assert_eq!(parse_response(ok).unwrap(), "ab");
        assert!(parse_response(r#"{"candidates":[]}"#).is_err());
    }

    #[tokio::test]
    async fn end_to_end_uses_header_key_and_model_path() {
        let (base, h) = serve_once(200, r#"{"candidates":[{"content":{"parts":[{"text":"yo"}]}}]}"#).await;
        let p = GeminiProvider::new(Secret::new("g-key"), "gem-1").with_base_url(base);
        assert_eq!(p.complete(&sample_request()).await.unwrap().text, "yo");
        let raw = h.await.unwrap().to_ascii_lowercase();
        assert!(raw.starts_with("post /models/gem-1:generatecontent "));
        assert!(raw.contains("x-goog-api-key: g-key"));
    }
}
