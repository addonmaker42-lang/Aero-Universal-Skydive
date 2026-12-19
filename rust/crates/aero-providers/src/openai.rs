//! OpenAI-compatible Chat Completions adapter (`POST {base}/chat/completions`).
//! Also used for OpenRouter and other compatible endpoints.

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::http::{b64, client, non_empty, post_json, user_text};
use crate::secret::Secret;
use crate::{Capabilities, Provider, ProviderError, ProviderRequest, ProviderResponse};

pub const OPENAI_BASE_URL: &str = "https://api.openai.com/v1";
pub const OPENROUTER_BASE_URL: &str = "https://openrouter.ai/api/v1";

pub struct OpenAiCompatProvider {
    client: reqwest::Client,
    name: String,
    key: Secret,
    model: String,
    base_url: String,
    max_tokens: u32,
}

impl OpenAiCompatProvider {
    pub fn openai(key: Secret, model: impl Into<String>) -> Self {
        Self::custom("openai", OPENAI_BASE_URL, key, model)
    }

    pub fn openrouter(key: Secret, model: impl Into<String>) -> Self {
        Self::custom("openrouter", OPENROUTER_BASE_URL, key, model)
    }

    pub fn custom(
        name: impl Into<String>,
        base_url: impl Into<String>,
        key: Secret,
        model: impl Into<String>,
    ) -> Self {
        Self {
            client: client(),
            name: name.into(),
            key,
            model: model.into(),
            base_url: base_url.into().trim_end_matches('/').to_string(),
            max_tokens: 1024,
        }
    }

    pub fn with_max_tokens(mut self, n: u32) -> Self {
        self.max_tokens = n;
        self
    }
}

pub(crate) fn build_body(model: &str, max_tokens: u32, req: &ProviderRequest) -> Value {
    let mut user = vec![json!({"type": "text", "text": user_text(req)})];
    if let Some(f) = &req.frame {
        user.push(json!({
            "type": "image_url",
            "image_url": {"url": format!("data:{};base64,{}", f.mime, b64(f))}
        }));
    }
    json!({
        "model": model,
        "max_tokens": max_tokens,
        "messages": [
            {"role": "system", "content": req.system},
            {"role": "user", "content": user},
        ],
    })
}

pub(crate) fn parse_response(body: &str) -> Result<String, ProviderError> {
    let v: Value = serde_json::from_str(body).map_err(|e| ProviderError::InvalidResponse(e.to_string()))?;
    let text = v["choices"][0]["message"]["content"]
        .as_str()
        .ok_or_else(|| ProviderError::InvalidResponse("missing choices[0].message.content".into()))?;
    non_empty(text.to_string())
}

#[async_trait]
impl Provider for OpenAiCompatProvider {
    fn name(&self) -> &str {
        &self.name
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities { vision: true, streaming: false }
    }

    async fn complete(&self, req: &ProviderRequest) -> Result<ProviderResponse, ProviderError> {
        let url = format!("{}/chat/completions", self.base_url);
        let headers = [("authorization", format!("Bearer {}", self.key.expose()))];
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
    fn body_uses_data_uri_image() {
        let b = build_body("gpt-x", 100, &sample_request());
        assert_eq!(b["messages"][0]["role"], "system");
        assert_eq!(b["messages"][0]["content"], "SYS RULES");
        let img = &b["messages"][1]["content"][1];
        assert_eq!(img["image_url"]["url"], "data:image/jpeg;base64,AQIDBA==");
    }

    #[test]
    fn parses_reply() {
        let ok = r#"{"choices":[{"message":{"content":"hi"}}]}"#;
        assert_eq!(parse_response(ok).unwrap(), "hi");
        assert!(parse_response(r#"{"choices":[]}"#).is_err());
        assert!(parse_response(r#"{"choices":[{"message":{"content":null}}]}"#).is_err());
    }

    #[tokio::test]
    async fn end_to_end_sends_bearer_token() {
        let (base, h) = serve_once(200, r#"{"choices":[{"message":{"content":"ok"}}]}"#).await;
        let p = OpenAiCompatProvider::custom("openrouter", base, Secret::new("or-key"), "m");
        assert_eq!(p.name(), "openrouter");
        assert_eq!(p.complete(&sample_request()).await.unwrap().text, "ok");
        let raw = h.await.unwrap().to_ascii_lowercase();
        assert!(raw.starts_with("post /chat/completions"));
        assert!(raw.contains("authorization: bearer or-key"));
    }

    #[tokio::test]
    async fn maps_auth_error() {
        let (base, _h) = serve_once(401, "{}").await;
        let p = OpenAiCompatProvider::custom("x", base, Secret::new("bad"), "m");
        assert_eq!(p.complete(&sample_request()).await.unwrap_err(), ProviderError::Auth);
    }
}
