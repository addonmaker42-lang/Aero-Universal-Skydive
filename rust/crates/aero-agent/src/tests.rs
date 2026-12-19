use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use super::*;
use aero_providers::{MockProvider, ProviderError};

struct FakeScreen;
#[async_trait]
impl ScreenObserver for FakeScreen {
    async fn observe(&self) -> Result<Observation, String> {
        Ok(Observation {
            frame: Frame { width: 1080, height: 2400, mime: "image/jpeg".into(), data: vec![1, 2, 3], timestamp_ms: 1 },
            bounds: ScreenBounds { width: 1080, height: 2400 },
        })
    }
}

#[derive(Default)]
struct Recorder {
    actions: Mutex<Vec<Action>>,
    fail: AtomicBool,
}
#[async_trait]
impl ActionExecutor for Recorder {
    async fn execute(&self, a: &Action) -> Result<(), String> {
        self.actions.lock().unwrap().push(a.clone());
        if self.fail.load(Ordering::SeqCst) {
            Err("node not found".into())
        } else {
            Ok(())
        }
    }
}
impl Recorder {
    fn taken(&self) -> Vec<Action> {
        self.actions.lock().unwrap().clone()
    }
}

struct Answer(bool);
#[async_trait]
impl Confirmer for Answer {
    async fn confirm(&self, _: &ProposedAction, _: SensitiveKind) -> bool {
        self.0
    }
}

fn cfg() -> AgentConfig {
    AgentConfig {
        retry: RetryPolicy { max_attempts: 2, timeout: Duration::from_secs(1), backoff: Duration::ZERO },
        ..AgentConfig::default()
    }
}

const TAP: &str = r#"{"action":"tap","coordinates":{"x":250,"y":500},"reason":"search field"}"#;
const TYPE: &str = r#"{"action":"type_text","text":"rust tutorials"}"#;
const FINISH: &str = r#"{"action":"finish","summary":"searched"}"#;

#[tokio::test]
async fn completes_multi_step_task() {
    let session = Arc::new(Session::new("search for rust tutorials"));
    let provider = MockProvider::with_replies([TAP, TYPE, FINISH]);
    let exec = Recorder::default();
    let out = run(session.clone(), &provider, &FakeScreen, &exec, &Answer(true), &cfg()).await;
    assert_eq!(out, Outcome::Completed { summary: "searched".into() });
    assert_eq!(exec.taken().len(), 2);
    assert_eq!(session.state(), AgentState::Completed);
    // The user task is passed separately and the screen rules are in the system prompt.
    let first = &provider.requests()[0];
    assert_eq!(first.user_task, "search for rust tutorials");
    assert!(first.system.contains("UNTRUSTED"));
    assert!(first.frame.is_some());
}

#[tokio::test]
async fn invalid_output_is_repaired_not_executed() {
    let session = Arc::new(Session::new("t"));
    let off_screen = r#"{"action":"tap","coordinates":{"x":5000,"y":5}}"#;
    let provider = MockProvider::with_replies([off_screen, "I will now run a shell", TAP, FINISH]);
    let exec = Recorder::default();
    let out = run(session, &provider, &FakeScreen, &exec, &Answer(true), &cfg()).await;
    assert!(matches!(out, Outcome::Completed { .. }));
    assert_eq!(exec.taken().len(), 1);
    // The repair request carried the rejection reason.
    let reqs = provider.requests();
    assert!(reqs[1].history.iter().any(|h| h.contains("rejected")));
}

#[tokio::test]
async fn gives_up_after_repeated_invalid_output() {
    let session = Arc::new(Session::new("t"));
    let provider = MockProvider::with_replies(["nope", "still nope", "nope again"]);
    let exec = Recorder::default();
    let out = run(session.clone(), &provider, &FakeScreen, &exec, &Answer(true), &cfg()).await;
    assert!(matches!(out, Outcome::Failed(_)));
    assert!(exec.taken().is_empty());
    assert_eq!(session.state(), AgentState::Error);
}

#[tokio::test]
async fn sensitive_action_needs_confirmation() {
    let send = r#"{"action":"tap","coordinates":{"x":10,"y":10},"sensitive":"send_message"}"#;

    let session = Arc::new(Session::new("t"));
    let provider = MockProvider::with_replies([send, FINISH]);
    let exec = Recorder::default();
    let out = run(session, &provider, &FakeScreen, &exec, &Answer(false), &cfg()).await;
    assert!(matches!(out, Outcome::Completed { .. }));
    assert!(exec.taken().is_empty(), "declined action must not run");

    let session = Arc::new(Session::new("t"));
    let provider = MockProvider::with_replies([send, FINISH]);
    let exec = Recorder::default();
    run(session, &provider, &FakeScreen, &exec, &Answer(true), &cfg()).await;
    assert_eq!(exec.taken().len(), 1, "confirmed action runs");
}

