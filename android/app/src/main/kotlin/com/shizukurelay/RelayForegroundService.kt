package com.shizukurelay

// -----------------------------------------------------------------------------
// GLUE FILE 2 of 3: RelayForegroundService (foreground Service shell).
//
// Thin platform glue only. NO business logic.
//   * Persistent notification while connected.
//   * specialUse foreground service type.
//   * START_NOT_STICKY; no auto-restart; no work scheduling.
// The relay (connect, reconnect, protocol, execution) runs in Rust in the same
// process. Start/stop is triggered from Rust via JNI; status text is pushed in.
// -----------------------------------------------------------------------------

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder

class RelayForegroundService : Service() {

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        ensureChannel(this)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val notification = buildNotification(status)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            // SPECIAL_USE only exists from API 34 (UPSIDE_DOWN_CAKE).
            val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE
            } else {
                0
            }
            startForeground(NOTIFICATION_ID, notification, type)
        } else {
            @Suppress("DEPRECATION")
            startForeground(NOTIFICATION_ID, notification)
        }
        // No auto-restart; no redelivery.
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        stopForeground(STOP_FOREGROUND_REMOVE)
        super.onDestroy()
    }

    // Explicitly no auto-restart on task removal.
    override fun onTaskRemoved(rootIntent: Intent?) {}

    private fun buildNotification(text: String): Notification {
        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Notification.Builder(this, CHANNEL_ID)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(this)
        }
        return builder
            .setContentTitle("Shizuku Relay")
            .setContentText(text)
            .setSmallIcon(android.R.drawable.ic_dialog_info)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setCategory(Notification.CATEGORY_SERVICE)
            .build()
    }

    companion object {
        private const val CHANNEL_ID = "shizuku_relay"
        private const val NOTIFICATION_ID = 1

        @Volatile
        private var status: String = "Connected"

        // --- JNI-callable from Rust. Thin; no logic. ---

        @JvmStatic
        fun start(ctx: Context) {
            ensureChannel(ctx)
            val intent = Intent(ctx, RelayForegroundService::class.java)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                ctx.startForegroundService(intent)
            } else {
                @Suppress("DEPRECATION")
                ctx.startService(intent)
            }
        }

        @JvmStatic
        fun stop(ctx: Context) {
            ctx.stopService(Intent(ctx, RelayForegroundService::class.java))
        }

        @JvmStatic
        fun updateStatus(ctx: Context, text: String) {
            status = text
            val nm = ctx.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
            nm.notify(NOTIFICATION_ID, buildStandalone(ctx, text))
        }

        private fun buildStandalone(ctx: Context, text: String): Notification {
            val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                Notification.Builder(ctx, CHANNEL_ID)
            } else {
                @Suppress("DEPRECATION")
                Notification.Builder(ctx)
            }
            return builder
                .setContentTitle("Shizuku Relay")
                .setContentText(text)
                .setSmallIcon(android.R.drawable.ic_dialog_info)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .build()
        }

        fun ensureChannel(ctx: Context) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                val nm = ctx.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
                if (nm.getNotificationChannel(CHANNEL_ID) == null) {
                    val channel = NotificationChannel(
                        CHANNEL_ID,
                        "Shizuku Relay",
                        NotificationManager.IMPORTANCE_LOW,
                    )
                    channel.description = "Relay connection status"
                    nm.createNotificationChannel(channel)
                }
            }
        }
    }
}
