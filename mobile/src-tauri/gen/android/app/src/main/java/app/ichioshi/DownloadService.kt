package app.ichioshi

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager

/**
 * Keeps Ichioshi running while it downloads (or uploads the playlist to
 * Google Drive) with you in other apps (Android
 * freezes an app that's out of sight within seconds, unless it has a
 * foreground service, which shows a notification). Started and updated by
 * the app's core (through [PlayerPlugin.downloads]) while anything's
 * downloading; stopped once nothing is. Swiping Ichioshi away closes it,
 * downloads and all, as quitting does on a computer.
 */
class DownloadService : Service() {
  companion object {
    private const val CHANNEL = "downloads"
    private const val ID = 7

    /** Running (its notification showing). */
    @Volatile var running = false

    /**
     * Its notification: what's downloading, and how far along (0–100; -1:
     * not known); [upload]: only uploading.
     */
    fun notification(context: Context, text: String, percent: Int, upload: Boolean): Notification {
      val manager = context.getSystemService(NotificationManager::class.java)
      if (manager.getNotificationChannel(CHANNEL) == null) {
        manager.createNotificationChannel(
          NotificationChannel(CHANNEL, "Downloads", NotificationManager.IMPORTANCE_LOW).apply {
            description = "While Ichioshi downloads in the background"
            setShowBadge(false)
          }
        )
      }
      val open = PendingIntent.getActivity(
        context,
        0,
        Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
      )
      return Notification.Builder(context, CHANNEL)
        .setSmallIcon(if (upload) android.R.drawable.stat_sys_upload else android.R.drawable.stat_sys_download)
        .setContentTitle(if (upload) "Uploading" else "Downloading")
        .setContentText(if (percent >= 0) "$text · $percent%" else text)
        .setProgress(100, percent.coerceIn(0, 100), percent < 0)
        .setContentIntent(open)
        .setOngoing(true)
        .setOnlyAlertOnce(true)
        .setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
        .build()
    }

    /** Its notification, saying how it's going now. */
    fun update(context: Context, text: String, percent: Int, upload: Boolean) {
      context.getSystemService(NotificationManager::class.java)
        .notify(ID, notification(context, text, percent, upload))
    }
  }

  private var wake: PowerManager.WakeLock? = null
  private var wifi: WifiManager.WifiLock? = null

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    // Started again by Android after Ichioshi was closed or killed (not by
    // the app, whose downloads went with it): nothing to keep running.
    if (intent == null) {
      stopSelf()
      return START_NOT_STICKY
    }
    val text = intent.getStringExtra("text") ?: "Downloading"
    val percent = intent.getIntExtra("percent", -1)
    val upload = intent.getBooleanExtra("upload", false)
    startForeground(ID, notification(this, text, percent, upload), ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
    running = true
    // The phone's CPU and Wi-Fi kept awake while it downloads (the screen
    // may go off).
    if (wake == null) {
      wake = getSystemService(PowerManager::class.java)
        .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "ichioshi:downloads")
        .apply {
          setReferenceCounted(false)
          acquire()
        }
    }
    if (wifi == null) {
      @Suppress("DEPRECATION")
      wifi = applicationContext.getSystemService(WifiManager::class.java)
        .createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "ichioshi:downloads")
        .apply {
          setReferenceCounted(false)
          acquire()
        }
    }
    // Not restarted by Android if it's killed: the app starts it again.
    return START_NOT_STICKY
  }

  /**
   * Ichioshi swiped away from the recent apps (its own task, not the
   * player's): it's closed, and its downloads stop with it.
   */
  override fun onTaskRemoved(rootIntent: Intent?) {
    if (rootIntent?.component?.className == MainActivity::class.java.name) {
      stopForeground(STOP_FOREGROUND_REMOVE)
      stopSelf()
      // Once Android has it stopped (else it starts it again, as after a
      // crash).
      Handler(Looper.getMainLooper()).postDelayed(
        { android.os.Process.killProcess(android.os.Process.myPid()) },
        500
      )
    }
  }

  /** Android's daily time for background downloads is up (Android 15 and later). */
  override fun onTimeout(startId: Int, fgsType: Int) {
    stopSelf()
  }

  override fun onDestroy() {
    running = false
    wake?.release()
    wake = null
    wifi?.release()
    wifi = null
    super.onDestroy()
  }
}
