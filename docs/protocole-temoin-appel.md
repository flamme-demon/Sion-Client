# Protocole du témoin de départ d'appel

Un participant qui coupe brutalement son PC est déconnecté de LiveKit en
quelques secondes (son de timeout), mais sa déclaration MatrixRTC
`org.matrix.msc3401.call.member` reste valable jusqu'à son expiration — environ
une heure. Les clients qui ne sont pas dans l'appel continuent donc à
l'afficher comme présent.

Personne d'autre que lui ne peut écrire sa clé d'état `call.member`. En
revanche, un autre membre du salon peut écrire **un événement d'état d'un autre
type à la même clé** : c'est le témoin de départ, `com.sion.call.left`.

Deux mécanismes coexistent depuis le 14 novembre :

- **Départ différé MSC4140**, quand le serveur l'annonce : le serveur écrit
  lui-même `{}` à notre clé 30 s après notre dernière relance. Aucun témoin
  n'est alors publié contre nous (voir la section MSC4140) ;
- **Témoin `com.sion.call.left`**, pour tous les autres cas : serveur sans
  MSC4140 (Continuwuity 26.9.1 déployé), participants dont le client n'a pas
  déposé de départ différé (Tauri installé, Element, autres implémentations).
Le témoin reste donc le filet de sécurité, il n'est pas désactivé
globalement.

## L'événement

