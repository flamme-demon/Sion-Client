package com.sion.client

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Bundle
import androidx.core.app.NotificationCompat
import org.json.JSONObject

/**
 * Message notices received from ntfy, by the continuous listening
 * (`NtfyListenerService`) and by the periodic check (`PushPollWorker`).
 *
 * A notice is handled once, and the last one seen serves both to resume after a
 * cut (`since=`).
 */
object PushRecus {
    const val CANAL = "sion_push_messages"
    private const val TAG = "SionPush"
    private const val PREFS = "sion_push"
    private const val DERNIER = "last_push_id"
    private const val COMPTE = "sion_compte"
    private const val ATTENTE = "attente_validation"
    private const val PREMIER_ID = 3000

    /**
     * Beyond this, a notice caught up after a long cut is no longer current:
     * recorded as seen, without notifying.
     */
    private const val AVIS_PERIME_S = 3600L

    private val vus = LinkedHashSet<String>()

    /** The topic without its secret, for the logs. */
    fun masque(url: String): String = url.replace(Regex("(sion_[0-9a-z]{4})[0-9a-z]+"), "$1…")

    /**
     * Resume mark for ntfy (`since=`): the last handled notice, or the time the
     * listening started.
     */
    fun dernier(context: Context): String? =
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(DERNIER, null)

    /**
     * New topic: nothing of the old one applies. Starts one minute before now
     * (the pusher is declared just before the listening, so a notice arriving
     * in between is caught up).
     */
    fun repartir(context: Context) {
        synchronized(this) { vus.clear() }
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
            .putString(DERNIER, (System.currentTimeMillis() / 1000 - 60).toString())
            .apply()
    }

    /** Signed out: no topic and no mark any more. */
    fun oublier(context: Context) {
        synchronized(this) { vus.clear() }
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().remove(DERNIER).remove(ATTENTE).apply()
    }

    /**
     * An account waiting for approval is in no room: its first notice comes
     * from the administrator who approved it. The notice carries no text, this
     * mark does.
     */
    fun attendreValidation(context: Context, attente: Boolean) {
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putBoolean(ATTENTE, attente).apply()
    }

    private fun finAttente(context: Context): Boolean {
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        if (!prefs.getBoolean(ATTENTE, false)) return false
        prefs.edit().putBoolean(ATTENTE, false).apply()
        return true
    }

    @Synchronized
    private fun premiereFois(context: Context, id: String): Boolean {
        if (id.isEmpty()) return true
        if (!vus.add(id)) return false
        while (vus.size > 256) vus.remove(vus.first())
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putString(DERNIER, id).apply()
        return true
    }

    /** A JSON line of ntfy (SSE event or line of the periodic check). */
    fun traiter(context: Context, json: String) {
        val avis = try { JSONObject(json) } catch (_: Exception) { return }
        if (avis.optString("event") != "message") return
        if (!premiereFois(context, avis.optString("id"))) return

        val notification = try {
            JSONObject(avis.optString("message")).optJSONObject("notification")
        } catch (_: Exception) { null } ?: return
        val salon = notification.optString("room_id")
        val evenement = notification.optString("event_id")
        val nonLus = notification.optJSONObject("counts")?.optInt("unread", -1) ?: -1

        // Without an event, the server only updates the counter (messages read
        // on another device). All read: clear.
        if (salon.isEmpty() || evenement.isEmpty()) {
            android.util.Log.i(TAG, "avis de compteur : non lus=$nonLus")
            if (nonLus == 0) effacer(context)
            return
        }

        // Live interface: it notifies by itself, with the decrypted text; no
        // duplicate.
        val vivante = MainActivity.vivante || auPremierPlan(context)
        val temps = avis.optLong("time", 0)
        val age = if (temps > 0) System.currentTimeMillis() / 1000 - temps else 0
        android.util.Log.i(TAG, "avis : salon=$salon événement=$evenement vivante=$vivante âge=${age}s")
        if (vivante || age > AVIS_PERIME_S) return

        val mode = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .getString("notification_mode", "all") ?: "all"
        val mp = context.getSharedPreferences("sion_rooms", Context.MODE_PRIVATE)
            .getString("${salon}_dm", null)
        // Encrypted, the notice does not say whether it mentions us: outside
        // "all", only direct messages go through. Without metadata (first sync
        // still running), do not lose a direct message or a poke: only a room
        // known not to be direct is filtered.
        if (!doitNotifier(mode, mp)) {
            android.util.Log.i(TAG, "avis filtré : événement=$evenement mode=$mode mp=$mp")
            return
        }

        afficher(context, salon, evenement)
    }

    internal fun doitNotifier(mode: String, mp: String?): Boolean = mode == "all" || mp != "false"

    private fun auPremierPlan(context: Context): Boolean {
        val am = context.getSystemService(Context.ACTIVITY_SERVICE) as android.app.ActivityManager
        return am.runningAppProcesses?.any {
            it.processName == context.packageName &&
                it.importance == android.app.ActivityManager.RunningAppProcessInfo.IMPORTANCE_FOREGROUND
        } ?: false
    }

    private fun idNotification(salon: String) = PREMIER_ID + (salon.hashCode() and 0xFFFF)

    private fun afficher(context: Context, salon: String, evenement: String) {
        creerCanal(context)
        val manager = context.getSystemService(NotificationManager::class.java)
        val id = idNotification(salon)

        // Counted on the notification still displayed: once dismissed, it
        // starts again at one. (`counts.unread` of the server is the total of
        // ALL rooms.)
        val deja = manager.activeNotifications.firstOrNull { it.id == id }
            ?.notification?.extras?.getInt(COMPTE, 0) ?: 0
        val compte = deja + 1

        // One intent per room (request code = id): with a shared code, tapping
        // a notification opened the room of the LAST one.
        val ouvrir = PendingIntent.getActivity(
            context, id,
            Intent(context, MainActivity::class.java).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
                putExtra("open_room_id", salon)
                putExtra("open_event_id", evenement)
            },
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        val valide = finAttente(context)
        val nom = context.getSharedPreferences("sion_rooms", Context.MODE_PRIVATE).getString(salon, null)
        val notification = NotificationCompat.Builder(context, CANAL)
            .setContentTitle(if (valide) context.getString(R.string.compte_valide_titre) else nom ?: "Sion")
            .setContentText(when {
                valide -> context.getString(R.string.compte_valide_texte)
                compte > 1 -> context.resources.getQuantityString(R.plurals.nouveaux_messages, compte, compte)
                else -> context.getString(R.string.nouveau_message)
            })
            .setSmallIcon(R.drawable.ic_voice_notification)
            .setContentIntent(ouvrir)
            .setAutoCancel(true)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setNumber(compte)
            .addExtras(Bundle().apply { putInt(COMPTE, compte) })
            .build()
        manager.notify(id, notification)
        android.util.Log.i(TAG, "notification affichée : salon=$salon événement=$evenement")
    }

    /** Removes the message notifications posted here. */
    fun effacer(context: Context) {
        val manager = context.getSystemService(NotificationManager::class.java)
        for (n in manager.activeNotifications) {
            if (n.notification.extras?.containsKey(COMPTE) == true) manager.cancel(n.id)
        }
    }

    fun creerCanal(context: Context) {
        context.getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel(CANAL, context.getString(R.string.canal_messages), NotificationManager.IMPORTANCE_HIGH).apply {
                description = context.getString(R.string.canal_messages_aide)
            }
        )
    }
}
