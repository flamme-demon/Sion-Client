package com.sion.client

import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import java.io.File

/**
 * Native initialisations to do before Tauri starts: TLS verification by the
 * system for the Matrix core, Java classes of WebRTC for the voice (see
 * `src-tauri/src/android_natif.rs`).
 */
object SionNatif {
  init {
    System.loadLibrary("app_lib")
  }

  @JvmStatic
  external fun initialiser(context: Context)

  /**
   * Application killed during a call: leaves properly before the process stops.
   */
  @JvmStatic
  external fun quitterVoix()

  @JvmStatic external fun sessionVoix(): Long
  @JvmStatic external fun microCoupe(session: Long): Boolean
  @JvmStatic external fun interruptionVoix(session: Long, interrupted: Boolean)
  @JvmStatic external fun actionCasque(session: Long, action: Int)

  /** Copies a decrypted attachment to the Downloads folder; returns its content URI. */
  @JvmStatic
  fun saveToDownloads(context: Context, path: String, name: String): String {
    val file = File(path)
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) {
      // The shared folder needs a storage permission there: use the app's own.
      val folder = context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS)
      return shareable(context, file.copyTo(File(folder, name), overwrite = true)).toString()
    }
    val resolver = context.contentResolver
    val entry = ContentValues().apply {
      put(MediaStore.MediaColumns.DISPLAY_NAME, name)
      put(MediaStore.MediaColumns.MIME_TYPE, mimeType(name))
      put(MediaStore.MediaColumns.IS_PENDING, 1)
    }
    val uri = checkNotNull(resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, entry))
    try {
      checkNotNull(resolver.openOutputStream(uri)).use { output ->
        file.inputStream().use { it.copyTo(output) }
      }
      entry.clear()
      entry.put(MediaStore.MediaColumns.IS_PENDING, 0)
      resolver.update(uri, entry, null, null)
    } catch (error: Exception) {
      resolver.delete(uri, null, null)
      throw error
    }
    return uri.toString()
  }

  /** Opens a saved download (content URI) or a cached attachment (path) with its default app. */
  @JvmStatic
  fun openFile(context: Context, source: String, name: String) {
    val uri = if (source.startsWith("content://")) Uri.parse(source) else shareable(context, File(source))
    context.startActivity(
      Intent(Intent.ACTION_VIEW)
        .setDataAndType(uri, mimeType(name))
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION)
    )
  }

  private fun shareable(context: Context, file: File): Uri =
    FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", file)

  private fun mimeType(name: String): String =
    MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase())
      ?: "application/octet-stream"
}
