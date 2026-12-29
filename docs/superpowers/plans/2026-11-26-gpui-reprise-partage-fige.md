# Reprise d'un partage d'écran figé (GPUI) — plan d'implémentation

> **Pour les agents :** sous-skill requise : superpowers:executing-plans. Étapes
> en cases à cocher (`- [ ]`).

**But :** quand un partage d'écran distant que l'on regarde ne produit plus
aucune image décodée alors que l'émetteur le publie toujours, GPUI se
désabonne puis se réabonne tout seul, et le journal dit ce qui s'est passé.

**Origine :** incident du 26/11/2026 (11:23 → 11:44, heure locale). Narkow
(Tauri 2.0.2) recevait le partage Linux de @flamme : 4 images décodées en
20 min alors que l'émetteur poussait 30 im/s et un IDR toutes les 5 s.
Signature : `PacketBuffer is already at max size (2048)`, `NACK list full`,
`No decodable frame in 3 s`, `Target video delay is too large
(target_video_delay_ms=216671)`. Masquer/réafficher la vidéo
(`set_enabled(false/true)`) n'a rien débloqué ; seule une relance de Sion
(= nouvel abonnement) a rétabli l'image. Aucun client (Tauri, GPUI) ne
détecte ce cas.

**Architecture :** règles pures dans un module neuf `video_watchdog.rs`
(aucune dépendance LiveKit/GPUI, `Instant` injecté, testable sans attente).
`voice.rs` lui signale chaque image reçue par `video_pump`, l'interroge toutes
les 2 s depuis la boucle d'événements de la salle et exécute ses décisions
avec la mécanique d'abonnement existante (`mark_suspended_unsubscribe`,
`reconcile_videos`).

**Pile :** Rust, SDK LiveKit vendu (`sion-gpui/vendor/livekit`), tokio.

## Contraintes globales

