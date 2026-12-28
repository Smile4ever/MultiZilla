package org.itsafeature.MultiZilla

import android.content.Intent
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.view.View
import android.webkit.JavascriptInterface
import android.webkit.MimeTypeMap
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.content.FileProvider
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import java.io.File

class MainActivity : TauriActivity() {
  // Back asks the interface first (App.svelte, mzBack: a menu, the picture viewer, a panel,
  // the conversation), not the WebView's history: that skips entries added without a tap
  override val handleBackNavigation: Boolean = false

  /** What the interface can ask Android itself (window.MzAndroid): only the colour around it. */
  inner class Bridge {
    /** The colour behind the status bar and the navigation bar, and whether it is dark (their
     *  icons are light then). Kept, so that the next start has it from the first moment. */
    @JavascriptInterface
    fun bars(colour: String, dark: Boolean) {
      val c = try {
        Color.parseColor(colour)
      } catch (e: IllegalArgumentException) {
        return // a theme with a colour Android can't read (rgb(), a name): stay as we are
      }
      getPreferences(MODE_PRIVATE).edit().putInt("bars", c).putBoolean("bars_dark", dark).apply()
      runOnUiThread { showBars(c, dark) }
    }
  }

  private fun showBars(colour: Int, dark: Boolean) {
    findViewById<View>(android.R.id.content).setBackgroundColor(colour)
    val icons = WindowCompat.getInsetsController(window, window.decorView)
    icons.isAppearanceLightStatusBars = !dark
    icons.isAppearanceLightNavigationBars = !dark
  }

  override fun onWebViewCreate(webView: WebView) {
    webView.addJavascriptInterface(Bridge(), "MzAndroid")
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        webView.evaluateJavascript("window.mzBack ? window.mzBack() : false") { done ->
          if (done != "true") {
            // nothing left to go back from: what Android does without us (leave the app)
            isEnabled = false
            onBackPressedDispatcher.onBackPressed()
            isEnabled = true
          }
        }
      }
    })
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    // demo mode (made-up chats, no network) for testing: there are no command line arguments
    // here, so `--ez demo true` on `adb shell am start` becomes MZ_DEMO for Rust (lib.rs, demo)
    if (intent?.getBooleanExtra("demo", false) == true) android.system.Os.setenv("MZ_DEMO", "1", true)
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // Android 15 draws apps up to the screen's edges: keep MultiZilla clear of the status bar,
    // the navigation bar and the keyboard (the input line stays above it)
    val content = findViewById<View>(android.R.id.content)
    // no grey veil of Android's own behind the navigation buttons
    if (Build.VERSION.SDK_INT >= 29) window.isNavigationBarContrastEnforced = false
    getPreferences(MODE_PRIVATE).let { if (it.contains("bars")) showBars(it.getInt("bars", 0), it.getBoolean("bars_dark", false)) }
    ViewCompat.setOnApplyWindowInsetsListener(content) { v, insets ->
      val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout() or WindowInsetsCompat.Type.ime())
      v.setPadding(bars.left, bars.top, bars.right, bars.bottom)
      WindowInsetsCompat.CONSUMED
    }
  }

  /** In the background too: messages and notifications keep coming (ConnectionService). Here
   *  and not only at the start: back from Android's permission question, the service posts its
   *  notification again, which Android dropped while notifications weren't allowed yet. */
  override fun onResume() {
    super.onResume()
    ConnectionService.start(this)
  }

  /** Opens one of MultiZilla's own files (the log, the settings, a downloaded photo) in the app
   *  Android has for it, through the FileProvider (res/xml/file_paths.xml). Called from Rust
   *  (lib.rs, open_file); returns what went wrong, or null. */
  fun openFile(path: String): String? = try {
    val file = File(path)
    val uri = FileProvider.getUriForFile(this, "$packageName.fileprovider", file)
    val ext = file.extension.lowercase()
    val mime = when (ext) {
      "log", "txt", "json" -> "text/plain"
      else -> MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext) ?: "*/*"
    }
    val view = Intent(Intent.ACTION_VIEW).setDataAndType(uri, mime).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    startActivity(Intent.createChooser(view, file.name))
    null
  } catch (e: Exception) {
    e.message ?: e.toString()
  }
}
