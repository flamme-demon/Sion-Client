package com.sion.client

import android.content.ComponentName
import android.content.Intent
import android.net.Uri
import android.webkit.JavascriptInterface

/** Le sélecteur Android laisse l'utilisateur choisir son application et son destinataire. */
class PartageBridge(private val activity: MainActivity, private val recu: PartageRecu) {
  /** Morceau suivant d'un fichier reçu par « Partager » ; vide à la fin. */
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
      // Sion reçoit aussi les partages : inutile de se proposer lui-même.
      val choix = Intent.createChooser(envoi, null)
        .putExtra(Intent.EXTRA_EXCLUDE_COMPONENTS, arrayOf(ComponentName(activity, MainActivity::class.java)))
      activity.startActivity(choix)
    }
    return true
  }
}