- Ajout **GPUI seul**, hors parité (Tauri gelé, n'a pas cette reprise).
- Partages d'écran seulement : une clé `camera:` n'est jamais surveillée.
- Aucun changement visible dans l'UI : la tuile garde sa dernière image
  pendant la reprise, pas de `RemoveVideo`, pas de `VideoSuspended`, pas de
  clé de traduction (journaux en français, comme le reste de `voice.rs`).
- Seuils : silence `STALL_AFTER = 10 s` ; délai désabonnement → réabonnement
  `RESUBSCRIBE_GAP = 1 s` ; écart minimal entre deux reprises d'une même clé
  `BACKOFF = [10, 20, 40, 80, 120] s` (plafonné à 120 s) ; compteur remis à
  zéro après `HEALTHY_RESET = 30 s` d'images sans trou de plus de
  `HEALTHY_GAP = 2 s` ; cadence journalisée toutes les `RATE_WINDOW = 30 s`.
- Builds/tests uniquement via `bash build-scripts/run-gpui.sh --check` et
  `--test -- --test-threads=1`. Jamais de build/lancement qui touche
  l'instance de l'utilisateur. Pas de commit, pas de `git add -A`, pas de
  `git stash` : l'arbre contient les modifications de l'utilisateur, y
  compris dans `voice.rs`.

## Points de vigilance (revue)

1. Vidéo masquée par l'utilisateur (`is_enabled() == false`) ou piste muette :
   jamais de reprise, et pas de reprise immédiate au réaffichage (le délai
   repart du réaffichage).
2. Partage suspendu par le budget vidéo (pompe retirée par `reconcile_videos`)
   : l'entrée est oubliée, pas de reprise.
3. Images au compte-gouttes (Narkow : 1 image toutes les 158 à 482 s) : elles
   ne remettent pas le compteur à zéro.
4. Republication (nouveau SID) : repartir de zéro, sans hériter des essais de
   l'ancienne piste.
5. `TrackUnsubscribed` provoqué par la reprise : la clé reste listée et admise,
   donc protégée par le garde existant (`listed && admitted`) — vérifier qu'elle
   ne quitte pas le catalogue.

---

### Tâche 1 : module pur `video_watchdog.rs`

**Fichiers :**
- Créer : `sion-gpui/src/video_watchdog.rs` (règles + tests `#[cfg(test)]`)
- Modifier : `sion-gpui/src/main.rs` — `#[cfg(feature = "native-voice")] mod video_watchdog;`
  juste après `mod video_budget;` (ligne ~123)

**Interfaces produites :**

```rust
pub const STALL_AFTER: Duration;      // 10 s
pub const RESUBSCRIBE_GAP: Duration;  // 1 s
pub const BACKOFF: [Duration; 5];     // 10, 20, 40, 80, 120 s
pub const HEALTHY_RESET: Duration;    // 30 s
pub const HEALTHY_GAP: Duration;      // 2 s
pub const RATE_WINDOW: Duration;      // 30 s

#[derive(Clone, Debug, PartialEq)]
pub enum StallAction {
    Unsubscribe { key: String, attempt: u32, silent_for: Duration },
    Resubscribe { key: String, attempt: u32 },
    Rate { key: String, frames: u32, per_second: f32 },
}

#[derive(Default, Debug)]
pub struct StallWatchdog { /* HashMap<String, entrée> */ }

impl StallWatchdog {
    pub fn watch(&mut self, key: &str, sid: &str, now: Instant);
    pub fn frame(&mut self, key: &str, now: Instant) -> Option<u32>;
    pub fn set_eligible(&mut self, key: &str, eligible: bool, now: Instant);
    pub fn is_recovering(&self, key: &str) -> bool;
    pub fn keys(&self) -> Vec<String>;
    pub fn forget(&mut self, key: &str);
    pub fn clear(&mut self);
    pub fn poll(&mut self, now: Instant) -> Vec<StallAction>;
}
```

Règles (une entrée par clé : SID, armée depuis, dernière image, éligible,
essais faits, dernier essai, phase `Surveille | Desabonne { depuis } |
Reabonne { depuis }`, attente de la première image après reprise, fenêtre de
cadence, début de la période fluide) :

- `watch` : clé inconnue ou SID différent → entrée neuve (0 essai). Même SID
  (nouvelle pompe après une reprise) → garde les essais, le dernier essai et
  l'attente de première image, phase `Surveille`, réarme `armée depuis = now`,
  vide la fenêtre.
- `frame` : note l'image. Si l'écart avec l'image précédente dépasse
  `HEALTHY_GAP` (ou s'il n'y en avait pas), la période fluide repart de `now`.
  Si des essais ont eu lieu et que la période fluide atteint `HEALTHY_RESET`,
  remet essais et dernier essai à zéro. Renvoie `Some(essais)` pour la
  **première** image qui suit une reprise (une seule fois par reprise), sinon
  `None`. Clé inconnue → `None`.
- `set_eligible(false)` : l'entrée ne déclenche rien. Passage de `false` à
  `true` : réarme `armée depuis = now`.
- `poll` (pour chaque entrée) :
  - phase `Desabonne { depuis }` et `now - depuis >= RESUBSCRIBE_GAP` →
    `Resubscribe { key, attempt: essais }`, phase `Reabonne { depuis: now }`,
    `armée depuis = now`, attente de première image activée. Pas de condition
    d'éligibilité.
  - phase `Surveille` ou `Reabonne`, éligible, silence = `now - max(armée
    depuis, dernière image)` ≥ `STALL_AFTER`, et (aucun essai encore, ou
    `now - dernier essai >= BACKOFF[min(essais - 1, 4)]`) → essais += 1,
    dernier essai = `now`, phase `Desabonne { depuis: now }`, période fluide
    effacée, `Unsubscribe { key, attempt: essais, silent_for: silence }`.
    (`Reabonne` sans `watch` pendant 10 s = la pompe n'est jamais revenue :
    nouvelle reprise.)
  - toutes les `RATE_WINDOW` depuis le début de la fenêtre : entrée éligible
    en `Surveille` → `Rate { key, frames, per_second: frames / 30 }` ; dans
    tous les cas la fenêtre repart de `now`.
- `is_recovering` : vrai en phase `Desabonne` ou `Reabonne`.
- `clear` : vide tout (nouvel appel).

- [ ] **Étape 1 : écrire les tests** (dans `video_watchdog.rs`, base
  `let t0 = Instant::now();`, helper `s(n) = Duration::from_millis(n * 1000)`
  ou fractions explicites) :
  1. `aucune_reprise_avant_dix_secondes` : `watch` à t0 ; `poll(t0+9s)` vide ;
     `poll(t0+10s)` == `[Unsubscribe { attempt: 1, silent_for: 10 s }]`.
  2. `une_image_repousse_le_delai` : image à t0+5s ; `poll(t0+14s)` vide ;
     `poll(t0+15s)` contient `Unsubscribe { attempt: 1 }`.
  3. `reabonnement_apres_une_seconde` : après l'`Unsubscribe` de t0+10s,
     `poll(t0+10.5s)` vide ; `poll(t0+11s)` == `[Resubscribe { attempt: 1 }]`.
  4. `delai_croissant_entre_reprises` : silence total, `poll` chaque seconde
     de t0 à t0+600s, `watch(key, même sid, now)` à chaque `Resubscribe` ;
     instants des `Unsubscribe` == `[10, 21, 41, 81, 161, 281, 401, 521]` s,
     essais 1 à 8.
  5. `masquee_ne_declenche_rien` : `set_eligible(false)` à t0+1s ; `poll(t0+60s)`
     vide ; `set_eligible(true)` à t0+60s ; `poll(t0+69s)` vide ;
     `poll(t0+70s)` == `Unsubscribe { attempt: 1, silent_for: 10 s }`.
  6. `trente_secondes_fluides_remettent_a_zero` : reprise 1 (t0+10s / t0+11s),
     `watch` à t0+11s, images toutes les 0,5 s de t0+12s à t0+42s :
     `frame(t0+12s) == Some(1)`, les suivantes `None` ; silence ensuite ;
     le prochain `Unsubscribe` arrive à t0+52s avec `attempt: 1`.
  7. `images_au_compte_gouttes_ne_remettent_pas_a_zero` : reprise 1, `watch`,
     puis une image toutes les 5 s pendant 60 s, puis silence : le prochain
     `Unsubscribe` porte `attempt: 2`.
  8. `nouveau_sid_repart_de_zero` : reprise 1 sur le SID `A`, puis
     `watch(key, "B", now)` ; la reprise suivante porte `attempt: 1`.
  9. `cadence_toutes_les_trente_secondes` : 30 images/s pendant 30 s ;
     `poll(t0+30s)` contient `Rate { frames: 900, per_second: 30.0 }` et aucun
     `Unsubscribe`.
  10. `oubli` : `forget` → `poll` vide et `frame` renvoie `None` ; `clear`
      idem pour toutes les clés.
  11. `pompe_jamais_revenue` : `Resubscribe` à t0+11s sans `watch` ensuite ;
      `is_recovering` vrai à t0+15s ; `poll(t0+21s)` contient
      `Unsubscribe { attempt: 2 }`.
- [ ] **Étape 2 : vérifier l'échec**
  `bash build-scripts/run-gpui.sh --test -- --test-threads=1 video_watchdog`
  → échec de compilation ou tests en échec (module vide).
- [ ] **Étape 3 : implémenter** les règles ci-dessus.
- [ ] **Étape 4 : vérifier**
  `bash build-scripts/run-gpui.sh --test -- --test-threads=1 video_watchdog`
  → 11 tests `ok`.

### Tâche 2 : brancher la surveillance dans `voice.rs`

**Fichier :** `sion-gpui/src/voice.rs`

**Interfaces consommées :** celles de la tâche 1.

- [ ] **Étape 1 : champ du service.** `video_watchdog:
  Arc<Mutex<crate::video_watchdog::StallWatchdog>>` dans `VoiceService`
  (struct ~l. 684, initialisation ~l. 1055 à côté de `video`).
- [ ] **Étape 2 : armement et images.** Dans `reconcile_videos`, branche
  `SubscriptionCommand::Subscribe` (~l. 6127), juste après l'insertion de la
  pompe : si la clé ne commence pas par `camera:`, `watch(&key,
  &remote.sid().to_string(), Instant::now())`. Dans `video_pump` (~l. 6183),
  cloner l'`Arc` du chien de garde dans la tâche et, pour une clé non caméra,
  appeler `frame(&key, Instant::now())` juste après le test
  `mailbox.is_current` (avant la conversion) ; si `Some(n)`, une ligne
  `log::info!("[Sion][partage] réception de {key} rétablie après {n} reprise(s)")`.
- [ ] **Étape 3 : tick.** Dans la boucle d'événements (`event_task`,
  ~l. 4110) : `clear()` du chien de garde au démarrage de la tâche (nouvel
  appel), puis un `tokio::time::interval(Duration::from_secs(2))` en
  `MissedTickBehavior::Skip`, troisième branche du `tokio::select!` :
  `service.check_video_stalls(&event_room, &mut videos).await; continue;`.
