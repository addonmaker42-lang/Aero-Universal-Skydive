package com.aero

/**
 * JNI bridge to the Rust core (crate `aero-ffi`, library `libaero_ffi.so`).
 * Kotlin only passes data across; parsing and validation happen in Rust.
 */
object RustBridge {
    /** Null when the native library loaded; otherwise the reason it did not. */
    val loadError: String? = try {
        System.loadLibrary("aero_ffi")
        null
    } catch (e: UnsatisfiedLinkError) {
        e.message ?: "native library failed to load"
    }

    val isLoaded: Boolean get() = loadError == null

    fun version(): String =
        if (isLoaded) nativeVersion() else "Rust core unavailable: $loadError"

    /** Returns JSON: status = allow | needs_confirmation | rejected. */
    fun validateAction(actionJson: String, width: Int, height: Int): String =
        if (isLoaded) nativeValidateAction(actionJson, width, height)
        else """{"status":"rejected","error":"native library not loaded"}"""

    private external fun nativeVersion(): String
    private external fun nativeValidateAction(actionJson: String, width: Int, height: Int): String
}
