package app.ichioshi.games

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder

/**
 * While a game runs (in the game screen's own process): a foreground service,
 * its notification "Playing …", so Android keeps that process when you go to
 * another app (the Steam app, to approve a sign-in; a guide) instead of
 * killing it for memory, the game and Steam with it.
 */
class GameService : Service() {
    companion object {
        private const val CHANNEL = "playing"
        private const val ID = 8
        const val EXTRA_TITLE = "title"
        const val EXTRA_TEXT = "text"

        fun start(context: Context, title: String) = say(context, title, null)

        /** Its notification's line changed (none: as while playing). */
        fun say(context: Context, title: String, text: String?) {
            try {
                context.startForegroundService(
                    Intent(context, GameService::class.java).putExtra(EXTRA_TITLE, title).putExtra(EXTRA_TEXT, text),
                )
            } catch (e: Exception) {
                android.util.Log.w("IchioshiGame", "the game's service", e)
            }
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, GameService::class.java))
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // (Started again by Android after its process went: no game now.)
        if (intent == null) {
            stopSelf()
            return START_NOT_STICKY
        }
        val manager = getSystemService(NotificationManager::class.java)
        if (manager.getNotificationChannel(CHANNEL) == null) {
            manager.createNotificationChannel(
                NotificationChannel(CHANNEL, "Playing", NotificationManager.IMPORTANCE_LOW).apply {
                    description = "While a game runs (so it keeps running in the background)"
                    setShowBadge(false)
                },
            )
        }
        val title = intent.getStringExtra(EXTRA_TITLE) ?: "a game"
        val note = Notification.Builder(this, CHANNEL)
            .setSmallIcon(android.R.drawable.ic_media_play)
            .setContentTitle("Playing $title")
            .setContentText(intent.getStringExtra(EXTRA_TEXT) ?: "Ichioshi keeps it running while you're in other apps")
            .setOngoing(true)
            .setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
            .build()
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(ID, note, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
        } else {
            startForeground(ID, note)
        }
        return START_NOT_STICKY
    }
}