- [ ] **Étape 4 : `async fn check_video_stalls(&self, room: &Room, videos: &mut VideoTasks)`.**
  1. Pour chaque clé de `keys()` : oublier si elle n'est ni dans `videos` ni
     `is_recovering`, ou si aucune publication vidéo de SID courant
     (`video_sid_is_current`) ne lui correspond. Sinon éligibilité =
     `is_enabled() && !is_muted()` de cette publication → `set_eligible`.
  2. `poll(Instant::now())` (verrou relâché avant tout `await`), puis pour
     chaque action :
     - `Unsubscribe` : statistiques au mieux — `RemoteTrack::Video(track)` de
       la publication, `tokio::time::timeout(1 s, track.get_stats())`, champs
       de l'`RtcStats::InboundRtp` vidéo : `frames_decoded`,
       `key_frames_decoded`, `packets_lost`, `nack_count`, `pli_count`,
       `freeze_count`, `bytes_received` (absents → `?`). Puis
       `log::warn!("[Sion][partage] réception figée de {key} : aucune image depuis {:.0} s (reprise {attempt}) ; décodées={} clés={} perdus={} nack={} pli={} gels={} octets={}")`,
       `self.mark_suspended_unsubscribe(&key)`, `publication.set_subscribed(false)`,
       `videos.remove(&key)`. Ne **pas** appeler `frames.remove`,
       `video_remove`, ni émettre `RemoveVideo`/`VideoSuspended`.
     - `Resubscribe` : `log::info!("[Sion][partage] réabonnement de {key} (reprise {attempt})")`
       puis `self.reconcile_videos(room, videos).await` — sa boucle autoritaire
       réabonne la clé toujours admise, et `TrackSubscribed` recrée la pompe,
       ce qui réarme le chien de garde (étape 2).
     - `Rate` : `log::info!("[Sion][partage] réception {key} : {per_second:.1} im/s ({frames} images en 30 s)")`.
