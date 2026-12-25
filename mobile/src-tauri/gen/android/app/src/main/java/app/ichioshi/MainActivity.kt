package app.ichioshi

import android.content.pm.ActivityInfo
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.os.Bundle
import android.view.View
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat

class MainActivity : TauriActivity() {
  /** The page is in fullscreen (YouTube's player, for a trailer or an
   *  episode from a YouTube channel). */
  private var fullscreen = false
  /** The orientation asked for before fullscreen, given back after it. */
  private var orientationBefore = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED

  override fun onCreate(savedInstanceState: Bundle?) {
    // Android's media store rows for Ichioshi's files no longer there
    // (deleted in a file manager, or over USB) forgotten, so their names
    // can be made again (else "open failed: EEXIST").
    val ctx = applicationContext
    // (The Ichioshi folder at the top of the storage; Download/Ichioshi
    // too, where it all was until 0.5.96, and stays without All files
    // access.)
    Thread {
      val storage = android.os.Environment.getExternalStorageDirectory()
      val download = android.os.Environment.getExternalStoragePublicDirectory(android.os.Environment.DIRECTORY_DOWNLOADS)
      for (dir in listOf(java.io.File(storage, "Ichioshi"), java.io.File(download, "Ichioshi"))) {
        app.ichioshi.games.SharedStorage.forgetGone(ctx, dir)
      }
    }.start()
    // Light icons on the app's dark bars (no grey scrim behind the
    // navigation buttons).
    enableEdgeToEdge(
      statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
      navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
    )
    window.isNavigationBarContrastEnforced = false
    super.onCreate(savedInstanceState)
    // (The theme's, from last time, until the page says.)
    val look = getSharedPreferences("look", MODE_PRIVATE)
    if (look.contains("bars")) window.setBackgroundDrawable(ColorDrawable(look.getInt("bars", 0)))
    // The page stays clear of the status bar, the navigation bar or
    // buttons, the screen's cutout and the keyboard (whose areas show the
    // window's background, the app's bar colour). In fullscreen the bars
    // are hidden: only the cutout's kept clear, as much on both sides so
    // the picture stays in the middle, with black around it.
    val content = findViewById<View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      if (fullscreen) {
        val cut = insets.getInsets(WindowInsetsCompat.Type.displayCutout())
        val side = maxOf(cut.left, cut.right)
        val end = maxOf(cut.top, cut.bottom)
        view.setPadding(side, end, side, end)
      } else {
        val covered = insets.getInsets(
          WindowInsetsCompat.Type.systemBars() or
            WindowInsetsCompat.Type.displayCutout() or
            WindowInsetsCompat.Type.ime()
        )
        view.setPadding(covered.left, covered.top, covered.right, covered.bottom)
      }
      WindowInsetsCompat.CONSUMED
    }
    if (savedInstanceState == null) LibraryAccess.askIfNeeded(this)
  }

  override fun onResume() {
    super.onResume()
    LibraryAccess.backFromSettings(this)
  }

  /** The theme's bar colour, behind the phone's bars (and kept, for the
   *  next start). */
  fun barsColor(color: Int) {
    window.setBackgroundDrawable(ColorDrawable(color))
    getSharedPreferences("look", MODE_PRIVATE).edit().putInt("bars", color).apply()
  }

  /**
   * The page went in or out of fullscreen. The web view's own fullscreen
   * (wry's) only fills the web view, between the system bars, so here the
   * bars are hidden (a swipe from the edge shows them for a moment), the
   * screen turns sideways as in the app's own player, and black fills
   * what the picture doesn't. Out of it, all as it was.
   */
  fun pageFullscreen(on: Boolean) {
    if (on == fullscreen) return
    fullscreen = on
    val content = findViewById<View>(android.R.id.content)
    val bars = WindowInsetsControllerCompat(window, window.decorView)
    if (on) {
      orientationBefore = requestedOrientation
      requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
      content.setBackgroundColor(Color.BLACK)
      bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
      bars.hide(WindowInsetsCompat.Type.systemBars())
    } else {
      bars.show(WindowInsetsCompat.Type.systemBars())
      content.background = null
      requestedOrientation = orientationBefore
    }
    ViewCompat.requestApplyInsets(content)
  }
}
