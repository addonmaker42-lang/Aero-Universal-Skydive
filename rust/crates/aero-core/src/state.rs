use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AgentState {
    Idle,
    Listening,
    Observing,
    Thinking,
    Planning,
    Executing,
    Verifying,
    Paused,
    Completed,
    Error,
}

impl AgentState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "IDLE",
            Self::Listening => "LISTENING",
            Self::Observing => "OBSERVING",
            Self::Thinking => "THINKING",
            Self::Planning => "PLANNING",
            Self::Executing => "EXECUTING",
            Self::Verifying => "VERIFYING",
            Self::Paused => "PAUSED",
            Self::Completed => "COMPLETED",
            Self::Error => "ERROR",
        }
    }

    /// States from which the user may pause the agent.
    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::Listening
                | Self::Observing
                | Self::Thinking
                | Self::Planning
                | Self::Executing
                | Self::Verifying
        )
    }

    pub fn can_transition_to(self, to: AgentState) -> bool {
        use AgentState::*;
        if self == to {
            return false;
        }
        match (self, to) {
            // Stop and failure are reachable from anywhere.
            (_, Idle) | (_, Error) => true,
            // Pause/resume are handled by StateMachine::pause/resume.
            (Paused, _) => false,
            (a, Paused) => a.is_active(),
            (Idle, Listening) | (Idle, Observing) => true,
            (Listening, Observing) => true,
            (Observing, Thinking) => true,
            (Thinking, Planning) => true,
            (Planning, Thinking) | (Planning, Observing) => true,
            (Planning, Executing) | (Planning, Completed) => true,
            (Executing, Verifying) => true,
            (Verifying, Observing) | (Verifying, Completed) => true,
            (Completed, Observing) | (Completed, Listening) => true,
            (Error, Observing) | (Error, Listening) => true,
            _ => false,
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum StateError {
    #[error("invalid transition {from:?} -> {to:?}")]
    InvalidTransition { from: AgentState, to: AgentState },
    #[error("agent is paused")]
    Paused,
    #[error("agent is not paused")]
    NotPaused,
}

#[derive(Debug)]
pub struct StateMachine {
    current: AgentState,
    before_pause: Option<AgentState>,
}

impl Default for StateMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl StateMachine {
    pub fn new() -> Self {
        Self { current: AgentState::Idle, before_pause: None }
    }

    pub fn current(&self) -> AgentState {
        self.current
    }

    pub fn transition(&mut self, to: AgentState) -> Result<(), StateError> {
        use AgentState::*;
        if self.current == Paused && !matches!(to, Idle | Error) {
            return Err(StateError::Paused);
        }
        if !self.current.can_transition_to(to) {
            return Err(StateError::InvalidTransition { from: self.current, to });
        }
        self.current = to;
        self.before_pause = None;
        Ok(())
    }

    pub fn pause(&mut self) -> Result<(), StateError> {
        if !self.current.is_active() {
            return Err(StateError::InvalidTransition {
                from: self.current,
                to: AgentState::Paused,
            });
        }
        self.before_pause = Some(self.current);
        self.current = AgentState::Paused;
        Ok(())
    }

    /// Resume and return the state the agent was in before pausing.
    pub fn resume(&mut self) -> Result<AgentState, StateError> {
        if self.current != AgentState::Paused {
            return Err(StateError::NotPaused);
        }
        let prev = self.before_pause.take().unwrap_or(AgentState::Observing);
        self.current = prev;
        Ok(prev)
    }

    /// User stop: always ends in `Idle`; idempotent.
    pub fn stop(&mut self) {
        self.current = AgentState::Idle;
        self.before_pause = None;
    }

    /// Failure: always ends in `Error`; idempotent.
    pub fn fail(&mut self) {
        self.current = AgentState::Error;
        self.before_pause = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AgentState::*;

    #[test]
    fn happy_path_loop() {
        let mut m = StateMachine::new();
        for s in [Observing, Thinking, Planning, Executing, Verifying, Observing, Thinking, Planning, Completed, Idle] {
            m.transition(s).unwrap();
            assert_eq!(m.current(), s);
        }
    }

    #[test]
    fn rejects_invalid_transitions() {
        let mut m = StateMachine::new();
        assert_eq!(
            m.transition(Executing),
            Err(StateError::InvalidTransition { from: Idle, to: Executing })
        );
        m.transition(Observing).unwrap();
        assert!(m.transition(Observing).is_err());
        assert!(m.transition(Verifying).is_err());
    }

    #[test]
    fn pause_resume_restores_state() {
        let mut m = StateMachine::new();
        m.transition(Observing).unwrap();
        m.transition(Thinking).unwrap();
        m.pause().unwrap();
        assert_eq!(m.current(), Paused);
        assert_eq!(m.transition(Planning), Err(StateError::Paused));
        assert_eq!(m.resume().unwrap(), Thinking);
        m.transition(Planning).unwrap();
    }

    #[test]
    fn cannot_pause_when_idle_or_resume_when_running() {
        let mut m = StateMachine::new();
        assert!(m.pause().is_err());
        m.transition(Observing).unwrap();
        assert_eq!(m.resume(), Err(StateError::NotPaused));
    }

    #[test]
    fn stop_and_fail_work_from_paused() {
        let mut m = StateMachine::new();
        m.transition(Observing).unwrap();
        m.pause().unwrap();
        m.stop();
        assert_eq!(m.current(), Idle);
        m.transition(Observing).unwrap();
        m.fail();
        assert_eq!(m.current(), Error);
        m.transition(Observing).unwrap();
    }
}
