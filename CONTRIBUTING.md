# Contributing

- Rust is the primary language; Kotlin is limited to Android platform glue.
- Run `cd rust && cargo test --workspace --lib` before opening a pull request. CI also cross-compiles for `aarch64-linux-android` and builds the APK.
- Add tests for new behaviour; use `MockProvider` instead of paid API calls.
- Do not claim a feature works unless it is built and tested. Update README status tables honestly.
- Never commit secrets (API keys, tokens, keystores).
