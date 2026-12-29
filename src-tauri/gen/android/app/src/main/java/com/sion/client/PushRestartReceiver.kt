package com.sion.client

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/**
 * Restarts the ntfy listening when the phone starts and after an update of Sion
 * (otherwise notifications waited until Sion was opened).
 */
class PushRestartReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        if (intent?.action == Intent.ACTION_BOOT_COMPLETED || intent?.action == Intent.ACTION_MY_PACKAGE_REPLACED) {
            val topicUrl = context.getSharedPreferences("sion_push", Context.MODE_PRIVATE)
                .getString("topic_url", null) ?: return

            android.util.Log.i("SionPush", "${intent.action} : écoute relancée")
            val serviceIntent = Intent(context, NtfyListenerService::class.java).apply {
                putExtra(NtfyListenerService.EXTRA_TOPIC_URL, topicUrl)
            }
            context.startForegroundService(serviceIntent)
        }
    }
}
