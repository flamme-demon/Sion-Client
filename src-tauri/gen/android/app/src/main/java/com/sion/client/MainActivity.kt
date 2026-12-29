package com.sion.client

import android.app.NotificationManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Build
import android.os.Bundle
import android.webkit.WebView
import android.view.KeyEvent
import androidx.activity.enableEdgeToEdge
import androidx.core.content.ContextCompat
import org.json.JSONObject

class MainActivity : TauriActivity() {

  companion object {
    /**
     * Live interface (WebView created): it shows the notifications, with the
     * decrypted text; the ntfy service only takes over without it.
     */
    @Volatile var vivante = false
    @Volatile var auPremierPlan = false
    private const val DEMANDE_NOTIFICATIONS = 4243
  }

  private var voiceActionReceiver: BroadcastReceiver? = null
  private var voiceAudioReceiver: BroadcastReceiver? = null
  private var cachedWebView: WebView? = null
  private var mediaChromeClient: MediaWebChromeClient? = null
  /**
   * Calls replayed in the page once it is ready (tapped notification, reply
   * typed in it).
   */
  private val enAttente = ArrayList<String>()
  private var rejeuEnCours = false
  /**
   * Invitation links for the page (`window.__SION_LIEN__`), set even without a
   * session: the sign-up screen waits for them.
   */
  private val liensEnAttente = ArrayList<String>()
  private var rejeuLiensEnCours = false
  private val partageRecu = PartageRecu(this)

