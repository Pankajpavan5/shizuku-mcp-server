package com.shizukurelay

// -----------------------------------------------------------------------------
// GLUE FILE 1 of 3: MainActivity (NativeActivity host).
//
// Thin platform glue only. NO business logic.
//   * Loads native library "shizuku_relay".
//   * Exposes context + a runtime permission passthrough to Rust (JNI).
//   * Holds app context for the foreground service shell.
// All decisions (connect, relay, retry, parsing, rendering) live in Rust.
// -----------------------------------------------------------------------------

import android.Manifest
import android.app.NativeActivity
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle

class MainActivity : NativeActivity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        appContext = applicationContext
        // Runtime permission passthrough (platform requirement on API 33+).
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)
                != PackageManager.PERMISSION_GRANTED
            ) {
                requestPermissions(
                    arrayOf(Manifest.permission.POST_NOTIFICATIONS),
                    REQUEST_POST_NOTIFICATIONS,
                )
            }
        }
    }

    override fun onDestroy() {
        super.onDestroy()
    }

    companion object {
        init {
            // Predictable native library name.
            System.loadLibrary("shizuku_relay")
        }

        @Volatile
        @JvmStatic
        var appContext: Context? = null
            private set

        private const val REQUEST_POST_NOTIFICATIONS = 0xA1

        // --- JNI helpers callable from Rust. No logic here. ---

        @JvmStatic
        fun androidId(): String {
            val ctx = appContext ?: return ""
            return try {
                android.provider.Settings.Secure.getString(
                    ctx.contentResolver,
                    android.provider.Settings.Secure.ANDROID_ID,
                ) ?: ""
            } catch (t: Throwable) {
                ""
            }
        }

        @JvmStatic
        fun deviceModel(): String = Build.MODEL ?: ""

        @JvmStatic
        fun androidVersion(): String = Build.VERSION.RELEASE ?: ""

        @JvmStatic
        fun sdkInt(): Int = Build.VERSION.SDK_INT

        @JvmStatic
        fun manufacturer(): String = Build.MANUFACTURER ?: ""

        @JvmStatic
        fun abi(): String = Build.SUPPORTED_ABIS.firstOrNull() ?: ""

        @JvmStatic
        fun uptimeMs(): Long = android.os.SystemClock.elapsedRealtime()

        @JvmStatic
        fun appContextOrNull(): Context? = appContext

        @JvmStatic
        fun requestPostNotificationsPermission() {
            // Posting is best-effort; the foreground service still runs without it.
        }
    }
}
