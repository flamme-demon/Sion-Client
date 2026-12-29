package com.sion.client

import android.content.ComponentName
import android.content.Intent
import android.net.Uri
import android.webkit.JavascriptInterface

/** The Android picker lets the person choose the application and the recipient. */
class PartageBridge(private val activity: MainActivity, private val recu: PartageRecu) {
  /** Next piece of a file received through "Share"; empty at the end. */
  @JavascriptInterface
  fun lireRecu(id: Int): String = recu.lire(id)

  @JavascriptInterface
  fun oublierRecu() = recu.oublier()

  @JavascriptInterface
  fun partagerLien(titre: String, lien: String): Boolean {
    if (Uri.parse(lien).scheme != "https") return false
    return partagerTexte(titre, lien)
  }

  @JavascriptInterface
  fun partagerTexte(titre: String, texte: String): Boolean {
    activity.runOnUiThread {
      val envoi = Intent(Intent.ACTION_SEND).apply {
        type = "text/plain"
        putExtra(Intent.EXTRA_TEXT, texte)
        putExtra(Intent.EXTRA_TITLE, titre)
        putExtra(Intent.EXTRA_SUBJECT, titre)
      }
      // Sion also receives shares: no need to offer itself.
      val choix = Intent.createChooser(envoi, null)
        .putExtra(Intent.EXTRA_EXCLUDE_COMPONENTS, arrayOf(ComponentName(activity, MainActivity::class.java)))
      activity.startActivity(choix)
    }
    return true
  }
}
