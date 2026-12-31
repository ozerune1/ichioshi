package app.ichioshi

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.OpenableColumns
import androidx.activity.result.ActivityResult
import androidx.core.content.FileProvider
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import com.google.mlkit.vision.barcode.common.Barcode
import com.google.mlkit.vision.codescanner.GmsBarcodeScannerOptions
import com.google.mlkit.vision.codescanner.GmsBarcodeScanning
import java.io.File

/** A folder for the media store to look at again. */
@InvokeArg
class ScanArgs {
  var path: String = ""
}

/** A store's page to read in a web view (BrowserRead): where, "page",
 *  "download", "save" or "pass", the session there, and how long its check
 *  may take. */
@InvokeArg
class WebReadArgs {
  var url: String = ""
  var mode: String = "page"
  var cookies: Map<String, String> = mapOf()
  var cookieUrls: Array<String> = arrayOf()
  var timeoutSecs: Long = 45
  /** Read for nobody waiting (a price): the phone's is never shown anyway. */
  var quiet: Boolean = false
  /** "save": where the file goes. */
  var saveTo: String = ""
  /** "pass": what passes the page (run until it says "sent"; on each page
   *  it leads to while it says "next"). */
  var script: String = ""
  /** "pass": the only hosts off the site it may send the web view to. */
  var toHosts: Array<String> = arrayOf()
  /** "pass": the site's other names (its pages may send the web view to
   *  them as its own). */
  var siteHosts: Array<String> = arrayOf()
}

/** What to play (from the app's core, through the web UI). */
@InvokeArg
class PlayArgs {
  var url: String = ""
  var title: String = ""
  var name: String = ""
  var start: Double = 0.0
  var alang: String = ""
  var slang: String = ""
  var skipOpenings: Boolean = false
  var skipEndings: Boolean = false
  /** AniSkip's marks (JSON: kind, start, end, and the length each is for). */
  var skips: String = ""
  /** A stream's subtitle files (JSON: path, lang). */
  var subFiles: String = ""
  /** The subtitles' small dialogue made bigger: mpv's style overrides
   *  ("Default.Fontsize=75.6,…"), worked out by the core from the file's
   *  own styles. */
  var subStyles: String = ""
  var hasNext: Boolean = false
  var hasPrev: Boolean = false
  /** The series and episode (for the watch party). */
  var id: Long = 0
  var episode: Int = 0
  /** "member": following a watch party's host, who controls playback. */
  var party: String = ""
  /** Start paused (the party's player is). */
  var paused: Boolean = false
  /** The party's speed (none: the speed you play at). */
  var speed: Double? = null
  /** The app's theme: its key and colors (JSON: PlayerTheme.from). */
  var theme: String = ""
}

/** A store's own sign-in page: its title, where it starts, what's in its
 *  address once signed in, and whose cookies are its session. */
@InvokeArg
class WebSignInArgs {
  var title: String = ""
  var start: String = ""
  var done: String = ""
  var cookieUrls: Array<String> = arrayOf()
  var preload: Map<String, String> = mapOf()
}

/** A series' "Add files…": what it takes, and the folder they go in. */
@InvokeArg
class PickArgs {
  var folder: String = ""
  var mimes: Array<String> = arrayOf()
  var extensions: Array<String> = arrayOf()
}

/** What the watch party wants the player to do. */
@InvokeArg
class ControlArgs {
  var seek: Double? = null
  var paused: Boolean? = null
  var speed: Double? = null
  var close: Boolean = false
  /** What's been said in the party since: shown over the player. */
  var say: String? = null
}

/** What's downloading (from the app's core), for its notification. */
@InvokeArg
class DownloadsArgs {
  var active: Boolean = false
  var text: String = ""
  /** 0–100; -1: not known. */
  var percent: Int = -1
  /** Only uploading (the playlist to Google Drive), nothing downloading. */
  var upload: Boolean = false
}

/** A downloaded update, for the system's installer. */
@InvokeArg
class GameArgs {
  var title: String = ""
  var dir: String = ""
  var exe: String = ""
  var args: String = ""
  var working_dir: String = ""
  var prefix: String = ""
  var locale: String = ""
  // What runs it (empty: automatic; see GameActivity).
  var proton: String = ""
  var driver: String = ""
  var dxvk: String = ""
  var resolution: String = ""
  var fullscreen: Boolean = true
  // Its Steam app (0: not Steam's).
  var steam_app: Int = 0
  // Its saves synced with Steam Cloud, not played (a Steam game's).
  var sync_only: Boolean = false
  // A game's installer, not the game (see GameActivity.EXTRA_INSTALLING).
  var installing: Boolean = false
}

