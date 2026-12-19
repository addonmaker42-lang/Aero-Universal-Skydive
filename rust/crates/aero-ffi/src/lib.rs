//! JNI surface between the Kotlin shell (`com.aero.RustBridge`) and the Rust core.
//!
//! All logic lives in plain Rust functions (unit-tested without a JVM); the
//! `Java_*` functions are thin wrappers that never panic across the FFI boundary.

use aero_actions::{parse_proposed, validate, ScreenBounds, ValidationPolicy, Verdict};
use jni::objects::{JObject, JString};
use jni::sys::{jint, jstring};
use jni::JNIEnv;
use serde_json::json;

pub fn version() -> String {
    format!("aero-ffi {}", env!("CARGO_PKG_VERSION"))
}

fn rejected(error: impl ToString) -> String {
    json!({"status": "rejected", "error": error.to_string()}).to_string()
}

/// Parse and validate a model-proposed action for a screen of `width` x `height`.
///
/// Returns JSON: `{"status":"allow","action":{..}}`,
/// `{"status":"needs_confirmation","kind":"..","action":{..}}` or
/// `{"status":"rejected","error":".."}`. Kotlin must only execute `allow`
/// actions, and `needs_confirmation` actions only after the user agrees.
pub fn validate_action_json(raw: &str, width: i32, height: i32) -> String {
    if width <= 0 || height <= 0 {
        return rejected("invalid screen size");
    }
    let bounds = ScreenBounds { width: width as u32, height: height as u32 };
    let proposed = match parse_proposed(raw) {
        Ok(p) => p,
        Err(e) => return rejected(e),
    };
    match validate(&proposed, bounds, &ValidationPolicy::default()) {
        Err(e) => rejected(e),
        Ok(Verdict::Allow) => json!({"status": "allow", "action": proposed}).to_string(),
        Ok(Verdict::NeedsConfirmation(kind)) => {
            json!({"status": "needs_confirmation", "kind": kind, "action": proposed}).to_string()
        }
    }
}

fn to_jstring(env: &mut JNIEnv<'_>, s: &str) -> jstring {
    env.new_string(s).map(|j| j.into_raw()).unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "system" fn Java_com_aero_RustBridge_nativeVersion<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
) -> jstring {
    to_jstring(&mut env, &version())
}

#[no_mangle]
pub extern "system" fn Java_com_aero_RustBridge_nativeValidateAction<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    action_json: JString<'l>,
    width: jint,
    height: jint,
) -> jstring {
    let raw: Option<String> = env.get_string(&action_json).ok().map(String::from);
    let out = match raw {
        Some(raw) => validate_action_json(&raw, width, height),
        None => rejected("invalid string argument"),
    };
    to_jstring(&mut env, &out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn parse(s: String) -> Value {
        serde_json::from_str(&s).unwrap()
    }

    #[test]
    fn version_is_reported() {
        assert!(version().starts_with("aero-ffi "));
    }

    #[test]
    fn allows_valid_action_and_echoes_it() {
        let v = parse(validate_action_json(
            r#"{"action":"tap","coordinates":{"x":250,"y":500},"reason":"x"}"#,
            1080,
            2400,
        ));
        assert_eq!(v["status"], "allow");
        assert_eq!(v["action"]["action"], "tap");
        assert_eq!(v["action"]["coordinates"]["x"], 250);
    }

    #[test]
    fn flags_sensitive_actions() {
        let v = parse(validate_action_json(
            r#"{"action":"tap","coordinates":{"x":1,"y":1},"sensitive":"purchase"}"#,
            1080,
            2400,
        ));
        assert_eq!(v["status"], "needs_confirmation");
        assert_eq!(v["kind"], "purchase");
    }

    #[test]
    fn rejects_bad_input() {
        for (raw, w, h) in [
            (r#"{"action":"tap","coordinates":{"x":9999,"y":1}}"#, 1080, 2400),
            (r#"{"action":"run_shell","cmd":"ls"}"#, 1080, 2400),
            ("nothing", 1080, 2400),
            (r#"{"action":"press","button":"home"}"#, 0, 2400),
        ] {
            let v = parse(validate_action_json(raw, w, h));
            assert_eq!(v["status"], "rejected", "{raw}");
            assert!(v["error"].as_str().is_some());
        }
    }
}
