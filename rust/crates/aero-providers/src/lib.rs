//! Provider-independent AI interface, retry/timeout helper and a scripted mock.
//!
//! Adapters: [`anthropic`], [`openai`] (also OpenRouter and other
//! OpenAI-compatible endpoints) and [`gemini`]. They are tested against a local
//! fake HTTP server only; they have not been run against the live APIs.

pub mod anthropic;
pub mod gemini;
mod http;
pub mod openai;
pub mod secret;

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use thiserror::Error;

/// A processed screen frame handed over by the Android bridge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// e.g. "image/jpeg"
    pub mime: String,
    pub data: Vec<u8>,
    pub timestamp_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderRequest {
    /// Trusted agent rules.
    pub system: String,
    /// The user's instruction (the only trusted task source).
    pub user_task: String,
    /// Compact log of earlier steps and feedback.
    pub history: Vec<String>,
    /// Current screen. Its content is untrusted.
    pub frame: Option<Frame>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderResponse {
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Capabilities {
    pub vision: bool,
    pub streaming: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ProviderError {
    #[error("request timed out")]
    Timeout,
    #[error("rate limited")]
    RateLimited,
    #[error("authentication failed")]
    Auth,
    #[error("transport error: {0}")]
    Transport(String),
    #[error("invalid provider response: {0}")]
    InvalidResponse(String),
    #[error("provider does not support images")]
    VisionUnsupported,
}

impl ProviderError {
    pub fn is_retryable(&self) -> bool {
        matches!(self, Self::Timeout | Self::RateLimited | Self::Transport(_))
    }
}

#[async_trait]
pub trait Provider: Send + Sync {
    fn name(&self) -> &str;
    fn capabilities(&self) -> Capabilities;
    async fn complete(&self, req: &ProviderRequest) -> Result<ProviderResponse, ProviderError>;
}

#[derive(Debug, Clone)]
pub struct RetryPolicy {
    pub max_attempts: u32,
    pub timeout: Duration,
    pub backoff: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            timeout: Duration::from_secs(60),
            backoff: Duration::from_millis(500),
        }
    }
}

/// Call a provider with a per-attempt timeout and retries on retryable errors.
pub async fn complete_with_retry(
    provider: &dyn Provider,
    req: &ProviderRequest,
    policy: &RetryPolicy,
) -> Result<ProviderResponse, ProviderError> {
    let attempts = policy.max_attempts.max(1);
    let mut last = ProviderError::Timeout;
    for attempt in 0..attempts {
        let result = match tokio::time::timeout(policy.timeout, provider.complete(req)).await {
            Ok(r) => r,
            Err(_) => Err(ProviderError::Timeout),
        };
        match result {
            Ok(resp) => return Ok(resp),
            Err(e) if e.is_retryable() && attempt + 1 < attempts => {
                last = e;
                if !policy.backoff.is_zero() {
                    tokio::time::sleep(policy.backoff * (attempt + 1)).await;
                }
            }
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

/// Scripted provider for tests; never touches the network.
pub struct MockProvider {
    name: String,
    capabilities: Capabilities,
    script: Mutex<VecDeque<Result<String, ProviderError>>>,
    seen: Mutex<Vec<ProviderRequest>>,
}

impl MockProvider {
    pub fn new(script: Vec<Result<String, ProviderError>>) -> Self {
        Self {
            name: "mock".into(),
            capabilities: Capabilities { vision: true, streaming: false },
            script: Mutex::new(script.into()),
            seen: Mutex::new(Vec::new()),
        }
    }

    /// Convenience: every entry succeeds with the given text.
    pub fn with_replies<S: Into<String>>(replies: impl IntoIterator<Item = S>) -> Self {
        Self::new(replies.into_iter().map(|s| Ok(s.into())).collect())
    }

    pub fn without_vision(mut self) -> Self {
        self.capabilities.vision = false;
        self
    }

    pub fn requests(&self) -> Vec<ProviderRequest> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn call_count(&self) -> usize {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

#[async_trait]
impl Provider for MockProvider {
    fn name(&self) -> &str {
        &self.name
    }

    fn capabilities(&self) -> Capabilities {
        self.capabilities
    }

    async fn complete(&self, req: &ProviderRequest) -> Result<ProviderResponse, ProviderError> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).push(req.clone());
        if req.frame.is_some() && !self.capabilities.vision {
            return Err(ProviderError::VisionUnsupported);
        }
        match self.script.lock().unwrap_or_else(|e| e.into_inner()).pop_front() {
            Some(Ok(text)) => Ok(ProviderResponse { text }),
            Some(Err(e)) => Err(e),
            None => Err(ProviderError::InvalidResponse("mock script exhausted".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req() -> ProviderRequest {
        ProviderRequest {
            system: "s".into(),
            user_task: "t".into(),
            history: vec![],
            frame: None,
        }
    }

    fn fast() -> RetryPolicy {
        RetryPolicy { max_attempts: 3, timeout: Duration::from_secs(1), backoff: Duration::ZERO }
    }

    #[tokio::test]
    async fn retries_transient_errors() {
        let p = MockProvider::new(vec![
            Err(ProviderError::RateLimited),
            Err(ProviderError::Transport("reset".into())),
            Ok("done".into()),
        ]);
        let r = complete_with_retry(&p, &req(), &fast()).await.unwrap();
        assert_eq!(r.text, "done");
        assert_eq!(p.call_count(), 3);
    }

    #[tokio::test]
    async fn does_not_retry_auth_errors() {
        let p = MockProvider::new(vec![Err(ProviderError::Auth), Ok("x".into())]);
        assert_eq!(complete_with_retry(&p, &req(), &fast()).await, Err(ProviderError::Auth));
        assert_eq!(p.call_count(), 1);
    }

    #[tokio::test]
    async fn gives_up_after_max_attempts() {
        let p = MockProvider::new(vec![
            Err(ProviderError::RateLimited),
            Err(ProviderError::RateLimited),
            Err(ProviderError::RateLimited),
            Ok("late".into()),
        ]);
        assert_eq!(
            complete_with_retry(&p, &req(), &fast()).await,
            Err(ProviderError::RateLimited)
        );
        assert_eq!(p.call_count(), 3);
    }

    #[tokio::test]
    async fn vision_capability_is_enforced() {
        let p = MockProvider::with_replies(["x"]).without_vision();
        let mut r = req();
        r.frame = Some(Frame { width: 1, height: 1, mime: "image/jpeg".into(), data: vec![], timestamp_ms: 0 });
        assert_eq!(p.complete(&r).await, Err(ProviderError::VisionUnsupported));
        assert!(!p.capabilities().vision);
    }

    #[tokio::test(start_paused = true)]
    async fn times_out_slow_providers() {
        struct Slow;
        #[async_trait]
        impl Provider for Slow {
            fn name(&self) -> &str { "slow" }
            fn capabilities(&self) -> Capabilities { Capabilities::default() }
            async fn complete(&self, _: &ProviderRequest) -> Result<ProviderResponse, ProviderError> {
                tokio::time::sleep(Duration::from_secs(3600)).await;
                Ok(ProviderResponse { text: String::new() })
            }
        }
        let policy = RetryPolicy { max_attempts: 2, timeout: Duration::from_secs(5), backoff: Duration::ZERO };
        assert_eq!(complete_with_retry(&Slow, &req(), &policy).await, Err(ProviderError::Timeout));
    }
}
