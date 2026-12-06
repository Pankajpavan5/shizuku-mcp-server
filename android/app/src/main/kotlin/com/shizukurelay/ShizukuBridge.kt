package com.shizukurelay

// -----------------------------------------------------------------------------
// GLUE FILE 3 of 3: ShizukuBridge (Shizuku API bridge).
//
// Thin JNI-callable wrapper only. NO business logic; ALL decisions are in Rust.
//   * Availability + permission checks (raw facts).
//   * Permission request passthrough.
//   * Spawn via rikka.shizuku.Shizuku.newProcess and report raw facts.
//
// "Truncated" / timeout-mapping / screenshot policy are decided in Rust; this
// class only reports what happened. `stdoutCap`/`stderrCap` bound memory; we
// store cap+1 bytes then drain, so Rust can detect truncation itself.
//
// Shizuku API + provider pinned: dev.rikka.shizuku 13.1.5.
// -----------------------------------------------------------------------------

import android.content.pm.PackageManager
import android.util.Base64
import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import org.json.JSONObject

object ShizukuBridge {

    // ---- raw facts (no policy) ----

    @JvmStatic
    fun isAvailable(): Boolean = try {
        rikka.shizuku.Shizuku.pingBinder() && !rikka.shizuku.Shizuku.isPreV11()
    } catch (t: Throwable) {
        false
    }

    @JvmStatic
    fun hasPermission(): Boolean = try {
        isAvailable() &&
            rikka.shizuku.Shizuku.checkSelfPermission() == PackageManager.PERMISSION_GRANTED
    } catch (t: Throwable) {
        false
    }

    @JvmStatic
    fun requestPermission(requestCode: Int) {
        try {
            rikka.shizuku.Shizuku.requestPermission(requestCode)
        } catch (t: Throwable) {
            // Raw passthrough; Rust re-checks hasPermission().
        }
    }

    @JvmStatic
    fun shizukuVersion(): Int = try {
        rikka.shizuku.Shizuku.getVersion()
    } catch (t: Throwable) {
        -1
    }

    // ---- execution ----

    /**
     * Spawn `cmd` via Shizuku.newProcess. `env` is a flattened [k,v,k,v,...].
     * `dir` empty -> null. Returns a JSON string of raw facts (no truncation
     * policy applied):
     * {
     *   "started": bool,
     *   "stdout_b64": str,   // up to stdoutCap+1 bytes
     *   "stderr_b64": str,   // up to stderrCap+1 bytes
     *   "exit_code": int,    // -1 if not reaped
     *   "timed_out": bool,
     *   "error": str|null
     * }
     */
    @JvmStatic
    fun execJson(
        cmd: Array<String>,
        env: Array<String>?,
        dir: String,
        timeoutMs: Long,
        stdoutCap: Int,
        stderrCap: Int,
    ): String {
        val result = JSONObject()
        var process: Process? = null
        try {
            val envArr: Array<String>? =
                if (env == null || env.isEmpty()) null else env
            val workDir: String? = if (dir.isEmpty()) null else dir

            val proc: Process = newProcess(cmd, envArr, workDir)
            process = proc

            // Read both streams concurrently to avoid pipe-buffer deadlock.
            val outBytes = AtomicReference<ByteArray>(ByteArray(0))
            val errBytes = AtomicReference<ByteArray>(ByteArray(0))
            val outThread = Thread {
                outBytes.set(readCapped(proc.inputStream, stdoutCap))
            }
            val errThread = Thread {
                errBytes.set(readCapped(proc.errorStream, stderrCap))
            }
            outThread.isDaemon = true
            errThread.isDaemon = true
            outThread.start()
            errThread.start()

            val finished: Boolean = try {
                proc.waitFor(timeoutMs, TimeUnit.MILLISECONDS)
            } catch (t: Throwable) {
                false
            }

            if (!finished) {
                // Timeout: kill process group best-effort.
                try { proc.destroy() } catch (t: Throwable) {}
                try { proc.destroyForcibly() } catch (t: Throwable) {}
                // Closing pipes EOFs readers so they publish before we read holders.
                try { proc.inputStream.close() } catch (t: Throwable) {}
                try { proc.errorStream.close() } catch (t: Throwable) {}
                outThread.join(2000)
                errThread.join(2000)
            }

            outThread.join(2000)
            errThread.join(2000)

            val exitCode: Int = if (finished) {
                try { proc.exitValue() } catch (t: Throwable) { -1 }
            } else {
                -1
            }

            result.put("started", true)
            result.put("stdout_b64", Base64.encodeToString(outBytes.get(), Base64.NO_WRAP))
            result.put("stderr_b64", Base64.encodeToString(errBytes.get(), Base64.NO_WRAP))
            result.put("exit_code", exitCode)
            result.put("timed_out", !finished)
            result.put("error", JSONObject.NULL)
        } catch (t: Throwable) {
            result.put("started", false)
            result.put("stdout_b64", "")
            result.put("stderr_b64", "")
            result.put("exit_code", -1)
            result.put("timed_out", false)
            result.put("error", t.message ?: t.javaClass.simpleName)
        } finally {
            try { process?.destroy() } catch (t: Throwable) {}
        }
        return result.toString()
    }

    /**
     * Shizuku 13.1.5 made `Shizuku.newProcess` private (deprecated in favour of
     * UserService). We keep the single-process model and call it reflectively;
     * this is thin glue, all exec policy stays in Rust.
     */
    @Suppress("PrivateAPI")
    private fun newProcess(
        cmd: Array<String>,
        env: Array<String>?,
        dir: String?,
    ): Process {
        val m = rikka.shizuku.Shizuku::class.java.getDeclaredMethod(
            "newProcess",
            Array<String>::class.java,
            Array<String>::class.java,
            String::class.java,
        )
        m.isAccessible = true
        return m.invoke(null, cmd, env, dir) as Process
    }

    /** Read up to cap+1 bytes, then drain the rest discarding it. */
    private fun readCapped(stream: InputStream, cap: Int): ByteArray {
        val limit = if (cap < 0) 0 else cap + 1
        val out = ByteArrayOutputStream(minOf(limit, 8192))
        val buf = ByteArray(8192)
        var stored = 0
        try {
            while (true) {
                val n = stream.read(buf)
                if (n < 0) break
                if (stored < limit) {
                    val take = minOf(n, limit - stored)
                    out.write(buf, 0, take)
                    stored += take
                }
                // Remaining bytes are read and discarded so the child never
                // blocks on a full pipe; truncation is decided by Rust.
            }
        } catch (t: Throwable) {
            // stream closed on kill; partial output kept
        } finally {
            try { stream.close() } catch (t: Throwable) {}
        }
        return out.toByteArray()
    }
}
