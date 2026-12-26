package com.sion.client

import android.content.Context
import android.content.Intent
import android.webkit.JavascriptInterface

class VoiceServiceBridge(private val context: Context) {

    companion object {
        const val DEMANDE_MICRO = 4242
        /**
         * Answer to the last microphone request: `attente`, `accordée` or
         * `refusée` (set by MainActivity.onRequestPermissionsResult).
         */
        @Volatile var reponseMicro: String = "attente"
    }

    /**
     * The Java microphone of WebRTC needs the permission granted at run time.
     */
    @JavascriptInterface
    fun hasMicPermission(): Boolean =
        androidx.core.content.ContextCompat.checkSelfPermission(
            context, android.Manifest.permission.RECORD_AUDIO
        ) == android.content.pm.PackageManager.PERMISSION_GRANTED

    @JavascriptInterface
    fun requestMicPermission() {
        val activity = context as? android.app.Activity ?: return
        reponseMicro = "attente"
        activity.runOnUiThread {
            androidx.core.app.ActivityCompat.requestPermissions(
                activity, arrayOf(android.Manifest.permission.RECORD_AUDIO), DEMANDE_MICRO
            )
        }
    }

    @JavascriptInterface
    fun micPermissionState(): String = if (hasMicPermission()) "accordée" else reponseMicro

    /**
     * External link: the default application (browser, mail…). `open_url` in
     * Rust has no Android equivalent, and the link opened inside the WebView of
     * Sion.
     */
    @JavascriptInterface
    fun openUrl(url: String): Boolean {
        val uri = android.net.Uri.parse(url)
        if (uri.scheme !in setOf("http", "https", "mailto", "tel", "geo")) return false
        return try {
            val intent = Intent(Intent.ACTION_VIEW, uri).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            context.startActivity(intent)
            true
        } catch (_: android.content.ActivityNotFoundException) {
            false
        }
    }

    @JavascriptInterface
    fun installUpdate(path: String, version: String): String {
        val activity = context as? android.app.Activity ?: return "error:Interface Android indisponible."
        return SionUpdates.install(activity, path, version)
    }

    @JavascriptInterface
    fun updateInstallState(): String = SionUpdates.status()

    @JavascriptInterface
    fun startVoiceService(channelName: String, isMuted: Boolean, isDeafened: Boolean) {
        VoiceCallService.start(context, channelName, isMuted, isDeafened)
    }

    @JavascriptInterface
    fun stopVoiceService() {
        VoiceCallService.stop(context)
    }

    @JavascriptInterface
    fun updateVoiceService(channelName: String, isMuted: Boolean, isDeafened: Boolean) {
        VoiceCallService.update(context, channelName, isMuted, isDeafened)
    }

    @JavascriptInterface
    fun voiceAudioState(): String = VoiceCallService.audioState

    @JavascriptInterface
    fun chooseVoiceAudio(id: String): Boolean = VoiceCallService.chooseAudio(id)

    @JavascriptInterface
    fun resumeVoiceAudio(): Boolean = VoiceCallService.resumeAudio()

    @JavascriptInterface
    fun setHeadsetButtonAction(action: String) { VoiceCallService.headsetAction = action.takeIf { it == "disconnect" } ?: "mute" }

    @JavascriptInterface
    fun requestBatteryOptimizationExemption() {
        val pm = context.getSystemService(Context.POWER_SERVICE) as android.os.PowerManager
        if (!pm.isIgnoringBatteryOptimizations(context.packageName)) {
            val intent = Intent(android.provider.Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS).apply {
                data = android.net.Uri.parse("package:${context.packageName}")
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            context.startActivity(intent)
        }
    }

    @JavascriptInterface
    fun startPushListener(topicUrl: String) {
        val prefs = context.getSharedPreferences("sion_push", Context.MODE_PRIVATE)
        // New topic (first launch, or move to the secret topic): the notices of
        // the old one are no longer a mark.
        if (prefs.getString("topic_url", null) != topicUrl) PushRecus.repartir(context)
        prefs.edit().putString("topic_url", topicUrl).apply()

        // Start periodic polling via WorkManager (survives app kill)
        val workRequest = androidx.work.PeriodicWorkRequestBuilder<PushPollWorker>(
            15, java.util.concurrent.TimeUnit.MINUTES  // minimum interval
        ).build()

        androidx.work.WorkManager.getInstance(context).enqueueUniquePeriodicWork(
            "sion_push_poll",
            androidx.work.ExistingPeriodicWorkPolicy.KEEP,
            workRequest
        )
        android.util.Log.i("SionPush", "Push poll worker scheduled for topic: ${PushRecus.masque(topicUrl)}")

        // Request battery optimization exemption for persistent connection
        requestBatteryOptimizationExemption()

        // Start foreground SSE service for real-time push
        NtfyListenerService.start(context, topicUrl)
    }

    @JavascriptInterface
    fun stopPushListener() {
        androidx.work.WorkManager.getInstance(context).cancelUniqueWork("sion_push_poll")
        NtfyListenerService.stop(context)
        // Otherwise the start of the phone (PushRestartReceiver) restarted the
        // listening of a closed session.
        context.getSharedPreferences("sion_push", Context.MODE_PRIVATE).edit().remove("topic_url").apply()
        PushRecus.oublier(context)
        PushRecus.effacer(context)
    }

    @JavascriptInterface
    fun saveRoomInfo(roomId: String, roomName: String, isDM: Boolean) {
        context.getSharedPreferences("sion_rooms", Context.MODE_PRIVATE)
            .edit()
            .putString(roomId, roomName)
            .putString("${roomId}_dm", if (isDM) "true" else "false")
            .apply()
    }

    /** Account waiting for approval: the next notice will announce it. */
    @JavascriptInterface
    fun setAttenteValidation(attente: Boolean) {
        PushRecus.attendreValidation(context, attente)
    }

    @JavascriptInterface
    fun setNotificationMode(mode: String) {
        context.getSharedPreferences("sion_push", Context.MODE_PRIVATE)
            .edit().putString("notification_mode", mode).apply()
    }
}
