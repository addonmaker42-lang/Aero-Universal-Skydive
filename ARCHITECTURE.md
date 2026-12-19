# Architecture

Loop: **Observe → Understand → Plan → Validate → Execute → Verify → Repeat.**

```
rust/crates/
  aero-actions    Action schema, parse_proposed(), validate()
  aero-core       AgentState/StateMachine, Session (pause/resume/stop, history)
  aero-providers  Provider trait, RetryPolicy, MockProvider, anthropic/openai/gemini adapters
  aero-agent      run(): the loop; ScreenObserver / ActionExecutor / Confirmer traits
  aero-ffi        JNI wrappers for com.aero.RustBridge (cdylib libaero_ffi.so)
  aero-vision     FrameGate: min-interval throttle + thumbnail diff; fit_within()
```

`android/` holds the Kotlin shell (Gradle, no AndroidX yet).

`ScreenObserver` and `ActionExecutor` are the seams where the Kotlin platform shell (MediaProjection, AccessibilityService) will plug in through JNI in a later milestone. Rust owns planning and validation; Kotlin only performs platform calls.

## Design decisions

- **Bounded memory:** the activity log keeps at most 200 entries; the model sees a recent window only.
- **Cancellation:** `Session::stop()` cancels a `CancellationToken`; model calls, screen capture, confirmation and action execution are all raced against it.
- **Pause:** `Session::pause()` records the pre-pause state; the loop blocks at the next state advance and resumes where it was.
- **Retries:** transient provider errors (timeout, rate limit, transport) retry with backoff; auth and invalid responses do not.
- **Repair:** invalid model output is fed back with the reason, up to `max_repair_attempts` extra calls per step.

## Known risks

- Real adapters must handle differing multimodal/streaming protocols per provider.
- Accessibility actions on some apps (secure windows, banking apps) are blocked by Android by design.
- MediaProjection requires a foreground service and a user prompt each session.
- Android NDK builds are heavy for a phone; CI is the intended build path.
