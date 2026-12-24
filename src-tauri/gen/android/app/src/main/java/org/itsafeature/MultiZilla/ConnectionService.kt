package org.itsafeature.MultiZilla

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder

/** Keeps MultiZilla running while it is in the background, as chat apps do: without it Android
 *  stops the app (and the plugin programs with their connections) a few minutes after you
 *  leave it, and no message or notification arrives any more. A foreground service shows one
 *  quiet notification of its own ("connected"); a tap on it opens MultiZilla. Started by
 *  MainActivity; it ends when you swipe MultiZilla away from the recent apps. */
class ConnectionService : Service() {
  companion object {
    private const val CHANNEL = "connection"
    private const val ID = 1

    fun start(context: Context) {
      val intent = Intent(context, ConnectionService::class.java)
      try {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) context.startForegroundService(intent) else context.startService(intent)
      } catch (e: Exception) {
        // Android refused (started from the background, for instance): MultiZilla still runs
        // while it is open
        android.util.Log.w("MultiZilla", "connection service not started: $e")
      }
    }
  }

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    val manager = getSystemService(NotificationManager::class.java)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      val channel = NotificationChannel(CHANNEL, getString(R.string.connection_channel), NotificationManager.IMPORTANCE_MIN)
      channel.setShowBadge(false)
      manager.createNotificationChannel(channel)
    }
    val open = PendingIntent.getActivity(
      this, 0,
      Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
      PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )
    val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) Notification.Builder(this, CHANNEL) else @Suppress("DEPRECATION") Notification.Builder(this)
    val note = builder
      .setSmallIcon(android.R.drawable.stat_notify_chat)
      .setContentTitle(getString(R.string.app_name))
      .setContentText(getString(R.string.connection_text))
      .setContentIntent(open)
      .setOngoing(true)
      .build()
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
      startForeground(ID, note, ServiceInfo.FOREGROUND_SERVICE_TYPE_REMOTE_MESSAGING)
    } else {
      startForeground(ID, note)
    }
    return START_STICKY
  }

  /** MultiZilla swiped away from the recent apps: it really stops. */
  override fun onTaskRemoved(rootIntent: Intent?) {
    stopSelf()
    super.onTaskRemoved(rootIntent)
  }
}
