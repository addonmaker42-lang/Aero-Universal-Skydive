//! Structured action schema, JSON parsing and validation for Aero.
//!
//! Model output is untrusted: it is parsed into [`ProposedAction`] and must pass
//! [`validate`] before anything is handed to the Android bridge.

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScrollDirection {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NavButton {
    Back,
    Home,
    Recents,
}

/// Consequential action categories that always need explicit user confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SensitiveKind {
    SendMessage,
    Publish,
    Purchase,
    DeleteData,
    AccountChange,
}

fn default_swipe_ms() -> u32 {
    300
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Tap {
        coordinates: Point,
        #[serde(default)]
        reason: String,
    },
    LongPress {
        coordinates: Point,
        #[serde(default)]
        reason: String,
    },
    Swipe {
        from: Point,
        to: Point,
        #[serde(default = "default_swipe_ms")]
        duration_ms: u32,
        #[serde(default)]
        reason: String,
    },
    Scroll {
        direction: ScrollDirection,
        #[serde(default)]
        reason: String,
    },
    TypeText {
        text: String,
        #[serde(default)]
        reason: String,
    },
    Press {
        button: NavButton,
        #[serde(default)]
        reason: String,
    },
    Wait {
        ms: u32,
        #[serde(default)]
        reason: String,
    },
    /// The task is done.
    Finish { summary: String },
    /// The agent needs information from the user.
    AskUser { question: String },
}

/// An action as proposed by a model, plus its self-declared sensitivity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProposedAction {
    #[serde(flatten)]
    pub action: Action,
    #[serde(default)]
    pub sensitive: Option<SensitiveKind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenBounds {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone)]
pub struct ValidationPolicy {
    pub max_text_len: usize,
    pub max_wait_ms: u32,
    pub min_swipe_ms: u32,
    pub max_swipe_ms: u32,
}

