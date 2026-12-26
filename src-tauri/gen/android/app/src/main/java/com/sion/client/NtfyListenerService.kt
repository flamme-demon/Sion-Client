package com.sion.client

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.ConnectivityManager
import android.net.Network
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import java.net.HttpURLConnection
import java.net.URL

/**
 * Continuous listening to the ntfy topic of the device (SSE): each message
 * notice goes to `PushRecus`, which notifies when the interface is not there.
 */
class NtfyListenerService : Service() {

    companion object {
        const val FOREGROUND_CHANNEL_ID = "sion_push_listener"
        const val NOTIFICATION_ID = 2001
        const val EXTRA_TOPIC_URL = "topic_url"
        private const val ATTENTE_MIN = 5_000L
        private const val ATTENTE_MAX = 120_000L
        /**
         * Wake lock during a reconnection: waits and connection timeouts do not
         * run while the phone sleeps. Renewed at each attempt, it does not
         * outlive a stuck reconnection.
         */
        private const val VERROU_RECONNEXION_MS = 3 * 60_000L
        /** Time to handle a received notice (notification included). */
        private const val VERROU_AVIS_MS = 10_000L

        var isRunning = false
            private set

        /**
         * Last sign of life of the connection (notice or keepalive, every 45
         * s), wall clock.
         */
        @Volatile var dernierSignal = 0L
            private set
        @Volatile private var actif: NtfyListenerService? = null

        /**
         * Periodic check: a connection silent for `silenceMax` is dead without
         * knowing it (phone asleep, its read timeout does not run): replaced.
         */
        fun relancerSiMuette(silenceMax: Long) {
            val service = actif ?: return
            if (dernierSignal != 0L && System.currentTimeMillis() - dernierSignal > silenceMax) {
                android.util.Log.i("SionPush", "SSE : muette depuis ${(System.currentTimeMillis() - dernierSignal) / 1000} s, reconnexion")
                service.connexion?.disconnect()
                service.reveiller()
            }
        }

        fun start(context: Context, topicUrl: String) {
            context.getSharedPreferences("sion_push", Context.MODE_PRIVATE)
                .edit().putString("topic_url", topicUrl).apply()
            val intent = Intent(context, NtfyListenerService::class.java).apply {
                putExtra(EXTRA_TOPIC_URL, topicUrl)
            }
            context.startForegroundService(intent)
        }

        fun stop(context: Context) {
            isRunning = false
            context.stopService(Intent(context, NtfyListenerService::class.java))
        }
    }

    private var wakeLock: PowerManager.WakeLock? = null
    @Volatile private var listenerThread: Thread? = null
    @Volatile private var shouldRun = true
    /** Topic of the current listening. */
    private var sujetEcoute: String? = null
    /**
     * One listening per generation: once replaced (new topic), the old one
     * stops by itself instead of reading in parallel.
     */
    @Volatile private var generation = 0
    @Volatile private var connexion: HttpURLConnection? = null
    /**
     * Wakes the wait between two connections (network back, stop). Not
     * `Thread.interrupt()`: the HTTP stack of Android swallows the
     * interruption, and the wait went on.
     */
    private val reveil = Object()
    private var reveille = false

    override fun onCreate() {
        super.onCreate()
        createNotificationChannels()
        isRunning = true

        // No permanent wake lock: held for days, it kept the phone from
        // sleeping. When connected, each incoming packet wakes the phone; the
        // lock is only taken during a reconnection or a notice.
        val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
        wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "sion:pushlistener").apply {
            setReferenceCounted(false)
        }
        actif = this
        getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(surveillanceReseau)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // MUST call startForeground within 5 seconds
        createNotificationChannels()
        val fgNotification = NotificationCompat.Builder(this, FOREGROUND_CHANNEL_ID)
            .setContentTitle("Sion")
            .setContentText(getString(R.string.ecoute_etat))
            .setSmallIcon(R.drawable.ic_voice_notification)
            .setOngoing(true)
            .setSilent(true)
            .setPriority(NotificationCompat.PRIORITY_MIN)
            .build()

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            startForeground(NOTIFICATION_ID, fgNotification, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
        } else {
            startForeground(NOTIFICATION_ID, fgNotification)
        }

        val topicUrl = intent?.getStringExtra(EXTRA_TOPIC_URL)
            ?: getSharedPreferences("sion_push", Context.MODE_PRIVATE).getString("topic_url", null)
            ?: run {
                android.util.Log.w("SionPush", "No topic URL, stopping")
                stopSelf()
                return START_NOT_STICKY
            }
        getSharedPreferences("sion_push", Context.MODE_PRIVATE)
            .edit().putString("topic_url", topicUrl).apply()

        // The interface asks for the listening at each launch: with the same
        // topic, the current connection stays.
        if (topicUrl == sujetEcoute && listenerThread?.isAlive == true) {
            android.util.Log.i("SionPush", "SSE : déjà à l'écoute de ${PushRecus.masque(topicUrl)}")
            return START_STICKY
        }
        sujetEcoute = topicUrl
        val gen = ++generation
        connexion?.disconnect()
        reveiller()
        listenerThread = Thread { ecouter(topicUrl, gen) }.apply {
            isDaemon = true
            start()
        }

