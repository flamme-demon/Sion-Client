# Incident portail ScreenCast — partage GPUI sans image (14 novembre 2026)

Branche `feat/gpui-interface`. Binaire : `src-tauri/target/debug/sion-gpui`.
Machine : Wayland KDE (Plasma), `xdg-desktop-portal` 1.20.3, backend
`xdg-desktop-portal-kde`, PipeWire 1.6.9, écran 5120x1440. Le client Tauri
2.0.2 installé partage correctement sur la même machine.

## Constat

Le partage GPUI démarre sans erreur, publie la piste H264 matérielle, puis
n'envoie aucune image jusqu'au délai de 120 s :

```
15:46:28.401 INFO [sion_gpui::voice] [Sion][partage] capturer créé, énumération des sources
15:46:28.401 INFO [sion_gpui::voice] [Sion][partage] 1 source(s) énumérée(s)
15:46:28.401 INFO [sion_gpui::voice] [Sion][partage] source retenue 1 ("")
15:46:38.450 INFO [sion_gpui::voice] [Sion][partage] cadence demandée=30.3/s obtenue=0.0/s (0 images poussées)
...
15:48:28.439 INFO [sion_gpui::voice] [Sion][partage] capture terminée
```

Aucune ligne `[webrtc]` n'existe dans le journal GPUI : le portail n'était pas
observable. Côté Tauri, le journal montre toute la séquence
(`Successfully created proxy for the portal`, `Desktop session requested`,
`Initializing the session`, `Requesting sources from the screen cast session`,
`Received sources signal from session`, `Starting the portal session`,
`Opening the PipeWire remote`). L'utilisateur confirme que le **sélecteur
d'écran KDE ne s'ouvre jamais** dans GPUI, alors qu'il s'ouvre avec Tauri.

## Cause prouvée : deux contextes GLib, dont un que GPUI n'itère pas

libwebrtc attache chaque appel et abonnement D-Bus au contexte GLib
*thread-default* du fil qui le pose (`g_main_context_ref_thread_default()`).
Le patch Sion de `src-tauri/vendor/libwebrtc/src/native/desktop_capturer.rs`
crée un contexte privé, le pousse en thread-default le temps de `Start()` —
c'est ce contexte que capturent la création du proxy et l'abonnement
`CreateSession` — puis l'itère sur un fil dédié.

Mais la suite est posée depuis un **rappel de signal D-Bus**, dispatché par
une source idle : GLib ne pousse alors aucun thread-default. Les appels
suivants retombent donc sur le contexte **global par défaut** :

- abonnement `org.freedesktop.portal.Request.Response` de `SelectSources` ;
- réponse de l'appel `SelectSources` ;
- `Start` et son abonnement de réponse ;
- `OpenPipeWireRemote` et sa réponse.

Tauri fonctionne parce que sa boucle GTK/WebKit itère ce contexte global.
GPUI n'a **aucune boucle GLib** : la seconde moitié du portail n'est jamais
dispatchée. La séquence s'arrête après l'envoi de `SelectSources`, le
sélecteur n'aboutit jamais et aucune image n'arrive.

`dbus-monitor` confirme que les messages partent bien et que le portail
répond, mais que le client ne traite pas les réponses :

```
method call  :1.4278 -> :1.49  org.freedesktop.portal.ScreenCast.CreateSession
method return :1.49 -> :1.4278 reply_serial=9          (traitée)
signal        :1.49 -> :1.4278 .../request/1_4278/webrtc_135534086 Request.Response  (traitée)
method call  :1.4278 -> :1.49  org.freedesktop.portal.ScreenCast.SelectSources
method return :1.49 -> :1.4278 reply_serial=11         (jamais traitée)
signal        :1.49 -> :1.4278 .../request/1_4278/webrtc1422769845 Request.Response  (jamais traitée)
```

## Preuve A/B sur le binaire GPUI

Sonde ajoutée : `sion-gpui --check-portal-screencast` (dev uniquement), qui
crée un `DesktopCapturer` écran avec `allow_pipewire`, démarre la capture,
appelle `capture_frame` pendant N secondes et rapporte les jalons `[webrtc]`,
les images et les erreurs. `SION_PORTAL_PROBE_THREADS=1` reproduit le
découpage réel de l'application (capturer créé dans un fil de blocage Tokio,
`start_capture` sur un fil std dédié).

Sans boucle du contexte global (`SION_PORTAL_NO_GLIB_LOOP=1`) :

```
demande_sources=True reponse_sources=False demande_start=False
images=0 temporaires=167
jalons : CreateRawScreenCapturer, proxy créé, Desktop session requested,
         Initializing the session, Requesting sources from the screen cast session
```

Avec la boucle du contexte global (correctif) :

