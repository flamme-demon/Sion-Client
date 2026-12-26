package com.sion.client

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import android.util.Base64
import android.webkit.MimeTypeMap
import androidx.core.content.IntentCompat
import java.io.InputStream
import org.json.JSONArray
import org.json.JSONObject

/**
 * Fichiers et texte envoyés à Sion par le menu « Partager » d'une autre
 * application. Rien n'est copié sur le disque : la page demande où les
 * envoyer, puis lit chaque fichier en morceaux base64. Ni les noms ni le
 * contenu ne vont dans le journal.
 */
class PartageRecu(private val activity: Activity) {

  private class Fichier(val uri: Uri, val nom: String, val type: String, val taille: Long)

  private val fichiers = HashMap<Int, Fichier>()
  private var prochain = 0
  private var ouvert: Pair<Int, InputStream>? = null

  /** Décrit le partage pour la page ; `null` si l'intention n'en est pas un ou
   *  ne porte rien de lisible. Interroge l'application d'origine : hors du
   *  fil de l'interface. */
  fun recevoir(intent: Intent): JSONObject? {
    val uris = try {
      when (intent.action) {
        Intent.ACTION_SEND ->
          listOfNotNull(IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java))
        Intent.ACTION_SEND_MULTIPLE ->
          IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java) ?: emptyList()
        else -> return null
      }
    } catch (e: RuntimeException) {
      android.util.Log.w("SionPartage", "partage illisible (${e.javaClass.simpleName})")
      return null
    }
    val texte = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()?.trim()?.take(TEXTE_MAX).orEmpty()
    val liste = JSONArray()
    synchronized(this) {
      oublier()
      for (uri in uris.take(FICHIERS_MAX)) {
        if (!permis(uri)) continue
        val fichier = decrire(uri, intent.type) ?: continue
        val id = prochain++
        fichiers[id] = fichier
        liste.put(JSONObject()
          .put("id", id).put("nom", fichier.nom).put("type", fichier.type).put("taille", fichier.taille))
      }
    }
    android.util.Log.i("SionPartage", "partage reçu : ${liste.length()} fichier(s) sur ${uris.size}, texte=${texte.isNotEmpty()}")
    if (liste.length() == 0 && texte.isEmpty()) return null
    return JSONObject().put("fichiers", liste).put("texte", texte).put("ignores", uris.size - liste.length())
  }

  /** Seulement ce qu'une autre application prête. Un chemin de fichier, ou une
   *  adresse des fournisseurs de Sion, ferait lire à Sion ses propres données
   *  privées pour le compte d'une application malveillante. */
  private fun permis(uri: Uri): Boolean {
    if (uri.scheme != "content") return false
    val autorite = uri.authority?.substringAfterLast('@') ?: return false
    return activity.packageManager.resolveContentProvider(autorite, 0)?.packageName != activity.packageName
  }

  private fun decrire(uri: Uri, typeAnnonce: String?): Fichier? = try {
    val resolveur = activity.contentResolver
    val type = resolveur.getType(uri) ?: typeAnnonce?.takeIf { '*' !in it } ?: "application/octet-stream"
    var nom = ""
    var taille = -1L
    resolveur.query(uri, null, null, null, null)?.use { c ->
      if (c.moveToFirst()) {
        val iNom = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
        val iTaille = c.getColumnIndex(OpenableColumns.SIZE)
        if (iNom >= 0 && !c.isNull(iNom)) nom = c.getString(iNom)
        if (iTaille >= 0 && !c.isNull(iTaille)) taille = c.getLong(iTaille)
      }
    }
    nom = nom.substringAfterLast('/').take(NOM_MAX).ifBlank { "partage" }
    if ('.' !in nom) MimeTypeMap.getSingleton().getExtensionFromMimeType(type)?.let { nom += ".$it" }
    Fichier(uri, nom, type, taille)
  } catch (e: Exception) {
    // Fournisseur absent, autorisation expirée, colonne inattendue.
    android.util.Log.w("SionPartage", "fichier illisible (${e.javaClass.simpleName})")
    null
  }

  /** Morceau suivant du fichier, en base64 ; vide à la fin. Une erreur de
   *  lecture remonte à la page comme une exception. */
  @Synchronized
  fun lire(id: Int): String {
    val flux = ouvert?.takeIf { it.first == id }?.second ?: run {
      fermer()
      val fichier = requireNotNull(fichiers[id]) { "fichier inconnu" }
      val nouveau = requireNotNull(activity.contentResolver.openInputStream(fichier.uri)) { "fichier illisible" }
      ouvert = id to nouveau
      nouveau
    }
    val morceau = ByteArray(MORCEAU)
    var lus = 0
    while (lus < MORCEAU) {
      val n = flux.read(morceau, lus, MORCEAU - lus)
      if (n < 0) break
      lus += n
    }
    if (lus == 0) {
      fermer()
      fichiers.remove(id)
      return ""
    }
    return Base64.encodeToString(morceau, 0, lus, Base64.NO_WRAP)
  }

  @Synchronized
  fun oublier() {
    fermer()
    fichiers.clear()
  }

  private fun fermer() {
    try { ouvert?.second?.close() } catch (_: java.io.IOException) { }
    ouvert = null
  }

  private companion object {
    /** Multiple de 3 : chaque morceau base64 se décode seul. */
    const val MORCEAU = 3 * 512 * 1024
    const val FICHIERS_MAX = 30
    const val TEXTE_MAX = 50_000
    const val NOM_MAX = 200
  }
}
