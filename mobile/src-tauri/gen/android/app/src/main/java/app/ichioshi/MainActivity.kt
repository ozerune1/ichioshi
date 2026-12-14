package app.ichioshi

import android.graphics.Color
import android.os.Bundle
import android.view.View
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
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
    // The page stays clear of the status bar, the navigation bar or
    // buttons, the screen's cutout and the keyboard (whose areas show the
    // window's background, the app's bar colour).
    val content = findViewById<View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val covered = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or
          WindowInsetsCompat.Type.displayCutout() or
          WindowInsetsCompat.Type.ime()
      )
      view.setPadding(covered.left, covered.top, covered.right, covered.bottom)
      WindowInsetsCompat.CONSUMED
    }
    if (savedInstanceState == null) LibraryAccess.askIfNeeded(this)
  }

  override fun onResume() {
    super.onResume()
    LibraryAccess.backFromSettings(this)
  }
}
