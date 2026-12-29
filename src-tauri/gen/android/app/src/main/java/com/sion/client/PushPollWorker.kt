package com.sion.client

import android.content.Context
import androidx.work.Worker
import androidx.work.WorkerParameters
import java.net.HttpURLConnection
import java.net.URL

/**
 * Periodic check of the ntfy topic (WorkManager, every 15 minutes): the safety
 * net of the continuous listening, when Android stopped it. It resumes from the
 * last notice handled by either of them (`PushRecus`).
 */
class PushPollWorker(context: Context, params: WorkerParameters) : Worker(context, params) {

    override fun doWork(): Result {
        val topicUrl = applicationContext.getSharedPreferences("sion_push", Context.MODE_PRIVATE)
            .getString("topic_url", null) ?: return Result.success()

        // The continuous listening is gone (process killed): restarted, when
        // Android allows a foreground service to start from the background
        // (application exempted from battery optimisation).
        if (!NtfyListenerService.isRunning) {
            try {
                NtfyListenerService.start(applicationContext, topicUrl)
            } catch (e: Exception) {
                android.util.Log.w("SionPush", "relève : écoute non relancée (${e.javaClass.simpleName})")
            }
        } else {
            // Listening in place but silent (a keepalive is expected every 45
            // s): its own read timeout does not run while the phone sleeps.
            NtfyListenerService.relancerSiMuette(3 * 60_000L)
        }

        val depuis = PushRecus.dernier(applicationContext) ?: "30s"
        try {
            val conn = URL("$topicUrl/json?poll=1&since=$depuis").openConnection() as HttpURLConnection
            conn.connectTimeout = 10_000
            conn.readTimeout = 10_000
            try {
                if (conn.responseCode != 200) return Result.retry()
                conn.inputStream.bufferedReader().useLines { lignes ->
                    for (ligne in lignes) {
                        if (ligne.isNotBlank()) PushRecus.traiter(applicationContext, ligne)
                    }
                }
            } finally {
                conn.disconnect()
            }
        } catch (e: Exception) {
            android.util.Log.w("SionPush", "relève : ${e.javaClass.simpleName}: ${e.message}")
            return Result.retry()
        }
        return Result.success()
    }
}
