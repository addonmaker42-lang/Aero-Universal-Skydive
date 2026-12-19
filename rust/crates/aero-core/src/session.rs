use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use thiserror::Error;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::state::{AgentState, StateError, StateMachine};

/// Bounded activity log (protects RAM on low-memory devices).
const MAX_HISTORY: usize = 200;

pub type SessionId = Uuid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityEntry {
    pub timestamp_ms: u64,
    pub state: AgentState,
    pub message: String,
}

#[derive(Debug, Error, PartialEq, Eq)]
#[error("session cancelled")]
pub struct Cancelled;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// One isolated agent session: id, task, state, activity log and user controls
/// (pause / resume / stop). Share it between the agent loop and the UI via `Arc`.
pub struct Session {
    id: SessionId,
    task: String,
    machine: Mutex<StateMachine>,
    history: Mutex<VecDeque<ActivityEntry>>,
    cancel: CancellationToken,
    paused: watch::Sender<bool>,
}

impl Session {
    pub fn new(task: impl Into<String>) -> Self {
        let (paused, _rx) = watch::channel(false);
        Self {
            id: Uuid::new_v4(),
            task: task.into(),
            machine: Mutex::new(StateMachine::new()),
            history: Mutex::new(VecDeque::new()),
            cancel: CancellationToken::new(),
            paused,
        }
    }

    pub fn id(&self) -> SessionId {
        self.id
    }

    pub fn task(&self) -> &str {
        &self.task
    }

    pub fn state(&self) -> AgentState {
        lock(&self.machine).current()
    }

    pub fn transition(&self, to: AgentState) -> Result<(), StateError> {
        lock(&self.machine).transition(to)
    }

    /// Mark the session as failed and log why.
    pub fn fail(&self, message: impl Into<String>) {
        lock(&self.machine).fail();
        self.record(message);
    }

    pub fn record(&self, message: impl Into<String>) {
        let entry = ActivityEntry {
            timestamp_ms: now_ms(),
            state: self.state(),
            message: message.into(),
        };
        let mut h = lock(&self.history);
        if h.len() == MAX_HISTORY {
            h.pop_front();
        }
        h.push_back(entry);
    }

    /// The most recent `n` entries, oldest first.
    pub fn recent(&self, n: usize) -> Vec<ActivityEntry> {
        let h = lock(&self.history);
        h.iter().skip(h.len().saturating_sub(n)).cloned().collect()
    }

    pub fn history_len(&self) -> usize {
        lock(&self.history).len()
    }

    // ---- user controls -------------------------------------------------

    pub fn pause(&self) -> Result<(), StateError> {
        lock(&self.machine).pause()?;
        self.record("paused by user");
        self.paused.send_replace(true);
        Ok(())
    }

    pub fn resume(&self) -> Result<(), StateError> {
        lock(&self.machine).resume()?;
        self.record("resumed by user");
        self.paused.send_replace(false);
        Ok(())
    }

    /// Immediate, irreversible stop. Wakes anything waiting on pause or work.
    pub fn stop(&self) {
        self.cancel.cancel();
        lock(&self.machine).stop();
        self.record("stopped by user");
        self.paused.send_replace(false);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    /// Resolves when the session is stopped.
    pub async fn cancelled(&self) {
        self.cancel.cancelled().await
    }

    /// Call between steps: returns once the agent may continue, blocks while
    /// paused, and fails with [`Cancelled`] after `stop()`.
    pub async fn checkpoint(&self) -> Result<(), Cancelled> {
        let mut rx = self.paused.subscribe();
        loop {
            if self.cancel.is_cancelled() {
                return Err(Cancelled);
            }
            if !*rx.borrow_and_update() {
                return Ok(());
            }
            tokio::select! {
                _ = self.cancel.cancelled() => return Err(Cancelled),
                r = rx.changed() => if r.is_err() { return Ok(()) },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn sessions_are_isolated() {
        let a = Session::new("a");
        let b = Session::new("b");
        assert_ne!(a.id(), b.id());
        a.transition(AgentState::Observing).unwrap();
        assert_eq!(b.state(), AgentState::Idle);
        a.record("only a");
        assert_eq!(b.history_len(), 0);
    }

    #[test]
    fn history_is_bounded() {
        let s = Session::new("t");
        for i in 0..(MAX_HISTORY + 50) {
            s.record(format!("e{i}"));
        }
        assert_eq!(s.history_len(), MAX_HISTORY);
        assert_eq!(s.recent(1)[0].message, format!("e{}", MAX_HISTORY + 49));
        assert_eq!(s.recent(3).len(), 3);
    }

    #[tokio::test]
    async fn checkpoint_blocks_while_paused_then_resumes() {
        let s = Arc::new(Session::new("t"));
        s.transition(AgentState::Observing).unwrap();
        s.pause().unwrap();
        let s2 = s.clone();
        let h = tokio::spawn(async move { s2.checkpoint().await });
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(!h.is_finished());
        s.resume().unwrap();
        assert_eq!(h.await.unwrap(), Ok(()));
        assert_eq!(s.state(), AgentState::Observing);
    }

    #[tokio::test]
    async fn stop_unblocks_paused_checkpoint() {
        let s = Arc::new(Session::new("t"));
        s.transition(AgentState::Observing).unwrap();
        s.pause().unwrap();
        let s2 = s.clone();
        let h = tokio::spawn(async move { s2.checkpoint().await });
        tokio::time::sleep(Duration::from_millis(20)).await;
        s.stop();
        assert_eq!(h.await.unwrap(), Err(Cancelled));
        assert_eq!(s.state(), AgentState::Idle);
        assert!(s.is_cancelled());
    }
}