```
demande_sources=True reponse_sources=True demande_start=True
images=1 temporaires=131 taille=[5120,1440]
jalons : ... Requesting sources, Sources requested, Subscribed to sources signal,
         Received sources signal, Starting the portal session,
         Subscribed to the start signal, Start signal received,
         Opening the PipeWire remote
```

La sonde a reçu une vraie image PipeWire 5120x1440. Dans ce contexte de test,
KDE a auto-approuvé la sélection (l'app id hérité du processus appelant,
`com.nousresearch.hermes`, a une autorisation enregistrée), donc **sans
dialogue** : c'est ce qui a permis de prouver la réception d'image sans
interaction. Avec le binaire GPUI lancé par l'utilisateur, l'app id diffère :
le sélecteur doit s'ouvrir et la sélection reste à valider à la main.

Le journal GPUI contient désormais la séquence complète :

```
INFO [sion_gpui::portal_glib] [Sion][capture] boucle GLib par défaut démarrée pour le portail Wayland
INFO [sion_gpui::webrtc_log] [webrtc] (screen_capturer_linux.cc:33): DesktopCapturer::CreateRawScreenCapturer creates DesktopCapturer of type BaseCapturerPipeWire
INFO [sion_gpui::webrtc_log] [webrtc] (screen_capture_portal_interface.cc:41): Successfully created proxy for the portal.
...
INFO [sion_gpui::webrtc_log] [webrtc] (screencast_portal.cc:367): Received sources signal from session.
INFO [sion_gpui::webrtc_log] [webrtc] (xdg_desktop_portal_utils.cc:174): Starting the portal session.
INFO [sion_gpui::webrtc_log] [webrtc] (screencast_portal.cc:416): Start signal received.
INFO [sion_gpui::webrtc_log] [webrtc] (screencast_portal.cc:483): Opening the PipeWire remote.
INFO [sion_gpui::webrtc_log] [webrtc] (shared_screencast_stream.cc:510): PipeWire client version: 1.6.9
```

## Correctif

1. **`sion-gpui/src/portal_glib.rs` (nouveau)** : boucle `glib::MainLoop` sur
   `glib::MainContext::default()`, démarrée une seule fois au premier partage
   (`portal_glib::ensure()`), **avant** `DesktopCapturer::new`, et conservée
   pour la vie du processus. Aucun autre composant GPUI n'itère ce contexte :
   ashpd/zbus couvrent les raccourcis globaux et le sélecteur de fichiers, sans
   GLib. Dépendance `glib = "0.21"` (même version que libwebrtc, déjà dans
   `sion-gpui/Cargo.lock`).
2. **`sion-gpui/src/webrtc_log.rs` (nouveau)** : puits de logs WebRTC du
   processus, installé au démarrage avant toute initialisation vocale. Il
   reprend le filtre de Tauri et garde en plus les jalons du portail
   (`Desktop session requested`, `Initializing the session`, `Received sources
   signal`, etc.), qui ne contiennent pas tous « portal ». Les erreurs et
   avertissements restent tracés.
3. **Attente du sélecteur** : le rappel de capture journalise la première
   erreur temporaire puis toutes les 150 (`capture écran en attente de
   première image (N erreurs temporaires)`), et à 120 s sans image arrête le
   partage avec `VoiceCommand::ShareTimedOut` ; l'utilisateur reçoit la clé
   localisée `gpui.ui.share_selector_never_answered` au lieu du message
   générique d'annulation.
4. **Diagnostic** : `--check-portal-screencast` (dev) avec
   `SION_PORTAL_PROBE_SECONDS`, `SION_PORTAL_PROBE_THREADS`,
   `SION_PORTAL_PROBE_LOG` et `SION_PORTAL_NO_GLIB_LOOP` ; côté libwebrtc,
   `SION_CAPTURE_NO_GLIB_LOOP=1` coupe la boucle privée pour comparaison.
   `SION_PATCH.md` documente la limite du contexte privé et le rôle de la
   boucle globale côté application.

## Vérifications

- `bash build-scripts/run-gpui.sh --check` : vert.
- `bash build-scripts/run-gpui.sh --test -- --test-threads=1` : 168 tests OK,
  3 ignorés.
- `cargo check -p sion-client --lib` (dans `src-tauri`) : vert.
- `bash build-scripts/run-gpui.sh --build-only` : binaire produit.
- Sonde A/B ci-dessus, sur le binaire final, avec les deux réglages.

## Reste à valider par l'utilisateur

1. Relancer le binaire GPUI fraîchement construit (l'instance ouverte garde
   l'ancien code en mémoire).
2. Cliquer « Partager » : le sélecteur KDE doit s'ouvrir ; choisir un écran.
3. Vérifier qu'un pair reçoit l'image (la sonde prouve la réception locale
   d'une image PipeWire, pas l'encodage ni le transport vers un pair).