@InvokeArg
class SteamArgs {
  var id: Int = 0
  var app: Int = 0
  var dir: String = ""
}

@InvokeArg
class InstallArgs {
  var path: String = ""
}

/** The page in fullscreen, or out of it. */
@InvokeArg
class FullscreenArgs {
  var on: Boolean = false
}

/** The theme's bar colour ("#rrggbb"). */
@InvokeArg
class BarsColorArgs {
  var color: String = ""
}

/**
 * The phone app's own player (PlayerActivity, libmpv), sending the app to
 * the background (back on its first page), and installing updates.
 */
@TauriPlugin
class PlayerPlugin(private val activity: Activity) : Plugin(activity) {
  /** The system's file picker, for a series' "Add files…"; what's picked
   *  (of the kinds it takes) is copied into its folder. */
  @Command
  fun pickFiles(invoke: Invoke) {
    val args = invoke.parseArgs(PickArgs::class.java)
    val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
      addCategory(Intent.CATEGORY_OPENABLE)
      type = "*/*"
      // (Some file managers call them all octet-stream.)
      putExtra(Intent.EXTRA_MIME_TYPES, args.mimes + "application/octet-stream")
      putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
    }
    startActivityForResult(invoke, intent, "filesPicked")
  }

  @ActivityCallback
  fun filesPicked(invoke: Invoke, result: ActivityResult) {
    val args = invoke.parseArgs(PickArgs::class.java)
    val uris = mutableListOf<Uri>()
    val data = result.data
    if (result.resultCode == Activity.RESULT_OK && data != null) {
      val clip = data.clipData
      if (clip != null) for (i in 0 until clip.itemCount) uris += clip.getItemAt(i).uri
      else data.data?.let { uris += it }
    }
    if (uris.isEmpty()) {
      invoke.resolve(JSObject().apply { put("cancelled", true) })
      return
    }
    // Copied off the main thread (a volume can be big).
    Thread {
      var added = 0
      val failed = JSArray()
      val other = JSArray()
      val folder = File(args.folder)
      folder.mkdirs()
      for (uri in uris) {
        val name = (displayName(uri) ?: uri.lastPathSegment ?: "file")
          .replace(Regex("[/\\\\:*?\"<>|\\u0000-\\u001f]"), "_").trim().ifEmpty { "file" }
        val lower = name.lowercase()
        if (args.extensions.none { lower.endsWith(".$it") }) {
          other.put(name)
          continue
        }
        val to = File(folder, name)
        if (to.exists()) continue
        val part = File(folder, "$name.part")
        try {
          val input = activity.contentResolver.openInputStream(uri) ?: throw java.io.IOException("it can't be opened")
          input.use { i -> part.outputStream().use { o -> i.copyTo(o) } }
          if (!part.renameTo(to)) throw java.io.IOException("it couldn't be put in place")
          added++
        } catch (e: Exception) {
          part.delete()
          failed.put("$name: ${e.message}")
        }
      }
      invoke.resolve(JSObject().apply {
        put("added", added)
        put("failed", failed)
        put("other", other)
      })
    }.start()
  }

  private fun displayName(uri: Uri): String? = try {
    activity.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
      ?.use { c -> if (c.moveToFirst()) c.getString(0) else null }
  } catch (e: Exception) {
    null
  }

  companion object {
    /** The players' plays, waiting for them to say how far they got. */
    private val waiting = java.util.concurrent.ConcurrentHashMap<Long, Invoke>()
    private val plays = java.util.concurrent.atomic.AtomicLong()

    /**
     * Play [token] is done: how far it got, and what next. Straight back to
     * the app's core (not through the activity's result, which waits until
     * the app's own window is back: a player in picture in picture would
     * keep it waiting).
     */
    fun finished(token: Long, result: JSObject) {
      waiting.remove(token)?.resolve(result)
    }
  }

  /** Play an episode: what the player says when it's done. */
  @Command
  fun play(invoke: Invoke) {
    val args = invoke.parseArgs(PlayArgs::class.java)
    val token = plays.incrementAndGet()
    waiting[token] = invoke
    // In a task of its own (its affinity): picture in picture takes the
    // task whole, and back in full it's still there to be focused (Android
    // moving it back into the app's task left it without focus).
    val intent = Intent(activity, PlayerActivity::class.java).apply {
      addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
      putExtra("token", token)
      putExtra("url", args.url)
      putExtra("title", args.title)
      putExtra("name", args.name)
      putExtra("start", args.start)
      putExtra("alang", args.alang)
      putExtra("slang", args.slang)
      putExtra("skipOpenings", args.skipOpenings)
      putExtra("skipEndings", args.skipEndings)
      putExtra("skips", args.skips)
      putExtra("subFiles", args.subFiles)
      putExtra("subStyles", args.subStyles)
      putExtra("hasNext", args.hasNext)
      putExtra("hasPrev", args.hasPrev)
      putExtra("id", args.id)
      putExtra("episode", args.episode)
      putExtra("party", args.party)
      putExtra("paused", args.paused)
      args.speed?.let { putExtra("speed", it) }
      putExtra("theme", args.theme)
    }
    Handler(Looper.getMainLooper()).post {
      // The player in picture in picture, at the end and waiting for the
      // next episode: it plays it there.
      if (PlayerActivity.current?.takeNext(intent) == true) return@post
      // One player at a time: one already open closes (saying how far it got).
      PlayerActivity.current?.replaced()
      try {
        activity.startActivity(intent)
      } catch (e: Exception) {
        waiting.remove(token)
        invoke.reject("The player couldn't start: ${e.message}")
      }
    }
  }

  /**
   * Hand a downloaded APK to the system's installer, which asks first (and,
   * the first time, has you allow Ichioshi to install apps).
   */
  /** Steam on this phone: its sign-in screen; the account and its games. */
  @Command
  fun steamSignIn(invoke: Invoke) {
    startActivityForResult(invoke, Intent(activity, app.ichioshi.games.SteamSignInActivity::class.java), "steamSignedIn")
  }

  @ActivityCallback
  fun steamSignedIn(invoke: Invoke, result: ActivityResult) {
    val data = result.data
    if (result.resultCode != Activity.RESULT_OK || data == null) {
      invoke.resolve(JSObject().apply { put("cancelled", true) })
      return
    }
    val apps = JSArray()
    data.getIntArrayExtra(app.ichioshi.games.SteamSignInActivity.EXTRA_APPS)?.forEach { apps.put(it) }
    invoke.resolve(JSObject().apply {
      put("account", data.getStringExtra(app.ichioshi.games.SteamSignInActivity.EXTRA_ACCOUNT) ?: "")
      put("apps", apps)
    })
  }

  /** A store's page read in a web view (BrowserRead), for the core: its
   *  page, or where a download link really goes. */
  @Command
  fun webRead(invoke: Invoke) {
    val args = invoke.parseArgs(WebReadArgs::class.java)
    Handler(Looper.getMainLooper()).post {
      app.ichioshi.games.BrowserRead(activity, args.url, args.mode, args.cookies, args.timeoutSecs * 1000, args.saveTo, args.script, args.toHosts.toList(), args.siteHosts.toList()) { result ->
        invoke.resolve(JSObject(result.toString()))
      }.start()
    }
  }

  /** A store's own sign-in page (WebSignInActivity): its session back. */
  @Command
  fun webSignIn(invoke: Invoke) {
    val args = invoke.parseArgs(WebSignInArgs::class.java)
    val intent = Intent(activity, app.ichioshi.games.WebSignInActivity::class.java).apply {
      putExtra(app.ichioshi.games.WebSignInActivity.EXTRA_TITLE, args.title)
      putExtra(app.ichioshi.games.WebSignInActivity.EXTRA_START, args.start)
      putExtra(app.ichioshi.games.WebSignInActivity.EXTRA_DONE, args.done)
      putExtra(app.ichioshi.games.WebSignInActivity.EXTRA_COOKIE_URLS, args.cookieUrls)
      putExtra(app.ichioshi.games.WebSignInActivity.EXTRA_PRELOAD, org.json.JSONObject(args.preload).toString())
    }
    startActivityForResult(invoke, intent, "webSignedIn")
  }

  @ActivityCallback
  fun webSignedIn(invoke: Invoke, result: ActivityResult) {
    val data = result.data
    val session = data?.getStringExtra(app.ichioshi.games.WebSignInActivity.EXTRA_SESSION)
    if (result.resultCode != Activity.RESULT_OK || session == null) {
      invoke.resolve(JSObject().apply { put("cancelled", true) })
      return
    }
    invoke.resolve(JSObject().apply { put("session", JSObject(session)) })
  }

  @Command
  fun steamSignOut(invoke: Invoke) {
    app.ichioshi.games.SteamPhone.signOut(activity)
    invoke.resolve()
  }

  /** A Steam game downloaded into a visual novel's folder. */
  @Command
  fun steamDownload(invoke: Invoke) {
    val args = invoke.parseArgs(SteamArgs::class.java)
    app.ichioshi.games.SteamJobs.start(activity, args.id, args.app, args.dir)
    invoke.resolve()
  }

  @Command
  fun steamCancel(invoke: Invoke) {
    val args = invoke.parseArgs(SteamArgs::class.java)
    app.ichioshi.games.SteamJobs.cancel(args.id)
    invoke.resolve()
  }

  /** Your Steam playtimes (asked of Steam, off the main thread). */
  @Command
  fun steamPlaytime(invoke: Invoke) {
    val ctx = activity.applicationContext
    kotlin.concurrent.thread(name = "steam-playtime", isDaemon = true) {
      try {
        invoke.resolve(JSObject(app.ichioshi.games.SteamPhone.playtimes(ctx).toString()))
      } catch (e: Exception) {
        invoke.reject("Couldn't load your Steam playtime: ${e.message}")
      }
    }
  }

  @Command
  fun steamState(invoke: Invoke) {
    invoke.resolve(JSObject(app.ichioshi.games.SteamJobs.state().toString()))
  }

  /** A Windows game: the runtime's own screen runs it. */
  @Command
  fun runGame(invoke: Invoke) {
    val args = invoke.parseArgs(GameArgs::class.java)
    val intent = Intent(activity, app.ichioshi.games.GameActivity::class.java).apply {
      putExtra(app.ichioshi.games.GameActivity.EXTRA_TITLE, args.title)
      putExtra(app.ichioshi.games.GameActivity.EXTRA_DIR, args.dir)
      putExtra(app.ichioshi.games.GameActivity.EXTRA_EXE, args.exe)
      putExtra(app.ichioshi.games.GameActivity.EXTRA_ARGS, args.args)
      putExtra(app.ichioshi.games.GameActivity.EXTRA_WORKING_DIR, args.working_dir)
      // (Its prefix's folder names it: one per game.)
      putExtra(app.ichioshi.games.GameActivity.EXTRA_ID, java.io.File(args.prefix).name)
      putExtra(app.ichioshi.games.GameActivity.EXTRA_LOCALE, args.locale)
      putExtra(app.ichioshi.games.GameActivity.EXTRA_PROTON, args.proton)
      putExtra(app.ichioshi.games.GameActivity.EXTRA_DRIVER, args.driver)
      putExtra(app.ichioshi.games.GameActivity.EXTRA_DXVK, args.dxvk)
      putExtra(app.ichioshi.games.GameActivity.EXTRA_RESOLUTION, args.resolution)
      putExtra(app.ichioshi.games.GameActivity.EXTRA_FULLSCREEN, args.fullscreen)
      putExtra(app.ichioshi.games.GameActivity.EXTRA_STEAM_APP, args.steam_app)
      putExtra(app.ichioshi.games.GameActivity.EXTRA_SYNC_ONLY, args.sync_only)
      putExtra(app.ichioshi.games.GameActivity.EXTRA_INSTALLING, args.installing)
    }
    // Answered when the game's screen closes (the game's saves are synced then).
    startActivityForResult(invoke, intent, "gameClosed")
  }

  @ActivityCallback
  fun gameClosed(invoke: Invoke, result: androidx.activity.result.ActivityResult) {
    // (How long the game ran, in seconds: its time counted.)
    val played = result.data?.getLongExtra(app.ichioshi.games.GameActivity.RESULT_PLAYED, 0L) ?: 0L
    // (Where its Windows' drive C: is: what an installer installed, looked for there.)
    val driveC = result.data?.getStringExtra(app.ichioshi.games.GameActivity.RESULT_DRIVE_C).orEmpty()
    invoke.resolve(JSObject().apply {
      put("played", played)
      put("drive_c", driveC)
    })
  }

  /**
   * A QR code read with the camera, through Google's code scanner (its
   * own screen, from Play services, so the app needs no camera permission):
   * another device's pairing code.
   */
  @Command
  fun scanCode(invoke: Invoke) {
    val options = GmsBarcodeScannerOptions.Builder()
      .setBarcodeFormats(Barcode.FORMAT_QR_CODE)
      .build()
    GmsBarcodeScanning.getClient(activity, options)
      .startScan()
      .addOnSuccessListener { code ->
        invoke.resolve(JSObject().apply { put("code", code.rawValue ?: "") })
      }
      .addOnCanceledListener {
        invoke.resolve(JSObject().apply { put("cancelled", true) })
      }
      .addOnFailureListener { e ->
        invoke.reject("Couldn't scan (type the code in instead): ${e.message}")
      }
  }

  @Command
  fun installApk(invoke: Invoke) {
    val args = invoke.parseArgs(InstallArgs::class.java)
    try {
      val file = java.io.File(args.path)
      val uri = FileProvider.getUriForFile(activity, "${activity.packageName}.fileprovider", file)
      val intent = Intent(Intent.ACTION_VIEW).apply {
        setDataAndType(uri, "application/vnd.android.package-archive")
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
      }
      activity.startActivity(intent)
      invoke.resolve()
    } catch (e: Exception) {
      invoke.reject("Couldn't open the installer: ${e.message}")
    }
  }

  /**
   * A folder looked at again by Android's media store (all under it):
   * after a `.nomedia` is put in it, so the gallery forgets the pictures
   * and videos it showed from there.
   */
  @Command
  fun scanFolder(invoke: Invoke) {
    val args = invoke.parseArgs(ScanArgs::class.java)
    if (args.path.isEmpty()) {
      invoke.reject("no folder")
      return
    }
    android.media.MediaScannerConnection.scanFile(activity.applicationContext, arrayOf(args.path), null) { _, _ -> }
    invoke.resolve()
  }

  /** The player, for the watch party: open, what, where, paused, asked. */
  @Command
  fun partyState(invoke: Invoke) {
    val p = PlayerActivity.current
    invoke.resolve(p?.state() ?: JSObject().apply { put("open", false) })
  }

  /** Do what the watch party says: seek, pause or play, the speed, close; and show what's said in it. */
  @Command
  fun partyControl(invoke: Invoke) {
    val args = invoke.parseArgs(ControlArgs::class.java)
    PlayerActivity.current?.control(args.seek, args.paused, args.speed, args.close, args.say)
    invoke.resolve()
  }

  @Command
  fun toBackground(invoke: Invoke) {
    activity.moveTaskToBack(true)
    invoke.resolve()
  }

  /** The page went in or out of fullscreen (YouTube's player): the whole
   *  screen, sideways, or as it was (see MainActivity.pageFullscreen). */
  @Command
  fun fullscreen(invoke: Invoke) {
    val args = invoke.parseArgs(FullscreenArgs::class.java)
    activity.runOnUiThread { (activity as? MainActivity)?.pageFullscreen(args.on) }
    invoke.resolve()
  }

  /** A theme picked: the colour behind the phone's own bars. */
  @Command
  fun barsColor(invoke: Invoke) {
    val args = invoke.parseArgs(BarsColorArgs::class.java)
    val color = try { android.graphics.Color.parseColor(args.color) } catch (e: IllegalArgumentException) { null }
    if (color != null) activity.runOnUiThread { (activity as? MainActivity)?.barsColor(color) }
    invoke.resolve()
  }

  /**
   * Downloading or not: the downloads' service started (keeping Ichioshi
   * running while you're in other apps), its notification updated, or it
   * stopped. Says whether it's running: Android may refuse to start it
   * while Ichioshi's out of sight, so the core asks again.
   */
  @Command
  fun downloads(invoke: Invoke) {
    val args = invoke.parseArgs(DownloadsArgs::class.java)
    val context = activity.applicationContext
    val service = Intent(context, DownloadService::class.java)
    if (!args.active) {
      if (DownloadService.running) context.stopService(service)
      invoke.resolve(JSObject().apply { put("running", false) })
      return
    }
    if (DownloadService.running) {
      DownloadService.update(context, args.text, args.percent, args.upload)
    } else {
      askToNotify()
      try {
        context.startForegroundService(
          service.putExtra("text", args.text).putExtra("percent", args.percent)
            .putExtra("upload", args.upload)
        )
      } catch (e: Exception) {
        // Out of sight (Android 12 and later): next time Ichioshi's open.
        android.util.Log.i("Ichioshi", "downloads' service not started: ${e.message}")
        invoke.resolve(JSObject().apply { put("running", false) })
        return
      }
    }
    invoke.resolve(JSObject().apply { put("running", true) })
  }

  /** Once: may Ichioshi show notifications (its downloads', in the background)? */
  private fun askToNotify() {
    if (asked) return
    asked = true
    val permission = android.Manifest.permission.POST_NOTIFICATIONS
    if (android.os.Build.VERSION.SDK_INT < 33 ||
      activity.checkSelfPermission(permission) == android.content.pm.PackageManager.PERMISSION_GRANTED
    ) return
    Handler(Looper.getMainLooper()).post { activity.requestPermissions(arrayOf(permission), 41) }
  }

  private var asked = false
}