impl Default for ValidationPolicy {
    fn default() -> Self {
        Self {
            max_text_len: 500,
            max_wait_ms: 10_000,
            min_swipe_ms: 50,
            max_swipe_ms: 3_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    NeedsConfirmation(SensitiveKind),
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ParseError {
    #[error("no JSON object found in model output")]
    NoJson,
    #[error("invalid action JSON: {0}")]
    Invalid(String),
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ValidationError {
    #[error("coordinates ({x}, {y}) are outside the screen ({width}x{height})")]
    OutOfBounds { x: i32, y: i32, width: u32, height: u32 },
    #[error("text is empty")]
    EmptyText,
    #[error("text is longer than {max} characters")]
    TextTooLong { max: usize },
    #[error("text contains control characters")]
    ControlCharacters,
    #[error("duration {0} ms is outside the allowed range")]
    BadDuration(u32),
    #[error("wait of {0} ms exceeds the limit")]
    WaitTooLong(u32),
    #[error("swipe start and end are identical")]
    ZeroLengthSwipe,
    #[error("{0} must not be empty")]
    EmptyField(&'static str),
}

/// Parse model output into a [`ProposedAction`]. Tolerates markdown code fences
/// and surrounding prose by extracting the outermost `{ ... }` span.
pub fn parse_proposed(raw: &str) -> Result<ProposedAction, ParseError> {
    let start = raw.find('{').ok_or(ParseError::NoJson)?;
    let end = raw.rfind('}').ok_or(ParseError::NoJson)?;
    if end < start {
        return Err(ParseError::NoJson);
    }
    serde_json::from_str(&raw[start..=end]).map_err(|e| ParseError::Invalid(e.to_string()))
}

fn check_point(p: Point, b: ScreenBounds) -> Result<(), ValidationError> {
    if p.x < 0 || p.y < 0 || p.x as u32 >= b.width || p.y as u32 >= b.height {
        return Err(ValidationError::OutOfBounds {
            x: p.x,
            y: p.y,
            width: b.width,
            height: b.height,
        });
    }
    Ok(())
}

/// Validate a proposed action against the current screen and policy.
pub fn validate(
    proposed: &ProposedAction,
    screen: ScreenBounds,
    policy: &ValidationPolicy,
) -> Result<Verdict, ValidationError> {
    match &proposed.action {
        Action::Tap { coordinates, .. } | Action::LongPress { coordinates, .. } => {
            check_point(*coordinates, screen)?
        }
        Action::Swipe { from, to, duration_ms, .. } => {
            check_point(*from, screen)?;
            check_point(*to, screen)?;
            if from == to {
                return Err(ValidationError::ZeroLengthSwipe);
            }
            if *duration_ms < policy.min_swipe_ms || *duration_ms > policy.max_swipe_ms {
                return Err(ValidationError::BadDuration(*duration_ms));
            }
        }
        Action::TypeText { text, .. } => {
            if text.is_empty() {
                return Err(ValidationError::EmptyText);
            }
            if text.chars().count() > policy.max_text_len {
                return Err(ValidationError::TextTooLong { max: policy.max_text_len });
            }
            if text.chars().any(|c| c.is_control() && c != '\n') {
                return Err(ValidationError::ControlCharacters);
            }
        }
        Action::Wait { ms, .. } => {
            if *ms > policy.max_wait_ms {
                return Err(ValidationError::WaitTooLong(*ms));
            }
        }
        Action::Finish { summary } => {
            if summary.trim().is_empty() {
                return Err(ValidationError::EmptyField("summary"));
            }
        }
        Action::AskUser { question } => {
            if question.trim().is_empty() {
                return Err(ValidationError::EmptyField("question"));
            }
        }
        Action::Scroll { .. } | Action::Press { .. } => {}
    }
    Ok(match proposed.sensitive {
        Some(kind) => Verdict::NeedsConfirmation(kind),
        None => Verdict::Allow,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: ScreenBounds = ScreenBounds { width: 1080, height: 2400 };

    fn p(raw: &str) -> ProposedAction {
        parse_proposed(raw).unwrap()
    }

    #[test]
    fn parses_example_schema() {
        let a = p(r#"{"action":"tap","coordinates":{"x":250,"y":500},"reason":"Select the search field"}"#);
        assert_eq!(
            a.action,
            Action::Tap {
                coordinates: Point { x: 250, y: 500 },
                reason: "Select the search field".into()
            }
        );
        assert_eq!(a.sensitive, None);
    }

    #[test]
    fn parses_inside_code_fence_and_prose() {
        let raw = "Sure!\n```json\n{\"action\":\"press\",\"button\":\"home\"}\n```\nDone.";
        assert_eq!(
            p(raw).action,
            Action::Press { button: NavButton::Home, reason: String::new() }
        );
    }

    #[test]
    fn rejects_garbage_and_unknown_actions() {
        assert_eq!(parse_proposed("no json here"), Err(ParseError::NoJson));
        assert!(matches!(
            parse_proposed(r#"{"action":"run_shell","cmd":"rm -rf /"}"#),
            Err(ParseError::Invalid(_))
        ));
    }

    #[test]
    fn swipe_defaults_duration() {
        let a = p(r#"{"action":"swipe","from":{"x":1,"y":2},"to":{"x":1,"y":900}}"#);
        assert!(matches!(a.action, Action::Swipe { duration_ms: 300, .. }));
        assert_eq!(validate(&a, SCREEN, &Default::default()), Ok(Verdict::Allow));
    }

    #[test]
    fn rejects_out_of_bounds() {
        let a = p(r#"{"action":"tap","coordinates":{"x":1080,"y":5}}"#);
        assert!(matches!(
            validate(&a, SCREEN, &Default::default()),
            Err(ValidationError::OutOfBounds { .. })
        ));
        let b = p(r#"{"action":"tap","coordinates":{"x":-1,"y":5}}"#);
        assert!(validate(&b, SCREEN, &Default::default()).is_err());
    }

    #[test]
    fn text_rules() {
        let pol = ValidationPolicy::default();
        assert_eq!(
            validate(&p(r#"{"action":"type_text","text":""}"#), SCREEN, &pol),
            Err(ValidationError::EmptyText)
        );
        assert_eq!(
            validate(&p(r#"{"action":"type_text","text":"a\u0007b"}"#), SCREEN, &pol),
            Err(ValidationError::ControlCharacters)
        );
        let long = format!(r#"{{"action":"type_text","text":"{}"}}"#, "a".repeat(501));
        assert!(matches!(
            validate(&p(&long), SCREEN, &pol),
            Err(ValidationError::TextTooLong { .. })
        ));
        assert_eq!(
            validate(&p(r#"{"action":"type_text","text":"rust tutorials"}"#), SCREEN, &pol),
            Ok(Verdict::Allow)
        );
    }

    #[test]
    fn wait_and_swipe_limits() {
        let pol = ValidationPolicy::default();
        assert_eq!(
            validate(&p(r#"{"action":"wait","ms":60000}"#), SCREEN, &pol),
            Err(ValidationError::WaitTooLong(60000))
        );
        assert_eq!(
            validate(
                &p(r#"{"action":"swipe","from":{"x":5,"y":5},"to":{"x":5,"y":5}}"#),
                SCREEN,
                &pol
            ),
            Err(ValidationError::ZeroLengthSwipe)
        );
        assert_eq!(
            validate(
                &p(r#"{"action":"swipe","from":{"x":5,"y":5},"to":{"x":5,"y":50},"duration_ms":10}"#),
                SCREEN,
                &pol
            ),
            Err(ValidationError::BadDuration(10))
        );
    }

    #[test]
    fn sensitive_requires_confirmation() {
        let a = p(r#"{"action":"tap","coordinates":{"x":10,"y":10},"sensitive":"send_message"}"#);
        assert_eq!(
            validate(&a, SCREEN, &Default::default()),
            Ok(Verdict::NeedsConfirmation(SensitiveKind::SendMessage))
        );
    }
}
