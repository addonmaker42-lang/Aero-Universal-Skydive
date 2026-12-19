# Building the Rust core in Termux

> Not yet verified on a real Termux install. These steps are the expected path; report problems via an issue.

```sh
pkg update
pkg install rust git
git clone https://github.com/addonmaker42-lang/Aero-Universal-Skydive.git
cd Aero-Universal-Skydive/rust
cargo test --workspace --lib
```

Notes:
- Building the Android library/APK on the phone is not supported (no NDK/Gradle setup). Use the GitHub Actions build described in `BUILD_ANDROID.md`.
- Compiling the first time downloads and builds all dependencies and can take several minutes on a phone with 4 GB RAM. Close other apps, and use `cargo test -j 1` if the build is killed for low memory.
