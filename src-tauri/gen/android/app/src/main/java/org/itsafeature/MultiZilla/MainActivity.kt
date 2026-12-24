package org.itsafeature.MultiZilla

import android.content.Intent
import android.os.Bundle
import android.view.View
import android.webkit.MimeTypeMap
import androidx.activity.enableEdgeToEdge
import androidx.core.content.FileProvider
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import java.io.File

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // Android 15 draws apps up to the screen's edges: keep MultiZilla clear of the status bar,
    // the navigation bar and the keyboard (the input line stays above it)
    val content = findViewById<View>(android.R.id.content)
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