- [ ] **Étape 5 : vérifier**
  `bash build-scripts/run-gpui.sh --check` → aucune erreur ; puis
  `bash build-scripts/run-gpui.sh --test -- --test-threads=1` → noter le total
  et nommer tout échec (comparer à une exécution sans les changements si un
  échec semble sans rapport).

### Tâche 3 : documentation

**Fichier :** `docs/parite-partage-ecran.md`, section « 5. Déjà fait côté GPUI »
(fin de liste, avant « Différence de fond avec Tauri »).

- [ ] Ajouter une entrée cochée : « Reprise d'un partage figé (ajout GPUI,
  hors parité) : sans image depuis 10 s sur un partage regardé, visible et non
  muet → désabonnement puis réabonnement 1 s après, reprises espacées de 10 à
  120 s, journal `[Sion][partage] réception figée … / réabonnement … / rétablie …`
  avec les statistiques WebRTC, et cadence reçue toutes les 30 s.
  `sion-gpui/src/video_watchdog.rs`. Incident du 26/11/2026 (Narkow). »

## Non couvert par ce plan

- Preuve en appel réel : demande un spectateur GPUI sur un lien qui perd des
  paquets. Les tests prouvent les règles, `--check` le branchement.
- Tauri (gelé) et les caméras.
- La cause du décrochage initial (perte massive à l'abonnement) reste ouverte.