  // The `__SION__` bridge must be set BEFORE the page loads: an object added
  // later only appears at the next load. Set too late, the page had no
  // microphone control and no push for the whole session, and joining a call
  // without the permission crashed libwebrtc. wry calls this hook when the
  // WebView is created, before loading the page.
  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    cachedWebView = webView
    webView.addJavascriptInterface(VoiceServiceBridge(this), "__SION__")
    webView.addJavascriptInterface(PartageBridge(this, partageRecu), "__SION_PARTAGE__")
    webView.addJavascriptInterface(CameraBridge(this), "__SION_CAMERA__")
    webView.addJavascriptInterface(MobileNavigationBridge(
      this, webView,
      { mediaChromeClient?.backCallback?.isEnabled == true },
      { mediaChromeClient?.backCallback?.handleOnBackPressed() },
    ), "__SION_NAVIGATION__")
    webView.settings.mediaPlaybackRequiresUserGesture = false
    // wry sets its WebChromeClient AFTER this hook: wrap it on the next turn,
    // or it would overwrite ours.
    webView.post {
      webView.webChromeClient?.let { original ->
        mediaChromeClient = MediaWebChromeClient(this, webView, original).also {
          webView.webChromeClient = it
          onBackPressedDispatcher.addCallback(this, it.backCallback)
        }
      }
    }
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    // Before Tauri: the Matrix core sends its first requests at startup, and
    // voice needs WebRTC on the Java side.
    SionNatif.initialiser(applicationContext)
    // Before Tauri too: its notification module reads the intent when it loads,
    // before the page listens.
    if (savedInstanceState == null) {
      reprendreNotificationInterface(intent)
      transmettreLien(intent)
      transmettrePartage(intent)
    }
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    vivante = true
    // Android 13+: without this permission there is no notification at all,
    // neither for messages nor for the current call.
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
      checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) != android.content.pm.PackageManager.PERMISSION_GRANTED
    ) {
      requestPermissions(arrayOf(android.Manifest.permission.POST_NOTIFICATIONS), DEMANDE_NOTIFICATIONS)
    }

    // Navigation asked for by a notification, once the WebView is there (the
    // `__SION__` bridge is set in `onWebViewCreate`).
    window.decorView.post(object : Runnable {
      override fun run() {
        val webView = cachedWebView ?: findWebView()
        if (webView != null) {
          cachedWebView = webView
          rejouer()
          rejouerLiens()
        } else {
          window.decorView.postDelayed(this, 200)
        }
      }
    })

    // Listen for voice actions from the foreground service notification
    voiceActionReceiver = object : BroadcastReceiver() {
      override fun onReceive(context: Context?, intent: Intent?) {
        val action = intent?.getStringExtra("action") ?: return
        val jsAction = when (action) {
          VoiceCallService.ACTION_MUTE -> "mute"
          VoiceCallService.ACTION_DEAFEN -> "deafen"
          VoiceCallService.ACTION_DISCONNECT -> "disconnect"
          VoiceCallService.ACTION_APPEL_DEBUT -> "appel-debut"
          VoiceCallService.ACTION_APPEL_FIN -> "appel-fin"
          else -> return
        }
        runOnUiThread {
          val webView = cachedWebView ?: findWebView()
          webView?.evaluateJavascript(
            "window.__SION_VOICE_ACTION__?.('$jsAction')",
            null
          )
        }
      }
    }

    val filter = IntentFilter("com.sion.client.VOICE_ACTION")
    ContextCompat.registerReceiver(this, voiceActionReceiver, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
    voiceAudioReceiver = object : BroadcastReceiver() {
      override fun onReceive(context: Context?, intent: Intent?) {
        val state = intent?.getStringExtra("state") ?: return
        cachedWebView?.evaluateJavascript("window.dispatchEvent(new CustomEvent('sion-voice-audio', {detail: $state}))", null)
      }
    }
    val audioFilter = IntentFilter("com.sion.client.VOICE_AUDIO")
    ContextCompat.registerReceiver(this, voiceAudioReceiver, audioFilter, ContextCompat.RECEIVER_NOT_EXPORTED)
  }

  override fun dispatchKeyEvent(event: KeyEvent): Boolean {
    if (VoiceCallService.headsetButton(event)) return true
    return super.dispatchKeyEvent(event)
  }

  // onPause/onStop run normally during a call: the voice lives in Rust, held by
  // the call service, and keeping the WebView awake crashed it when the screen
  // turned off.

  override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<String>, grantResults: IntArray) {
    super.onRequestPermissionsResult(requestCode, permissions, grantResults)
    if (requestCode == VoiceServiceBridge.DEMANDE_MICRO) {
      val accordee = grantResults.isNotEmpty() && grantResults[0] == android.content.pm.PackageManager.PERMISSION_GRANTED
      VoiceServiceBridge.reponseMicro = if (accordee) "accordée" else "refusée"
    }
    if (requestCode == CameraBridge.REQUEST_CAMERA) {
      CameraBridge.permissionResult = if (grantResults.isNotEmpty() && grantResults[0] == android.content.pm.PackageManager.PERMISSION_GRANTED) "accordée" else "refusée"
    }
  }

  @Deprecated("Android settings permission result")
  override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
    super.onActivityResult(requestCode, resultCode, data)
    if (requestCode == SionUpdates.REQUEST_PERMISSION) SionUpdates.permissionResult(this)
  }

  override fun onPause() {
    auPremierPlan = false
    CameraBridge.pause()
    super.onPause()
  }

  override fun onResume() {
    super.onResume()
    auPremierPlan = true
    // Clear push notifications when app comes to foreground
    val manager = getSystemService(NotificationManager::class.java)
    for (notification in manager.activeNotifications) {
      if (notification.id >= 3000) {
        manager.cancel(notification.id)
      }
    }
    // Handle notification tap — navigate to room
    handleNotificationIntent(getIntent())
  }

  override fun onNewIntent(intent: Intent) {
    reprendreNotificationInterface(intent)
    super.onNewIntent(intent)
    setIntent(intent)
    handleNotificationIntent(intent)
    transmettreLien(intent)
    transmettrePartage(intent)
  }

  /**
   * "Share" to Sion: the page asks which room. The original application may be
   * slow to answer, hence the separate thread.
   */
  private fun transmettrePartage(intent: Intent?) {
    if (intent == null || depuisRecentes(intent)) return
    if (intent.action != Intent.ACTION_SEND && intent.action != Intent.ACTION_SEND_MULTIPLE) return
    kotlin.concurrent.thread(name = "sion-partage") {
      val partage = partageRecu.recevoir(intent) ?: return@thread
      runOnUiThread { appelerPage("window.__SION_PARTAGE_RECU__?.(${JSONObject.quote(partage.toString())})") }
    }
  }

  /**
   * Invitation to create an account: `https://join.sionchat.fr/inscription#…`
   * (App Links, `web/join/.well-known/assetlinks.json`) or
   * `sion:inscription?…`. The page reads it through the Rust core, which
   * refuses any other link. Or back from the browser after signing in on the
   * page of the server: `fr.sionchat.join.sion:/retour?…`. Never logged: the
   * token creates an account, the return code opens a session.
   */
  private fun transmettreLien(intent: Intent?) {
    if (intent == null || depuisRecentes(intent) || intent.action != Intent.ACTION_VIEW) return
    val lien = intent.dataString ?: return
    val donnees = intent.data ?: return
    val pageSion = donnees.scheme == "https" && donnees.host == "join.sionchat.fr" && donnees.path == "/inscription"
    if (!pageSion && donnees.scheme !in setOf("sion", "fr.sionchat.join.sion")) return
    android.util.Log.i("SionLien", "lien reçu (${donnees.scheme})")
    liensEnAttente.add(lien)
    rejouerLiens()
  }

  private fun rejouerLiens() {
    val webView = cachedWebView ?: return
    if (rejeuLiensEnCours || liensEnAttente.isEmpty()) return
    rejeuLiensEnCours = true
    var attempts = 0
    val poller = object : Runnable {
      override fun run() {
        attempts++
        webView.evaluateJavascript("typeof window.__SION_LIEN__ === 'function' ? 'ready' : 'no'") { result ->
          if (result.contains("ready")) {
            for (lien in liensEnAttente) webView.evaluateJavascript("window.__SION_LIEN__(${JSONObject.quote(lien)})", null)
            liensEnAttente.clear()
            rejeuLiensEnCours = false
          } else if (attempts < 60) {
            webView.postDelayed(this, 1000)
          } else {
            android.util.Log.w("SionLien", "page jamais prête : ${liensEnAttente.size} lien(s) abandonné(s)")
            liensEnAttente.clear()
            rejeuLiensEnCours = false
          }
        }
      }
    }
    webView.post(poller)
  }

  /**
   * Restarted from the recent applications, Android hands over the original
   * intent, extras included: a notification already handled (a reply already
   * sent!) must not be handled twice.
   */
  private fun depuisRecentes(intent: Intent) =
    intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0

  private fun handleNotificationIntent(intent: Intent?) {
    if (intent == null || depuisRecentes(intent)) return
    val roomId = intent.getStringExtra("open_room_id") ?: return
    android.util.Log.i("SionPush", "handleNotificationIntent: roomId=$roomId")
    intent.removeExtra("open_room_id")
    // Down to the message itself, not only the room.
    val eventId = intent.getStringExtra("open_event_id")
    intent.removeExtra("open_event_id")

    // Clear all message notifications
    val manager = getSystemService(NotificationManager::class.java)
    manager.cancelAll()

    appelerPage("window.__SION_OPEN_ROOM__(${JSONObject.quote(roomId)}, ${eventId?.let { JSONObject.quote(it) } ?: "undefined"})")
  }

  /**
   * Notification posted by the interface (`tauri-plugin-notification`), tapped
   * or replied to. The module forwards it to the page as an event, without
   * keeping it: with the application closed, the page was not listening yet,
   * and a typed reply was lost. Read here, removed from the intent so that the
   * module does not forward it twice, then replayed in the page once ready.
   */
  private fun reprendreNotificationInterface(intent: Intent?) {
    if (intent == null || depuisRecentes(intent)) return
    val id = intent.getIntExtra("NotificationId", Int.MIN_VALUE)
    if (id == Int.MIN_VALUE) return
    val action = intent.getStringExtra("NotificationUserAction")
    val texte = androidx.core.app.RemoteInput.getResultsFromIntent(intent)
      ?.getCharSequence("NotificationRemoteInput")?.toString()?.trim()
    val extra = try {
      JSONObject(intent.getStringExtra("LocalNotficationObject") ?: "{}").optJSONObject("extra")
    } catch (_: Exception) { null }
    intent.removeExtra("NotificationId")
    intent.removeExtra("NotificationUserAction")
    intent.removeExtra("LocalNotficationObject")
    androidx.core.app.NotificationManagerCompat.from(this).cancel(id)

    val salon = extra?.optString("roomId").orEmpty()
    if (salon.isEmpty()) return
    val evenement = extra?.optString("eventId").orEmpty()
    android.util.Log.i("SionPush", "notification de l'interface : action=$action salon=$salon")
    val q = JSONObject::quote
    if (action == "reply") {
      if (!texte.isNullOrEmpty()) appelerPage("window.__SION_REPONDRE__(${q(salon)}, ${q(evenement)}, ${q(texte)})")
    } else {
      appelerPage("window.__SION_OPEN_ROOM__(${q(salon)}, ${q(evenement)})")
    }
  }

  /** Replays `appel` in the page as soon as its entry points exist. */
  private fun appelerPage(appel: String) {
    enAttente.add(appel)
    rejouer()
  }

  private fun rejouer() {
    val webView = cachedWebView ?: return
    if (rejeuEnCours || enAttente.isEmpty()) return
    rejeuEnCours = true
    var attempts = 0
    val poller = object : Runnable {
      override fun run() {
        attempts++
        webView.evaluateJavascript(
          "typeof window.__SION_OPEN_ROOM__ === 'function' && typeof window.__SION_REPONDRE__ === 'function' ? 'ready' : 'no'"
        ) { result ->
          if (result.contains("ready")) {
            android.util.Log.i("SionPush", "page prête : ${enAttente.size} appel(s) rejoué(s)")
            for (appel in enAttente) webView.evaluateJavascript(appel, null)
            enAttente.clear()
            rejeuEnCours = false
          } else if (attempts < 60) {
            webView.postDelayed(this, 1000)
          } else {
            android.util.Log.w("SionPush", "page jamais prête : ${enAttente.size} appel(s) abandonné(s)")
            enAttente.clear()
            rejeuEnCours = false
          }
        }
      }
    }
    webView.post(poller)
  }

  override fun onDestroy() {
    voiceAudioReceiver?.let { unregisterReceiver(it) }
    voiceAudioReceiver = null
    CameraBridge.pause()
    mediaChromeClient?.onHideCustomView()
    partageRecu.oublier()
    vivante = false
    auPremierPlan = false
    voiceActionReceiver?.let { unregisterReceiver(it) }
    super.onDestroy()
  }

  fun findWebView(): WebView? {
    return try {
      val decorView = window.decorView
      findWebViewRecursive(decorView as android.view.ViewGroup)
    } catch (e: Exception) {
      null
    }
  }

  private fun findWebViewRecursive(viewGroup: android.view.ViewGroup): WebView? {
    for (i in 0 until viewGroup.childCount) {
      val child = viewGroup.getChildAt(i)
      if (child is WebView) return child
      if (child is android.view.ViewGroup) {
        val found = findWebViewRecursive(child)
        if (found != null) return found
      }
    }
    return null
  }
}