        return START_STICKY
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        // App was swiped — restart the service
        android.util.Log.i("SionPush", "Task removed, scheduling restart")
        val topicUrl = getSharedPreferences("sion_push", Context.MODE_PRIVATE)
            .getString("topic_url", null)
        if (topicUrl != null) {
            val restartIntent = Intent(this, NtfyListenerService::class.java).apply {
                putExtra(EXTRA_TOPIC_URL, topicUrl)
            }
            startForegroundService(restartIntent)
        }
        super.onTaskRemoved(rootIntent)
    }

    override fun onDestroy() {
        isRunning = false
        shouldRun = false
        if (actif === this) actif = null
        generation++
        connexion?.disconnect()
        reveiller()
        listenerThread = null
        sujetEcoute = null
        try {
            getSystemService(ConnectivityManager::class.java).unregisterNetworkCallback(surveillanceReseau)
        } catch (_: Exception) { }
        wakeLock?.let { if (it.isHeld) it.release() }
        wakeLock = null
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    /**
     * Default network changed (Wi-Fi ↔ 4G, network back): the old connection is
     * dead without knowing it, replaced at once instead of waiting for the read
     * timeout.
     */
    private val surveillanceReseau = object : ConnectivityManager.NetworkCallback() {
        private var reseau: Network? = null
        private var premier = true

        override fun onAvailable(network: Network) {
            val change = reseau != network
            reseau = network
            if (premier) {
                premier = false
                return
            }
            if (change) {
                android.util.Log.i("SionPush", "SSE : réseau changé, reconnexion")
                connexion?.disconnect()
                reveiller()
            }
        }

        override fun onLost(network: Network) {
            if (reseau == network) reseau = null
        }
    }

    private fun ecouter(topicUrl: String, gen: Int) {
        try {
            ecouterSansFin(topicUrl, gen)
        } finally {
            // Replaced by a new listening (new topic): the lock is now its own.
            // When stopping, `onDestroy` releases it.
            if (gen == generation) lacherReveil()
        }
    }

    private fun tenirReveil(ms: Long) {
        wakeLock?.acquire(ms)
    }

    private fun lacherReveil() {
        wakeLock?.let { if (it.isHeld) it.release() }
    }

    private fun ecouterSansFin(topicUrl: String, gen: Int) {
        var attente = ATTENTE_MIN
        while (shouldRun && gen == generation) {
            tenirReveil(VERROU_RECONNEXION_MS)
            // Resuming after a cut: ntfy first sends what arrived since the
            // last handled notice.
            val depuis = PushRecus.dernier(this)
            val adresse = if (depuis != null) "$topicUrl/sse?since=$depuis" else "$topicUrl/sse"
            android.util.Log.i("SionPush", "SSE : connexion à ${PushRecus.masque(topicUrl)}")
            var conn: HttpURLConnection? = null
            try {
                conn = URL(adresse).openConnection() as HttpURLConnection
                conn.setRequestProperty("Accept", "text/event-stream")
                conn.connectTimeout = 30_000
                // ntfy sends a keepalive every 45 s: nothing for 100 s means a
                // dead connection (network changed, NAT forgotten). Without a
                // timeout, the listening could stay stuck on it for ever. While
                // the phone sleeps this timeout does not run: the periodic
                // check (`relancerSiMuette`) takes over.
                conn.readTimeout = 100_000
                connexion = conn
                val code = conn.responseCode
                if (code != 200) throw java.io.IOException("réponse $code")
                android.util.Log.i("SionPush", "SSE : connecté")
                attente = ATTENTE_MIN
                dernierSignal = System.currentTimeMillis()
                lacherReveil()
                conn.inputStream.bufferedReader().use { lecteur ->
                    while (shouldRun && gen == generation) {
                        val ligne = lecteur.readLine() ?: break
                        dernierSignal = System.currentTimeMillis()
                        if (ligne.startsWith("data: ")) {
                            tenirReveil(VERROU_AVIS_MS)
                            try {
                                PushRecus.traiter(this, ligne.removePrefix("data: "))
                            } finally {
                                lacherReveil()
                            }
                        }
                    }
                }
                if (gen == generation) android.util.Log.w("SionPush", "SSE : fermé par le serveur")
            } catch (e: Exception) {
                if (!shouldRun || gen != generation) return
                android.util.Log.w("SionPush", "SSE : coupé (${e.javaClass.simpleName}: ${e.message})")
            } finally {
                conn?.disconnect()
            }
            if (!shouldRun || gen != generation) return
            tenirReveil(VERROU_RECONNEXION_MS)
            if (getSystemService(ConnectivityManager::class.java).activeNetwork == null) {
                // No network: no need to keep the phone awake to retry in a
                // loop. Its return wakes the listening (`surveillanceReseau`).
                android.util.Log.i("SionPush", "SSE : pas de réseau, en attente de son retour")
                lacherReveil()
                attendre(30 * 60_000L)
                attente = ATTENTE_MIN
                continue
            }
            // Network back during the connection or the wait: retry at once,
            // without the accumulated delay.
            attente = if (attendre(attente)) ATTENTE_MIN else minOf(attente * 2, ATTENTE_MAX)
        }
    }

    private fun reveiller() {
        synchronized(reveil) {
            reveille = true
            reveil.notifyAll()
        }
    }

    /** Waits `ms` at most; true when woken earlier. */
    private fun attendre(ms: Long): Boolean {
        synchronized(reveil) {
            if (!reveille) {
                try { reveil.wait(ms) } catch (_: InterruptedException) { }
            }
            val r = reveille
            reveille = false
            return r
        }
    }

    private fun createNotificationChannels() {
        val manager = getSystemService(NotificationManager::class.java)
        PushRecus.creerCanal(this)

        // Channel for the listener foreground notification (silent)
        manager.createNotificationChannel(
            NotificationChannel(
                FOREGROUND_CHANNEL_ID,
                getString(R.string.ecoute_canal),
                NotificationManager.IMPORTANCE_MIN
            ).apply {
                description = getString(R.string.ecoute_canal_aide)
                setShowBadge(false)
            }
        )
    }
}