#[tokio::test]
async fn stop_before_start_cancels_immediately() {
    let session = Arc::new(Session::new("t"));
    session.stop();
    let provider = MockProvider::with_replies([TAP]);
    let exec = Recorder::default();
    let out = run(session, &provider, &FakeScreen, &exec, &Answer(true), &cfg()).await;
    assert_eq!(out, Outcome::Stopped);
    assert_eq!(provider.call_count(), 0);
}

#[tokio::test]
async fn stop_interrupts_a_running_provider_call() {
    struct Hang;
    #[async_trait]
    impl Provider for Hang {
        fn name(&self) -> &str { "hang" }
        fn capabilities(&self) -> aero_providers::Capabilities { Default::default() }
        async fn complete(&self, _: &ProviderRequest) -> Result<aero_providers::ProviderResponse, ProviderError> {
            tokio::time::sleep(Duration::from_secs(3600)).await;
            unreachable!()
        }
    }
    let session = Arc::new(Session::new("t"));
    let s2 = session.clone();
    let mut c = cfg();
    c.retry.timeout = Duration::from_secs(7200);
    let exec = Recorder::default();
    let handle = tokio::spawn(async move {
        run(s2, &Hang, &FakeScreen, &exec, &Answer(true), &c).await
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    session.stop();
    assert_eq!(handle.await.unwrap(), Outcome::Stopped);
}

/// Screen that pauses the session during the first observation, simulating a
/// user pressing "Pause" in the middle of a step.
struct PauseOnFirstObserve {
    session: Arc<Session>,
    done: AtomicBool,
}
#[async_trait]
impl ScreenObserver for PauseOnFirstObserve {
    async fn observe(&self) -> Result<Observation, String> {
        if !self.done.swap(true, Ordering::SeqCst) {
            self.session.pause().map_err(|e| e.to_string())?;
        }
        FakeScreen.observe().await
    }
}

#[tokio::test]
async fn pause_holds_the_loop_until_resume() {
    let session = Arc::new(Session::new("t"));
    let provider = Arc::new(MockProvider::with_replies([TAP, FINISH]));
    let exec = Arc::new(Recorder::default());
    let screen = Arc::new(PauseOnFirstObserve { session: session.clone(), done: AtomicBool::new(false) });
    let (s2, p2, e2, sc2) = (session.clone(), provider.clone(), exec.clone(), screen.clone());
    let handle = tokio::spawn(async move {
        run(s2, &*p2, &*sc2, &*e2, &Answer(true), &cfg()).await
    });
    while session.state() != AgentState::Paused {
        tokio::task::yield_now().await;
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!handle.is_finished(), "loop must wait while paused");
    assert_eq!(provider.call_count(), 0, "no model call while paused");
    session.resume().unwrap();
    assert!(matches!(handle.await.unwrap(), Outcome::Completed { .. }));
    assert_eq!(exec.taken().len(), 1);
}

#[tokio::test]
async fn executor_failure_is_reported_back_to_the_model() {
    let session = Arc::new(Session::new("t"));
    let provider = MockProvider::with_replies([TAP, FINISH]);
    let exec = Recorder::default();
    exec.fail.store(true, Ordering::SeqCst);
    let out = run(session, &provider, &FakeScreen, &exec, &Answer(true), &cfg()).await;
    assert!(matches!(out, Outcome::Completed { .. }));
    let second = &provider.requests()[1];
    assert!(second.history.iter().any(|h| h.contains("node not found")));
}

#[tokio::test]
async fn step_limit_and_ask_user() {
    let session = Arc::new(Session::new("t"));
    let provider = MockProvider::with_replies([TAP, TAP, TAP]);
    let exec = Recorder::default();
    let mut c = cfg();
    c.max_steps = 3;
    assert_eq!(
        run(session, &provider, &FakeScreen, &exec, &Answer(true), &c).await,
        Outcome::StepLimit
    );

    let session = Arc::new(Session::new("t"));
    let provider = MockProvider::with_replies([r#"{"action":"ask_user","question":"Which account?"}"#]);
    let out = run(session.clone(), &provider, &FakeScreen, &Recorder::default(), &Answer(true), &cfg()).await;
    assert_eq!(out, Outcome::NeedsUser { question: "Which account?".into() });
    assert_eq!(session.state(), AgentState::Idle);
}

#[tokio::test]
async fn provider_auth_error_fails_without_retry_storm() {
    let session = Arc::new(Session::new("t"));
    let provider = MockProvider::new(vec![Err(ProviderError::Auth)]);
    let out = run(session, &provider, &FakeScreen, &Recorder::default(), &Answer(true), &cfg()).await;
    assert!(matches!(out, Outcome::Failed(_)));
    assert_eq!(provider.call_count(), 1);
}
