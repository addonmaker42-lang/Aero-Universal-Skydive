# Aero

Aero is an Android-first AI computer-use assistant written in Rust. The goal: control an Android phone with natural language by observing the screen, planning, validating, executing and verifying each step, with the user able to pause or stop at any time.

> **Status: early.** A Rust core, provider adapters and a minimal debug APK exist (see `BUILD_ANDROID.md`). The app cannot yet control a phone: no screen capture, accessibility service, voice or overlay. See the tables below.

## What works today

| Area | Crate | State |
|---|---|---|
| Structured action schema, JSON parsing, validation, sensitive-action flag | `aero-actions` | Implemented, unit-tested |
| Agent state machine, sessions, pause/resume/stop, bounded activity log | `aero-core` | Implemented, unit-tested |
| Provider trait, retry + timeout helper, scripted `MockProvider` | `aero-providers` | Implemented, unit-tested |
| Controlled agent loop with confirmation and cancellation | `aero-agent` | Implemented, tested with fakes/mocks |
| Anthropic, OpenAI-compatible (OpenAI/OpenRouter) and Gemini adapters, `Secret` key type | `aero-providers` | Implemented; tested against a local fake HTTP server only, **not** against the live APIs |
| JNI surface (`RustBridge`): version and action validation | `aero-ffi` | Implemented; verified by unit tests and a CI-built APK, not run on a device |
| Minimal Kotlin shell (`android/`) | - | Builds in CI; shows Rust version and validates pasted action JSON |
| Frame throttling, screen-change detection, aspect-fit sizing (raw RGBA in, tiny thumbnail kept) | `aero-vision` | Implemented, unit-tested |

## What does not exist yet

- Live verification of the provider adapters with real API keys; streaming responses
- MediaProjection capture, AccessibilityService actions, overlay, real UI, wiring the agent loop into the app
- Image compression/encoding for provider upload (JPEG will be produced on the Kotlin side or via a later crate), voice engine, Keystore credential storage

Docs: `ARCHITECTURE.md`, `BUILD_ANDROID.md`, `BUILD_TERMUX.md`, `SECURITY.md`, `CONTRIBUTING.md`.

## Build and test

Requires Rust 1.80+.

```sh
cd rust
cargo test --workspace
```

## Safety model (implemented in the core)

- Model output is parsed into a closed set of actions; anything else (e.g. shell commands) is rejected.
- Every action is validated (screen bounds, text limits, durations) before execution.
- Actions flagged sensitive (send, publish, purchase, delete, account change) require explicit user confirmation.
- Screen content is treated as untrusted; the system prompt says so and the user task is passed separately.
- Pause blocks the loop between steps; stop cancels in-flight model and executor calls immediately.