| Champ | Valeur |
|---|---|
| `type` | `com.sion.call.left` |
| `state_key` | la clé d'état **exacte** de la déclaration visée : `_@b:serveur_APPAREIL_m.call` (ou `@b:serveur_APPAREIL_m.call` sur les versions de salon MSC3757/3779) |
| `sender` | le témoin (membre rejoint du salon, distinct de B) |
| `content.user_id` | B |
| `content.device_id` | l'appareil de B dont la déclaration est visée |
| `content.membership_ts` | horodatage de la jonction de la déclaration visée : `created_ts` s'il est présent, sinon `origin_server_ts` de l'événement `call.member` (même règle que la jonction dans `appels.rs`). **Informatif** : il est préservé à chaque renouvellement et ne sert plus à décider. |
| `content.left_ts` | heure serveur estimée de la coupure (décalage d'horloge du moteur, `maintenant_serveur`), prise à la réception de `ParticipantDisconnected` — pas après la lecture des déclarations |
| `content.reason` | `timeout`, `signal_close` ou `media_failure` |

Exemple :

```json
{
  "user_id": "@b:serveur",
  "device_id": "DESKTOP",
  "membership_ts": 1763000000000,
  "left_ts": 1763003600000,
  "reason": "timeout"
}
```

La clé d'état étant celle de B, le témoin **remplace** le témoin précédent pour
cet appareil ; il n'y a pas d'accumulation par déclaration.

## Départ différé MSC4140 (activation automatique)

[MSC4140](https://github.com/matrix-org/matrix-spec-proposals/pull/4140)
(fusionnée le 08/09/2026) permet au serveur d'écrire un événement à une date
future, avec un `delay_id` pour le relancer ou l'annuler. Sion s'en sert pour
son propre départ : plus besoin qu'un tiers publie un témoin.

**Activation.** À l'ouverture de session (connexion ou reprise), le moteur lit
`/_matrix/client/versions` et retient
`unstable_features["org.matrix.msc4140"]`. Journal, une fois par session :

```
[Sion][vocal] MSC4140 disponible=true|false
```

Rien d'autre n'est tenté quand c'est `false` : le modèle du témoin reste seul.
La détection est oubliée à la connexion suivante (autre serveur possible).

**Dépôt et forme des requêtes.** À chaque annonce (jonction, renouvellement,
mute, republication), le moteur dépose **avant** l'écriture de la déclaration —
comme Element Call — un état différé de **même type et même clé d'état** que
celle-ci, de contenu vide `{}`, avec un délai de **30 000 ms**. Deux formes de
requêtes coexistent sur le terrain ; la première est essayée, un 404
`M_UNRECOGNIZED` fait basculer sur la seconde (même stratégie que
`scheduleDelayedEvent` de matrix-js-sdk) :

| | Dépôt | Gestion |
|---|---|---|
| MSC actuelle (fusionnée, PR Continuwuity #1840) | `PUT /_matrix/client/unstable/org.matrix.msc4140/rooms/{salon}/delayed_event/{type}/{txn}` — corps `{delay_ms, state_key, content}` | `POST …/unstable/org.matrix.msc4140/delayed_events/{delay_id}/{action}` — corps `{}` |
| Première itération (Synapse, Element Call aujourd'hui) | `PUT /_matrix/client/v3/rooms/{salon}/state/{type}/{clé}?org.matrix.msc4140.delay={ms}` — corps `{}` | `POST …/unstable/org.matrix.msc4140/delayed_events/{delay_id}` — corps `{action}` |

`action` vaut `restart` (relance) ou `cancel` (départ propre) ; `send` existe
dans la MSC mais Sion ne l'emploie pas. Aucune clé de `/versions` ne distingue
les deux formes : c'est le 404 qui tranche, une seule fois par session.

**Cycle de vie** (`differe::Depot`, machine d'état pure) :

1. dépôt réussi → `delay_id` gardé, relance due dans 10 s ;
2. toutes les **10 s** tant qu'on est dans l'appel, `restart` repousse
   l'échéance : le différé de 30 s ne peut pas expirer pendant l'appel ;
3. `restart` répond 404 ou 409 (le serveur a déjà envoyé le différé — par
   exemple pendant une coupure réseau) → le `delay_id` est oublié, la
   déclaration est réécrite et un nouveau différé est déposé aussitôt ;
4. départ propre (`quitter_voix`, fermeture) → `cancel` (1,5 s au plus, pour
   ne pas retarder la fermeture), puis écriture normale du contenu vide comme
   avant. Si l'annulation échoue, le différé enverra `{}` 30 s plus tard : même
   résultat, sans dégât ;
5. échec passager (réseau, 429, 5xx) → nouvelle tentative 10 s plus tard
   (20 s, 30 s après plusieurs échecs). Refus définitif (`M_DELAY_TOO_LARGE`,
   403) ou deux formes inconnues → repli silencieux sur le modèle du témoin
   pour le reste de l'appel.

Aucune erreur MSC4140 ne fait échouer une jonction : tout est journalisé en
`warn` et le modèle actuel prend le relais.

**Marqueur.** Quand le dépôt a réussi, notre déclaration porte
`com.sion.delayed_leave: true` (champ absent sinon, jamais `false`). C'est ce
que lisent les autres clients Sion.

**Désactivation par participant (témoin).** Le client GPUI ne publie plus de
`com.sion.call.left` pour une déclaration qui porte
`com.sion.delayed_leave: true` : le serveur écrira le départ, un témoin en
plus masquerait une déclaration déjà condamnée. La décision est pure
(`call_witness::doit_temoigner`), appliquée après le délai de grâce et les
vérifications de reconnexion ; le cache local (`VoiceEvent::TemoinLocal`) garde
son effet immédiat pour l'affichage. La relecture `doit_publier` (ne pas
écraser un témoin plus récent) est inchangée. Une déclaration **sans** le
marqueur est traitée exactement comme avant.

**Droits.** Le différé porte le type et la clé de NOTRE déclaration : les
niveaux de pouvoir déjà nécessaires pour écrire `call.member` suffisent, aucune
ouverture de type n'est à faire.

**État au 14/11/2026.** Le serveur déployé (Continuwuity 26.9.1) n'annonce pas
`org.matrix.msc4140` : le chemin MSC4140 n'est donc pas actif en production. La
PR Continuwuity #1840 (« Add support for MSC4140 », forme dédiée + actions en
sous-chemin) n'est **pas fusionnée**. Rien n'a été joué contre un serveur
réel ; tout est couvert par des tests unitaires et un faux transport.

## Règle de lecture (moteur)

Une déclaration `call.member` est écartée si un témoin existe avec :

1. la même clé d'état exacte ;
2. `left_ts` **au moins aussi récent que l'`origin_server_ts` de la dernière
   écriture** de la déclaration (`ev.ts`, l'événement de déclaration courant).
   Si la déclaration a été réécrite après le témoin, elle est visible. Un
   `left_ts` absent ou illisible rend le témoin inoffensif ;
3. un `sender` distinct de l'utilisateur visé — on ne témoigne pas contre
   soi-même ;
4. un `sender` membre **rejoint** du salon (un compte parti ne peut plus
   masquer les autres) ;
5. si `content.user_id` est présent, il désigne la même personne que la
   déclaration.

`membership_ts` reste dans le contenu (diagnostic, compatibilité) mais n'entre
plus dans la décision. Il valait `created_ts`, préservé par le renouvellement
périodique **et par une reconnexion dans le même processus** : après une
coupure réseau de 20 s, B revenait avec le même `created_ts` et restait masqué
jusqu'à l'expiration (~1 h). L'`origin_server_ts` de la dernière écriture, lui,
change à chaque réécriture : une déclaration réécrite après le témoin reprend
le dessus immédiatement, une déclaration non réécrite reste masquée.

Implémentation : `appels::temoin_invalide` (pure) et `appels::participants`.
La synchro lit `com.sion.call.left` (`synchro::evenements_temoin`) et ne garde
que les témoins dont l'auteur est encore `join`. Une ligne
`[Sion][vocal] déclaration invalidée par témoin …` est journalisée une fois par
clé et par version de déclaration (`origin_ts`).

## Auto-réparation (client GPUI)

Le témoin visant SA PROPRE déclaration masque aussi la cible. Quand le client
GPUI est connecté à LiveKit et reçoit une synchro du salon vocal
(`CoeurMatrix::synchronisations_voix`), il relit sa déclaration
(`declarations_appel`, qui expose `origin_server_ts`) et les témoins du salon.
Si un `com.sion.call.left` porte **sa clé d'état exacte** et un `left_ts` >=
l'`origin_server_ts` de sa dernière écriture, il réécrit immédiatement sa
déclaration `m.call.member` par le même chemin que le renouvellement
périodique (`Etat::annoncer`, exposé par `CoeurMatrix::annoncer_voix`), sans
toucher aux clés média. La nouvelle écriture a un `origin_server_ts` >
`left_ts` : elle réapparaît partout.

La décision est pure (`call_witness::reparation_necessaire`), dédupliquée par
`left_ts` : une seule réécriture par témoin, même si l'état relu n'a pas encore
rattrapé la réécriture. Le traitement tourne dans le runtime Tokio du service
vocal, jamais dans un `cx.spawn` GPUI. Journal :
`[Sion][vocal] témoin contre moi, déclaration réécrite`.

## Écriture (client GPUI)

Seulement sur `RoomEvent::ParticipantDisconnected` avec
`DisconnectReason::ConnectionTimeout`, `SignalClose` ou `MediaFailure` — jamais
sur un départ normal (`Leave`) ni une éjection (`ParticipantRemoved`).

1. L'identité LiveKit `@b:serveur:APPAREIL` est décomposée en utilisateur +
   appareil.
2. Le moteur (`CoeurMatrix::declarations_appel`) rend la clé d'état,
   `membership_ts` (informatif) et `origin_server_ts` de la déclaration
   correspondante ; si plusieurs appareils, celui dont le `device_id`
   correspond à l'identité.
3. **Délai de grâce** : toute publication attend `GRACE_TEMOIN` (45 s) après
   la coupure. Si la même identité LiveKit — même user **et** même appareil —
   réapparaît (`RoomEvent::ParticipantConnected`) pendant ce délai, ou si la
   session vocale locale est quittée ou remplacée (génération changée), la
   publication est annulée. Un client brièvement coupé (20 s de réseau) revient
   donc sans laisser de témoin. Ce délai protège surtout les clients sans
   auto-réparation (Tauri installé, Element, anciens binaires) : sans lui, un
   témoin publié pendant une coupure de 20 s les masquerait jusqu'à leur
   prochain renouvellement périodique (~50 min). `left_ts` reste l'heure de la
   coupure, prise à la réception de `ParticipantDisconnected` — jamais l'heure
   de publication.
4. **Élection** : parmi les identités encore connectées et soi-même, celui dont
   le user id Matrix est le plus petit publie (à user id égal, le plus petit
   appareil), après les 45 s. Les autres attendent 10 s de plus
   (`ATTENTE_AUTRE_PUBLIEUR`), relisent l'état et ne publient que si aucun
   témoin n'existe ou si le leur est plus récent (`left_ts`).
5. **Publication** : elle passe par `CoeurMatrix::envoyer_etat`, depuis le
   runtime Tokio du service vocal — jamais depuis un `cx.spawn` GPUI (pas de
   reactor). L'attente et l'éventuelle annulation sont décidées par
   `call_witness::suite_apres_grace` (pure) et suivies par
   `call_witness::AttentesTemoin` (identité -> jeton d'annulation). Avant
   d'écrire, le client revérifie que l'identité n'est pas dans
   `room.remote_participants()` (voir « Garde de coupure locale »).
6. Un échec (403 de droits, réseau) est journalisé et bascule sur le cache
   local ; aucune erreur n'est montrée à l'utilisateur.

## Garde de coupure locale

Un témoin publié parce que **notre** connexion a sauté masque un participant
qui n'a jamais quitté l'appel. C'est l'incident du 15/11/2026 : coupure réseau
locale à 00:04, picsou « déconnecté » à 00:04:46 dans notre vue seulement,
témoin publié à 00:05:31 (`left_ts` de la coupure), puis `hors_matrix` à
00:05:41 — il était dans LiveKit, on l'entendait, mais sa déclaration était
invalidée.

Trois gardes, toutes décidées par des fonctions pures de `call_witness` :

1. **Événement de connexion local.** `Reconnecting`, `Reconnected`,
   `ConnectionStateChanged`, et `ConnectionQualityChanged` avec
   `ConnectionQuality::Lost` sur le participant local sont horodatés
   (horloge monotone). Aucun témoin n'est publié si un de ces événements est
   tombé dans `[coupure - 10 s, fin de grâce]`
   (`evenement_local_dans_fenetre`), et toutes les attentes en cours sont
   annulées (`AttentesTemoin::vider`).
2. **Signature « plusieurs pairs ensemble ».** Deux identités LiveKit
   distinctes qui disparaissent à moins de 3 s d'intervalle
   (`coupure_locale_signature`) ne sont pas deux départs réels : c'est notre
   lien au SFU. Aucune attente n'est ouverte et les attentes en cours sont
   annulées.
3. **Présence au terme de la grâce.** Juste avant publication, l'identité est
   relue dans `room.remote_participants()` — source de vérité directe, pas la
   map d'attente. Si elle est là (reprise de session sans nouveau
   `ParticipantConnected`), aucun témoin n'est écrit.

Journal explicite, une ligne par cas :

```
[Sion][vocal] LiveKit : reconnexion en cours (aucun témoin ne sera publié)
[Sion][vocal] 2 témoin(s) annulé(s) : plusieurs pairs partis ensemble (coupure locale probable)
[Sion][vocal] témoin non publié pour @picsou:sionchat.fr (1imSpFDuBW) : coupure locale de notre session LiveKit (reconnexion/reprise ou pairs partis ensemble)
[Sion][vocal] témoin non publié pour @picsou:sionchat.fr (1imSpFDuBW) : présent dans LiveKit à la fin de la grâce
```

## Resynchronisation après reprise LiveKit

Une reprise (`RoomEvent::Reconnected`) ne rejoue pas les
`ParticipantConnected` des pairs déjà présents dans le SFU. Le client
reconstruit donc `participants` depuis `room.remote_participants()`, annule
les attentes de témoin des identités présentes, oublie leurs déconnexions
récentes, puis publie l'état (`state.participants`, `reconnecting = false`) et
réannonce sa propre déclaration (`republier_voix`). Journal :

```
[Sion][vocal] LiveKit : session reprise, 2 pair(s) resynchronisé(s) depuis le SFU
```

## Rétractation automatique d'un faux témoin

Un témoin publié à tort (coupure locale, ou erreur d'un autre client) vise la
déclaration **actuelle** d'un participant qui est en fait dans LiveKit. Le
moteur ne peut pas le savoir, mais le client GPUI si :

- à chaque synchro vocale, et au plus toutes les 30 s, le client connecté au
  salon lit `declarations_appel` et les `com.sion.call.left` ;
- pour chaque déclaration d'un AUTRE participant dont l'identité exacte
  (`@utilisateur:serveur:APPAREIL`) est dans `room.remote_participants()`, un
  témoin de même clé d'état avec `left_ts >= origin_server_ts` est faux
  (`retractations_necessaires`, pure) ;
- même élection que la publication (`elu`, plus petit user id, puis plus petit
  appareil) : l'élu réécrit l'état `com.sion.call.left` de la même clé avec un
  contenu **sans `left_ts`** — `{"retracted": true, "retracted_ts": …,
  "retracted_by": …, "user_id": …, "device_id": …}`. Les autres attendent
  `ATTENTE_AUTRE_PUBLIEUR` (10 s) puis relisent : si le témoin a déjà disparu,
  ils n'écrivent rien (`temoin_encore_actif`) ;
- une seule écriture par témoin (`state_key -> left_ts`). Un nouveau témoin
  (nouveau `left_ts`) redéclenche.

La règle de lecture du moteur ignore déjà tout témoin sans `left_ts` lisible
(`temoin_invalide`) : `{}` et le contenu ci-dessus sont inoffensifs. Un client
Tauri, qui ne s'auto-répare pas, redevient donc correct sans redémarrage dès
qu'un client GPUI connecté au même appel rétracte le témoin. Journal :

```
[Sion][vocal] témoin rétracté pour @picsou:sionchat.fr (1imSpFDuBW) dans !salon:serveur
```

Le cache local (`VoiceEvent::TemoinOublie`) est purgé dans la même passe pour
que l'affichage cesse immédiatement de masquer le pair.

## Affichage dans l'appel (client GPUI)

Dans un salon où la session LiveKit est établie, le SFU fait foi. La liste des
occupants part de `room.voice_users` (Matrix), puis `voice_people` complète
avec chaque identité de `state.participants` qui n'y figure pas : nom et avatar
du membre du salon (`details.membres`), repli sur la partie locale de
l'identifiant. Un participant dont la déclaration `call.member` est invalidée
par un témoin — notamment un client Tauri, qui ne s'auto-répare pas — reste
donc affiché tant qu'il est dans LiveKit. Hors de l'appel, la liste Matrix et
le cache local restent seuls juges (rien ne permet de savoir qui est présent).

## Droits

`state_default` vaut 50 : sans ouverture, seul un modérateur pourrait publier le
témoin. Le type est donc ouvert au niveau 0, comme `com.sion.client_version` :

- à la création d'un salon, dans `power_level_content_override` (`events`) ;
- dans les salons existants, par `niveaux_avec_version_ouverte`, qui ouvre
  désormais les deux types et n'écrit que là où l'utilisateur a le droit de
  changer les niveaux. Le client Tauri l'appelle au démarrage ; le port GPUI
  l'appelle à l'établissement de la session (`Backend::watch`).

## Cache local de secours (GPUI)

Si le témoin n'a pas pu être publié, `Preferences.call_witnesses` garde
`(salon, state_key, user_id, device_id, membership_ts, left_ts)` ;
`membership_ts` n'est qu'informatif. La liste des occupants applique la même
éviction **hors** du salon où LiveKit est connecté (dans l'appel, la liste
LiveKit fait foi) : un témoin ne couvre un appareil que si son `left_ts` est au
moins aussi récent que l'`origin_server_ts` de la dernière écriture de la
déclaration (`AppareilVocal::origin_server_ts`). Un utilisateur ne disparaît
que si tous ses appareils déclarés sont couverts ; un autre appareil actif, ou
une déclaration réécrite après le témoin, le garde.

Le cache est effacé quand LiveKit revoit l'identité (`ParticipantConnected`),
quand la déclaration disparaît ou qu'elle est réécrite après le `left_ts` du
témoin. Il est borné à 200 entrées, les plus anciennes purgées.

## Journal des écarts

Quand la session LiveKit est connectée à un salon, chaque divergence entre la
liste Matrix et la liste LiveKit produit une ligne dédupliquée :

```
[Sion][vocal] écart Matrix/LiveKit fantomes=[@a:serveur] hors_matrix=[@c:serveur] salon=!s:serveur
```

`fantomes` : déclarés dans `call.member` sans pair LiveKit ; `hors_matrix` :
pairs LiveKit sans déclaration. L'utilisateur local est exclu des deux côtés.

## Limites

- **Fenêtre du départ différé** : un client tué net est retiré par le serveur
  au plus tard 30 s après sa dernière relance (la MSC autorise le serveur à
  envoyer jusqu'à 30 s après l'échéance). Les clients qui ignorent MSC4140 et
  le marqueur (Tauri installé, Element) affichent donc le participant jusqu'à
  ~1 min — bien moins qu'une heure, mais pas instantanément.
- **MSC4140 non actif en production** : Continuwuity 26.9.1 n'annonce pas la
  fonctionnalité. Le chemin est prêt, testé hors ligne seulement.
- **Abus** : tout membre rejoint peut masquer un autre participant jusqu'à sa
  prochaine déclaration (ou son expiration). Le témoin n'a pas de preuve
  cryptographique ; la prochaine déclaration de B rétablit la vérité.
- **Clients non portés** : les binaires dont le moteur n'intègre pas ce
  changement (Tauri v2.0.2 déjà installé, Element, autres implémentations
  MatrixRTC) ignorent ce type et continuent d'afficher le fantôme jusqu'à
  l'expiration. Le moteur partagé mis à jour, lui, applique la règle de
  lecture ; seul le port GPUI publie le témoin, s'auto-répare et **rétracte**
  les faux témoins des autres.
- **Auto-réparation GPUI seulement** : un client Tauri (ou ancien) reconnecté
  APRÈS le délai de grâce de 45 s (coupure plus longue) ne réécrit pas sa
  déclaration à la vue du témoin. Il reste masqué jusqu'à son prochain
  renouvellement périodique : la session vocale renouvelle quand la validité
  restante tombe sous `MARGE_RENOUVELLEMENT_MS` (10 min), vérifiée toutes les
  `VERIFICATION_VALIDITE_MS` (5 min), soit **~50 min après la dernière
  annonce** — sauf si un client GPUI connecté au même appel rétracte le
  témoin (la déclaration redevient visible pour tous, y compris ce client
  Tauri). Un changement de mute/sourdine ou « on ne m'entend pas »
  (`republier_voix`) réécrit aussi la déclaration, donc raccourcit l'attente.
  Une reconnexion complète (nouveau processus) produit une nouvelle écriture
  immédiate et lève l'éviction. Une coupure plus courte que 45 s ne publie
  désormais aucun témoin : elle est invisible pour tous les clients.
- **Non vérifié sur un vrai appel** : l'implémentation est couverte par des
  tests unitaires et des captures Xvfb ; aucun serveur réel ni coupure réseau
  réelle n'a été joué.
- **Aucun effet audio** : ni son ni changement de piste ; seule la liste des
  occupants est concernée.

## Tests

Moteur (`sion-matrix`, module `appels::tests` sauf mention) :
`differe::tests::detection_de_la_fonctionnalite`,
`differe::tests::chemins_du_format_actuel`,
`differe::tests::chemins_du_format_historique`,
`differe::tests::echappement_des_segments_de_chemin`,
`differe::tests::classement_des_reponses`,
`differe::tests::depot_puis_relance_toutes_les_dix_secondes`,
`differe::tests::format_inconnu_bascule_une_seule_fois`,
`differe::tests::refus_definitif_abandonne`,
`differe::tests::relance_404_redepose_et_efface_le_marqueur`,
`differe::tests::relance_5xx_reessaie_sans_abandonner`,
`differe::tests::depart_propre_annule_une_seule_fois`,
`differe::tests::transaction_unique_par_depot`,
`differe::tests::scenario_complet_avec_faux_serveur` (faux transport : dépôt,
relances, 404 puis redépôt, annulation),
`rtc::tests::marqueur_de_depart_differe_seulement_si_depose`,
`temoin_invalide_la_declaration_visee`,
`temoin_seulement_aussi_recent_que_la_declaration`,
`declaration_non_reecrite_apres_le_temoin_reste_masquee`,
`reconnexion_meme_jonction_declaration_reecrite_apres_le_temoin_est_visible`,
`temoin_sans_left_ts_est_ignore`,
`temoin_retracte_est_ignore`,
`un_temoin_ne_peut_pas_viser_sa_propre_declaration`,
`un_temoin_non_membre_du_salon_est_ignore`,
`un_temoin_d_un_autre_appareil_n_affecte_pas_celui_ci`,
`un_temoin_mal_forme_ou_mensonger_est_ignore`,
`ancien_format_memberships_et_temoin`, `seul_l_appareil_vise_disparait`,
`declarations_pour_le_temoin`, `rtc::tests::identite_aller_retour_avec_appareil`,
`salons::tests::un_fantome_temoigne_ne_compte_plus_comme_participant`,
`sion::tests::versions_et_droit_d_annonce`.

GPUI (`sion-gpui`, module `call_witness::tests`) :
`identite_livekit_se_decompose_en_utilisateur_et_appareil`,
`election_du_publieur_plus_petit_user_puis_appareil`,
`republication_seulement_si_absent_ou_plus_ancien`,
`temoin_seulement_pour_une_declaration_sans_depart_differe`,
`grace_ecoulee_publie_le_temoin`,
`reconnexion_pendant_la_grace_annule_la_publication`,
`sortie_de_l_appel_pendant_la_grace_annule_la_publication`,
`un_autre_appareil_du_meme_utilisateur_n_annule_pas_la_grace`,
`une_coupure_plus_recente_remplace_le_jeton_precedent`,
`cache_ajout_rafraichissement_et_borne`,
`cache_efface_a_la_reconnexion_et_par_appareil`,
`cache_ne_masque_pas_un_autre_appareil_actif`,
`cache_purge_quand_la_declaration_disparait_ou_change`,
`cache_purge_sur_reecriture_a_jonction_inchangee`,
`reparation_une_seule_fois_et_seulement_pour_sa_cle`,
`ligne_d_ecart_seulement_quand_les_listes_divergent`,
`deux_pairs_partis_ensemble_signent_une_coupure_locale`,
`un_evenement_de_connexion_local_bloque_le_temoin`,
`scenario_du_15_novembre_ne_publie_aucun_temoin`,
`vidage_des_attentes_sur_coupure_locale`,
`retractation_seulement_si_present_et_temoin_encore_actif`.

GPUI (`sion-gpui`, module `ui::navigation::tests`) :
`participant_livekit_masque_par_un_temoin_reste_affiche`, plus les cinq cas de
`keep_connected`.
