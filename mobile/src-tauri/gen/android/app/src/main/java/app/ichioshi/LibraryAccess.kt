package app.ichioshi

import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.net.Uri
import android.os.Environment
import android.provider.Settings
import android.util.Log
import android.widget.Toast

/**
 * The library's folder, Ichioshi at the top of the phone's storage (kept
 * out of the gallery by a .nomedia), can only be made with "All files
 * access", which Android has you give by hand in Settings. Until it's
 * given, the library stays in Download/Ichioshi (the core decides, at
 * start: see phone_storage.rs) and Ichioshi asks at each start; once it's
 * given, the next start moves the library, so Ichioshi offers to restart.
 */
object LibraryAccess {
  private const val TAG = "IchioshiAccess"
  /** Sent to Settings, and not back yet. */
  private var sentToSettings = false

  fun granted(): Boolean = Environment.isExternalStorageManager()

  fun askIfNeeded(activity: Activity) {
    if (granted()) return
    try {
      AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
        .setTitle("Give Ichioshi its own folder")
        .setMessage(
          "Ichioshi keeps your library in an Ichioshi folder of its own, out of your gallery. " +
            "Android only lets it make that folder with \"All files access\".\n\n" +
            "Until you allow it, your library stays in Download/Ichioshi (still out of your gallery)."
        )
        .setPositiveButton("Open Settings") { _, _ -> openSettings(activity) }
        .setNegativeButton("Not now", null)
        .show()
    } catch (e: Exception) {
      Log.w(TAG, "asking for All files access", e)
    }
  }

  private fun openSettings(activity: Activity) {
    val forApp = Intent(
      Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
      Uri.parse("package:" + activity.packageName),
    )
    // (Some phones and TVs have only the list of apps, or neither.)
    for (intent in listOf(forApp, Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))) {
      try {
        activity.startActivity(intent)
        sentToSettings = true
        return
      } catch (e: Exception) {
        Log.w(TAG, "Settings' page for All files access: ${intent.action}", e)
      }
    }
    Toast.makeText(
      activity,
      "This device has no All files access setting: your library stays in Download/Ichioshi",
      Toast.LENGTH_LONG,
    ).show()
  }

  fun backFromSettings(activity: Activity) {
    if (!sentToSettings) return
    sentToSettings = false
    if (!granted()) return
    try {
      AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
        .setTitle("Move your library?")
        .setMessage(
          "Ichioshi moves your library into its own folder when it starts. " +
            "Restart now to move it, or it moves the next time you open Ichioshi. " +
            "Downloads in progress pick up where they were."
        )
        .setPositiveButton("Restart now") { _, _ -> restart(activity) }
        .setNegativeButton("Later", null)
        .show()
    } catch (e: Exception) {
      Log.w(TAG, "offering a restart", e)
    }
  }

  private fun restart(activity: Activity) {
    val start = activity.packageManager.getLaunchIntentForPackage(activity.packageName) ?: return
    start.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)
    activity.startActivity(start)
    Runtime.getRuntime().exit(0)
  }
}
