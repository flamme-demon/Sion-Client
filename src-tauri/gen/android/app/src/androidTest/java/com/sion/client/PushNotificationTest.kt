package com.sion.client

import android.app.NotificationManager
import android.content.Context
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test
import org.junit.runner.RunWith

/** Avis synthétiques locaux : aucun message n'est envoyé au serveur ou à
 * un autre membre. L'activité doit être fermée avant le lancement. */
@RunWith(AndroidJUnit4::class)
class PushNotificationTest {
    @Test
    fun unMpNotifieEnModeMentionsMemeAvantLaSynchroDesSalons() {
        assertFalse("Fermer Sion avant ce test en arrière-plan", MainActivity.vivante)
        val contexte = InstrumentationRegistry.getInstrumentation().targetContext
        val prefs = contexte.getSharedPreferences("sion_push", Context.MODE_PRIVATE)
        val salons = contexte.getSharedPreferences("sion_rooms", Context.MODE_PRIVATE)
        val manager = contexte.getSystemService(NotificationManager::class.java)
        val avantMode = prefs.getString("notification_mode", null)
        val avantRepere = prefs.getString("last_push_id", null)
        prefs.edit().putString("notification_mode", "mentions").commit()

        try {
            // Le premier avis reproduit les métadonnées absentes du mobile ;
            // le deuxième vérifie le MP reconnu ; le dernier reste filtré.
            for (mp in listOf(null, "true", "false")) {
                val suffixe = System.nanoTime().toString()
                val salon = "!test-push-local-$suffixe:sion.invalid"
                val id = 3000 + (salon.hashCode() and 0xFFFF)
                val meta = "${salon}_dm"
                try {
                    if (mp != null) salons.edit().putString(meta, mp).commit()
                    val notification = JSONObject()
                        .put("room_id", salon)
                        .put("event_id", "\$test-push-local-$suffixe")
                    val avis = JSONObject()
                        .put("event", "message")
                        .put("id", "test-local-$suffixe")
                        .put("time", System.currentTimeMillis() / 1000)
                        .put("message", JSONObject().put("notification", notification).toString())
                    PushRecus.traiter(contexte, avis.toString())
                    assertEquals("MP=$mp : notification attendue", mp != "false",
                        manager.activeNotifications.any { it.id == id })
                } finally {
                    manager.cancel(id)
                    salons.edit().remove(meta).commit()
                }
            }
        } finally {
            // Un avis de test ne doit pas déplacer le curseur des vrais push.
            prefs.edit().putString("notification_mode", avantMode)
                .putString("last_push_id", avantRepere).commit()
        }
    }
}
