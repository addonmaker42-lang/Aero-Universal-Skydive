# Building the Aero APK

You do not need a PC. GitHub builds the APK for you.

## Easiest: download the CI build

1. Open the repository on GitHub, tab **Actions**, workflow **Android APK**.
2. Open the newest green run and download the artifact **aero-debug-apk**.
3. Unzip it and install `app-debug.apk` (allow "install unknown apps" for your browser/file manager when Android asks).

Requirements: an **ARM64** phone running **Android 10 or newer**. The APK contains only the `arm64-v8a` library, so x86 emulators will show "Rust core unavailable".

> Current status: this APK is a technical shell. It shows the Rust core version and lets you paste an action JSON to validate it. It cannot control your phone yet (no screen capture, accessibility service or AI calls in the app). The build has been verified in CI; it has not been tested on a physical device by the maintainer.

## What the workflow does

1. `cargo ndk` compiles `aero-ffi` to `libaero_ffi.so` for `aarch64-linux-android` (API 29) into `android/app/src/main/jniLibs/`.
2. Gradle 8.10.2 (JDK 17, AGP 8.7.3, Kotlin 2.0.21) builds `assembleDebug`.
3. The workflow checks that the APK really contains `libaero_ffi.so`, then uploads it.

You can also start it manually: Actions → Android APK → **Run workflow**.

## Building locally (needs a computer with Android SDK + NDK)

```sh
rustup target add aarch64-linux-android
cargo install cargo-ndk --locked
cd rust
cargo ndk -t arm64-v8a -P 29 -o ../android/app/src/main/jniLibs build --release -p aero-ffi
cd ../android
gradle assembleDebug        # Gradle 8.10+, JDK 17
```

## Troubleshooting

| Symptom | Cause / fix |
|---|---|
| "App not installed" | An older build signed with a different key is installed. Uninstall it first. |
| "Rust core unavailable: ... couldn't find libaero_ffi.so" | Wrong CPU (not ARM64) or the Rust step was skipped. |
| `linker ... not found` in the Rust step | NDK missing; `cargo-ndk` needs `ANDROID_NDK_HOME`. |
| Release APK will not install | Only debug builds are produced; release signing is not set up. |
