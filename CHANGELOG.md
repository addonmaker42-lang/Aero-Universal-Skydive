# Changelog

## 0.1.0 (unreleased)
- Rust workspace with `aero-actions`, `aero-core`, `aero-providers`, `aero-agent`.
- `aero-vision`: configurable frame throttle, change detection with keepalive, aspect-fit sizing.
- Provider adapters (Anthropic, OpenAI-compatible incl. OpenRouter, Gemini) built on reqwest + rustls, with a redacting `Secret` type.
- CI job cross-compiling the workspace for `aarch64-linux-android`.
- `aero-ffi` JNI crate and minimal Kotlin/Gradle Android shell; CI builds a debug APK containing `libaero_ffi.so`.
- BUILD_ANDROID, BUILD_TERMUX, SECURITY, CONTRIBUTING docs.
- 62 unit tests (actions, state machine, sessions, providers, agent loop, vision).
- GitHub Actions workflow running build and tests.
