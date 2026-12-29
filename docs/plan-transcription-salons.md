# Salons de transcription éphémères — étude de faisabilité et contrat

> Étude **read-only** du 22/11/2026. Aucun code n'a été modifié.
> Versions examinées : **matrix-sdk 0.19.1** (`sion-gpui/Cargo.lock:5422`,
> `src-tauri/Cargo.lock:4401`), **Continuwuity 26.9.1** (tag `v26.9.1`,
> commit `046074b`, version déployée d'après `docs/protocole-temoin-appel.md` ;
> `main` 26.11.0-alpha.2 `14739ff` vérifiée par recoupement).
>
> **Conclusion courte** : le modèle « un salon chiffré, privé, caché, par
> session » est réalisable sur cette pile. Trois points sont structurants :
>
> 1. **Continuwuity ne sait pas supprimer/purger un salon** (26.9.1 et `main`
>    au 22/11/2026) et **interdit de redacter `m.room.create`**. La
>    « suppression » sera donc une **suppression de contenu + départ + forget**,
>    pas une purge serveur.
> 2. L'état dépouillé d'invitation contient bien `m.room.create` (obligatoire
>    depuis Matrix v1.16), mais **pas** un éventuel état
>    `com.sion.transcript.parent`. Pour que l'auto-acceptation puisse vérifier
>    le lien **avant** de rejoindre, il faut dupliquer le lien dans
>    `m.room.create.content` — Continuwuity 26.9.1 préserve les clés inconnues
>    de `creation_content`.
> 3. Le client actuel **accepte automatiquement toute invitation non-Espace**
>    (`synchro.rs:349-388`). Sans garde spécifique, un salon de transcription
>    serait rejoint aveuglément. Et un ancien client qui verrait un marqueur
>    `com.sion.transcript.session` v2 pourrait démarrer son ASR et republier
>    dans le salon vocal. Il faut donc un **nouveau type de marqueur v2** que
>    les anciens clients ignorent.

---

## 1. État actuel vérifié

### 1.1 Les événements de transcription

| Élément | Valeur | Preuve |
|---|---|---|
| Segment | `com.sion.transcript` `{text,t0,t1,session,v:1}` | `sion-gpui/src/transcription.rs:28-32`, `:92-100` |
| Cycle de vie | `com.sion.transcript.session` `{action:start\|end,id,ts,v:1}` | `sion-gpui/src/transcription.rs:31-32`, `:167-171` |
| Démarrage | `propose_transcript_session` publie le `start` dans le **salon vocal** | `sion-gpui/src/voice.rs:6645-6679` |
| Moteur | `Session::start` fige `room` = salon vocal et `session` | `sion-gpui/src/transcription.rs:243-280` |
| Envoi d'un segment | `core.envoyer_evenement(room, ...)` avec `room` = salon vocal | `sion-gpui/src/transcription.rs:281-303` |
| Fin | `end_session_request` publie `end` dans le salon vocal | `sion-gpui/src/transcription.rs:153-171` |
| Lecture historique | `historique_filtre(salon, types)` | `src-tauri/sion-matrix/src/fonctions_sion.rs:576-589` |
| Pagination | 50 pages max × 100 événements, filtre serveur + `m.room.encrypted` | `src-tauri/sion-matrix/src/fonctions_sion.rs:120-141` |
| Résumé | **local seulement**, jamais publié | `sion-gpui/src/ui/transcript_summary.rs:1-20`, `:401-512` ; `sion-gpui/src/inference.rs:111-129` |
| Affichage | événements `com.sion.*` relayés en direct, puis `rebuild` par salon | `src-tauri/sion-matrix/src/fonctions_sion.rs:91-110` ; `sion-gpui/src/ui/mod.rs:2443-2452` ; `sion-gpui/src/ui/transcripts.rs:255-398` |

Conséquences actuelles :

- tout membre du salon vocal peut lire les segments et les marqueurs, même
  sans avoir rejoint l'appel ;
- dans un salon chiffré, le serveur ne peut pas filtrer les événements : le
  client demande `m.room.encrypted` et déchiffre avant de filtrer. Les
  messages de chat chiffrés consomment donc la fenêtre de 50 × 100 ;
- le résumé n'est pas partagé entre participants ;
- il n'existe aucun droit d'accès plus fin que l'appartenance au salon vocal.

### 1.2 Le modèle de salon Sion

| Élément | Preuve |
|---|---|
| Création générique | `src-tauri/sion-matrix/src/gestion.rs:795-846` (`creer_salon_dans`) |
| `initial_state` : join rules | `gestion.rs:814-816` |
| `m.room.encryption` | `gestion.rs:829-831` |
| `power_level_content_override` | `gestion.rs:836-840` |
| `creation_content` avec `type` custom | **non fait** dans `creer_salon_dans` ; le motif existe dans `espaces.rs:33-48` (`m.space`) |
| Invitation | `gestion.rs:616-624` |
| Rejoindre | `gestion.rs:671-680` |
| Quitter | `gestion.rs:682-690` |
| Redaction d'un événement | `src-tauri/sion-matrix/src/emission.rs:98-104` |
| Envoi d'un événement custom | `src-tauri/sion-matrix/src/fonctions_sion.rs:443-451` |
| Envoi d'un état | `fonctions_sion.rs:453-462` |
| Lecture des états (y compris dépouillés) | `fonctions_sion.rs:465-479` |
| `forget` | **absent** du crate |

---

## 2. Capacités vérifiées

### 2.1 `sion-matrix` — ce qui existe, ce qui manque

| Capacité | État | Preuve / remarque |
|---|---|---|
| Créer un salon avec `creation_content` custom | ⚠️ partiel | `gestion.rs:799` n'expose pas `creation_content` ; motif à copier dans `espaces.rs:39` |
| Chiffrer dès la création | ✅ | `m.room.encryption` dans `initial_state`, `gestion.rs:829-831` |
| `join_rule: invite` | ✅ | `gestion.rs:815` |
| `history_visibility` | ✅ | `gestion.rs:816` (actuellement `shared`) |
| Inviter | ✅ | `gestion.rs:616-624` |
| Rejoindre une invitation | ✅ | `gestion.rs:671-680` ; `Room::join()` utilisé par `synchro.rs:369` |
| Quitter | ✅ | `gestion.rs:682-690` |
| Oublier (`forget`) | ❌ | aucun `Room::forget` dans `sion-matrix` |
| Redacter un événement | ✅ | `emission.rs:98-104` |
| Redacter en lot avec reprise | ❌ | seul l'unité existe |
| Envoyer un événement custom | ✅ | `fonctions_sion.rs:443-451` |
| Envoyer un état custom | ✅ | `fonctions_sion.rs:453-462` |
| Lire un état, même dépouillé | ✅ | `fonctions_sion.rs:465-479` (`RawAnySyncOrStrippedState`) |
| Lire tout l'historique d'un salon | ⚠️ | `historique_filtre` + `messages_filtres`, plafond 50 × 100 |
| Lister les salons rejoints | ✅ | `synchro.rs:59-60`, `:315` |
| Lire le `type` de `m.room.create` | ✅ | `synchro.rs:227-263` |
| Exposer ce type dans `Salon` | ❌ | `salons.rs:14-42` n'a pas de champ type/`is_transcript` |
| Détecter les invitations | ✅ | `client.invited_rooms()`, `synchro.rs:325-337` |
| Lire l'état dépouillé d'une invitation | ✅ | `etat_unique` sur `m.room.create`, `synchro.rs:325-327` |
| Lire l'invitant | ✅ | `invite_details`, utilisé `synchro.rs:358-366` |
| Auto-accepter seulement certains salons | ❌ | `synchro.rs:349-388` accepte **tout** salon non-Espace |
| Demander/recevoir une invitation de retardataire | ❌ | aucun événement de demande |
| Masquer un salon des listes | ❌ | `navigation.rs:292-325`, `unread.rs:34-36` |
| Muter les notifications d'un salon | ⚠️ | `definir_regle_push` existe (`fonctions_sion.rs:610-617`) mais n'est pas utilisé |

### 2.2 `matrix-sdk` 0.19.1 — APIs utiles

Références locales :
`~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/matrix-sdk-0.19.1/`.

| Besoin | API | Preuve |
|---|---|---|
| Créer un salon avec `creation_content` | `create_room::v3::Request.creation_content: Option<Raw<CreationContent>>` | `ruma-client-api-0.25.0/src/room/create_room.rs:51-54` |
| `type` custom | `CreationContent.room_type: Option<RoomType>` (`RoomType::_Custom`) | même fichier `:139-162` ; `ruma-common-0.20.0/src/room.rs:20-36` |
| `initial_state` | `Request.initial_state: Vec<Raw<AnyInitialStateEvent>>` | `:56-60` |
| Pouvoirs | `Request.power_level_content_override` | `:81-83` |
| Invitation | `Room::invite_user_by_id` | `matrix-sdk-0.19.1/src/room/mod.rs:2033-2046` |
| **Pas de `invite_room_state` dans la requête** | `invite_user::v3::Request` ne contient que `room_id` + `recipient` (`user_id`, `reason`) | `ruma-client-api-0.25.0/src/membership/invite_user.rs:36-44`, `:89-99` |
| Lire un état (y compris stripped) | `Room::get_state_event -> RawAnySyncOrStrippedState` | `matrix-sdk-0.19.1/src/room/mod.rs:1395-1408` |
| Type de salon | `Room::room_type() -> Option<RoomType>` | `matrix-sdk-base-0.19.1/src/room/mod.rs:169-171` |
| Visibilité d'historique | `Room::history_visibility()` | `matrix-sdk-base-0.19.1/src/room/mod.rs:351-359` |
| Join rule | `Room::join_rule()` | `matrix-sdk-base-0.19.1/src/room/mod.rs:369` |
| Détails d'invitation | `Room::invite_details() -> Invite { invitee, inviter_id, inviter }` | `matrix-sdk-0.19.1/src/room/mod.rs:3737-3765`, `:4825-4840` |
| Rejoindre | `Room::join()` | `:520-533` |
| Quitter | `Room::leave()` | `:471-520` |
| Oublier | `Room::forget()` (seulement `Left`/`Banned`) | `:3793-3820` |
| Redacter | `Room::redact(event_id, reason, txn_id)` | `:3428-3445` |
| Lire le fil | `Room::messages(MessagesOptions)` | `:612` |
| Invitations en attente | `Client::invited_rooms()` | `matrix-sdk-0.19.1/src/client/mod.rs:1453` |

### 2.3 Megolm et historique — réponse précise

| `history_visibility` | Ce que le serveur rend au nouveau venu | Clés Megolm | Verdict pour la transcription |
|---|---|---|---|
| `joined` | rien avant son `join` | le client ne partage pas les sessions antérieures ; MSC4268 refuse explicitement | **recommandé** : le retardataire voit à partir de son arrivée |
| `invited` | les événements depuis l'invitation | la fenêtre est courte (auto-acceptation immédiate) et le partage de clés aux invités n'est pas garanti | inutile ici |
| `shared` | tout l'historique | MSC4268 peut envoyer un « room key bundle » des clés passées, **si** l'invitant a une identité de signature croisée | donne tout l'historique au retardataire |
| `world_readable` | tout, même aux non-membres | hors sujet pour un salon privé | à éviter |

`invited` ne donne **pas** les clés des événements antérieurs à l'invitation :
le client n'a aucune session Megolm pour eux. Les événements envoyés entre
l'invitation et le `join` ne sont déchiffrables que si l'expéditeur partage
ses clés avec les invités, ce que le SDK ne garantit pas. Avec `joined`, un
retardataire à qui personne n'écrit après son arrivée ne reçoit aucune clé :
c'est normal, il n'y a rien de nouveau à lire.

Preuves :

- le SDK 0.19.1 implémente **MSC4268** (et non l'ancien MSC3061) :
  `matrix-sdk-0.19.1/src/room/shared_room_history.rs:19-120` ;
- le partage d'historique est **désactivé** si la visibilité est `joined` ou
  `invited` : `shared_room_history.rs:48-70` ;
- Sion active ce partage globalement :
  `src-tauri/sion-matrix/src/coeur.rs:295-297`
  (`with_enable_share_history_on_invite(true)`), et le SDK le met à `true` par
  défaut (`matrix-sdk/src/client/builder/mod.rs:179`) ;
- MSC4268 est entré dans la spec Matrix v1.19 :
  <https://matrix.org/blog/2026/07/08/matrix-v1.19-release/> ;
- MSC3061 est l'ancien mécanisme, remplacé :
  <https://github.com/matrix-org/matrix-spec-proposals/pull/3061>.

**Recommandation : `history_visibility: joined`.** Le retardataire ne voit que
ce qui est envoyé après son `join`. Si le produit veut offrir l'historique
complet, il faut passer à `shared` et accepter que MSC4268 partage les clés
passées — mais seulement aux appareils signés par l'identité de l'invitant, et
seulement si cette identité existe. Ce n'est pas le comportement par défaut
souhaité ici.

### 2.4 Continuwuity 26.9.1 — ce qui est vérifié

| Question | Réponse | Preuve |
|---|---|---|
| Création avec `type` custom | ✅ accepté et conservé | `src/api/client/room/create.rs:194-235` désérialise tout `creation_content` en `CanonicalJsonObject` ; aucune liste blanche de types |
| Clés inconnues dans `m.room.create` | ✅ conservées | même bloc : le JSON complet est réutilisé, puis `room_version`/`creator` ajoutés |
| `m.room.create` dans l'état d'invitation | ✅ inclus | `src/service/rooms/state/mod.rs:307-324` : `RoomCreate` est le premier type de `summary_stripped` |
| Autres états d'invitation | `join_rules`, `canonical_alias`, `name`, `avatar`, `member(invitant)`, `encryption`, `topic`, `member(invité)` | même liste `:314-324` |
| `com.sion.transcript.parent` dans l'état d'invitation | ❌ **non inclus** | la liste est fermée ; un type custom n'y figure pas |
| `history_visibility` dans l'état d'invitation | ❌ non inclus | même liste |
| `m.room.encryption` dans l'état d'invitation | ✅ inclus | `:321` |
| `history_visibility` par défaut à la création | `shared`, puis surchargé par `initial_state` | `create.rs:461` (défaut), `:515-545` (initial state) |
| Pouvoirs par défaut | `m.room.encryption`, `m.room.history_visibility`, `m.room.power_levels`, `m.room.server_acl`, `m.room.tombstone` forcés à 100 **avant** l'override | `create.rs:622-700` |
| Override des pouvoirs | ⚠️ sur 26.9.1, l'objet `events` fourni **remplace** l'objet `events` entier | `create.rs:667-675` : `power_levels_content[key] = value` sans fusion |
| Suppression/purge admin d'un salon | ❌ aucune commande | `src/admin/room/mod.rs:19-63` : `list`, `info`, `moderation`, `alias`, `directory`, `exists` ; pas de `delete`/`purge` |
| `ban-room` | ✅ mais ce n'est pas une suppression | `src/admin/room/moderation.rs:49-157` : bannit, éjecte les utilisateurs locaux, coupe la fédération ; les données restent |
| Redaction de `m.room.create` | ❌ interdite | `src/service/rooms/state_accessor/user_can.rs:20-33` |
| Politique de rétention `m.room.retention` / MSC1763 | ❌ aucune implémentation | `grep -rn "m.room.retention\|MSC1763\|retention" src docs` = **0 occurrence** |
| Limite de débit sur la redaction | ⚠️ aucun limiteur authentifié trouvé dans la route | `src/api/client/redact.rs:14-55` ; seul le limiteur **non authentifié par IP** existe (`src/api/router/auth.rs:436-445`) |
| Invitations bloquées aux non-admins | ⚠️ configuration possible | `block_non_admin_invites` (`src/core/config/mod.rs:2130-2136`), défaut `false` |
| Création de salon bloquée globalement | ⚠️ configuration possible | `allow_room_creation` vérifié dans `create.rs:69` |

**Ce que l'état d'invitation ne donne pas.** La spec Matrix v1.16 impose
`m.room.create` dans `invite_state` et dans `unsigned.invite_room_state` des
événements `m.room.member`, mais laisse le serveur libre d'inclure d'autres
types ; les clients ne doivent pas supposer leur présence :
<https://spec.matrix.org/latest/client-server-api/#stripped-state>.
Continuwuity 26.9.1 suit cette liste fermée. C'est pourquoi le lien parent
doit être **dans `m.room.create`** si l'on veut le vérifier avant le `join`.

### 2.5 Synthèse des manques

À ajouter côté `sion-matrix` :

1. `creer_salon_transcription(...)` avec `creation_content`, `initial_state`
   et `power_level_content_override` dédiés.
2. `lister_salons_transcription(parent)` : parcours des salons rejoints,
   lecture de `m.room.create`, filtrage par type + parent.
3. `marqueurs_transcription(voice_room)` : lecture des marqueurs v2.
4. `historique_session(session_room)` : segments + résumé + cycle de vie.
5. `oublier_salon(room)` : `leave` puis `forget`.
6. `rediger_evenements(room, ids, progression)` : boucle resumable.
7. `invitations()` / exposition des invitations et de leur état dépouillé,
   notamment les invitations de type transcription (le cœur ne peut pas
   décider seul, voir 3.4).
8. `regle_push_salon(room, mute)` : pose/retrait de la règle `dont_notify`.

À ajouter côté `sion-gpui` :

1. `is_transcript` (ou `room_type`) dans `Salon`.
2. Filtrage dans `sidebar_rooms`, `compte_dans_espace`, `compter`, et le
   contexte de notification.
3. Auto-acceptation des invitations de transcription (la règle 3.4 dépend de
   l'état vocal, qui vit dans GPUI, pas dans `sion-matrix`).
4. Mapping `session_room -> voice_room/session` pour les événements live.
5. `SegmentOrigin` avec `voice_room` + `session_room`.
6. Demande d'invitation pour les retardataires.
7. UI d'historique par salon de session + lecture legacy.
8. Suppression/retrait avec progression et reprise.

---

## 3. Contrat de protocole

### 3.1 Constantes

| Constante | Valeur |
|---|---|
| Type de salon | `com.sion.transcript` |
| Marqueur vocal v2 | `com.sion.transcript.session.v2` |
| Demande de join | `com.sion.transcript.request` |
| Lien d'état | `com.sion.transcript.parent` |
| Segment | `com.sion.transcript` |
| Résumé | `com.sion.transcript.summary` |
| Cycle de vie du salon de session | `com.sion.transcript.session` (v1, interne au salon) |
| Tombstone de session | `com.sion.transcript.deleted` (état) |

**Pourquoi un type de marqueur distinct (`…session.v2`) ?** Parce qu'un client
Sion ancien qui lit `com.sion.transcript.session` avec `action:start`
adopterait la session et démarrerait son ASR **dans le salon vocal**
(`transcription.rs:408-449`, `voice.rs:6662-6668`). Un type inconnu est ignoré
par l'ancien client : il ne voit ni le marqueur, ni la bannière, et ne
republie rien. C'est la seule protection propre en coexistence de versions.

### 3.2 Création du salon de session

Requête `createRoom` (les champs `creation_content` et `initial_state` sont
envoyés tels quels ; Continuwuity 26.9.1 les accepte) :

```json
{
  "name": "Transcription — 22/11/2026 14:32",
  "topic": "Session de transcription d'un appel vocal",
  "preset": "private_chat",
  "visibility": "private",
  "creation_content": {
    "type": "com.sion.transcript",
    "com.sion.transcript": {
      "v": 1,
      "parent": "!salon-vocal:serveur",
      "session": "3f0c9f7e-6a1e-4e2e-9d6f-2a7c1b5e8d10",
      "started_by": "@alice:serveur",
      "started_at": 1763812320000
    }
  },
  "initial_state": [
    {
      "type": "m.room.encryption",
      "state_key": "",
      "content": { "algorithm": "m.megolm.v1.aes-sha2" }
    },
    {
      "type": "m.room.history_visibility",
      "state_key": "",
      "content": { "history_visibility": "joined" }
    },
    {
      "type": "m.room.join_rules",
      "state_key": "",
      "content": { "join_rule": "invite" }
    },
    {
      "type": "m.room.guest_access",
      "state_key": "",
      "content": { "guest_access": "forbidden" }
    },
    {
      "type": "com.sion.transcript.parent",
      "state_key": "",
      "content": {
        "parent": "!salon-vocal:serveur",
        "session": "3f0c9f7e-6a1e-4e2e-9d6f-2a7c1b5e8d10",
        "v": 1
      }
    }
  ],
  "power_level_content_override": {
    "users": {
      "@alice:serveur": 100
    },
    "users_default": 0,
    "events_default": 0,
    "state_default": 50,
    "invite": 0,
    "kick": 50,
    "ban": 50,
    "redact": 50,
    "events": {
      "com.sion.transcript": 0,
      "com.sion.transcript.summary": 0,
      "com.sion.transcript.session": 0,
      "com.sion.transcript.parent": 100,
      "m.room.encryption": 100,
      "m.room.history_visibility": 100,
      "m.room.join_rules": 100,
      "m.room.guest_access": 100,
      "m.room.power_levels": 100,
      "m.room.server_acl": 100,
      "m.room.tombstone": 100,
      "m.room.canonical_alias": 100
    }
  }
}
```

Notes de sécurité :

- **Les `100` explicites sont obligatoires sur Continuwuity 26.9.1.** L'override
  remplace l'objet `events` au lieu de le fusionner (`create.rs:667-675`) : si
  on ne les remet pas, un modérateur à 50 pourrait modifier le chiffrement,
  la visibilité d'historique, les join rules ou les pouvoirs.
- `m.room.name`/`m.room.topic` restent à `state_default: 50` : un modérateur
  peut renommer, ce n'est pas un risque de fuite.
- **On ne peut pas interdire le chat par les power levels dans un salon
  chiffré** : le serveur ne voit que `m.room.encrypted`, donc un
  `m.room.message: 50` ne bloquerait pas un message chiffré. Le client doit
  simplement ignorer les `m.room.message` dans ce salon, et le salon est exclu
  des non-lus/notifications.
- `invite: 0` : **tout membre** peut inviter un retardataire. C'est le choix
  qui garde le système vivant si le starter quitte l'appel. Le risque est
  qu'un participant malveillant invite un tiers ; l'auto-acceptation du tiers
  ne se déclenchera que si l'invitant est encore dans l'appel, si le lien
  correspond **et** si le tiers a lui-même cliqué « Rejoindre » (critère 0 de
  3.4). Un client Matrix standard invité manuellement pourrait toutefois
  rejoindre et lire les **futurs** segments. Si ce risque n'est pas acceptable,
  passer `invite` à 50 et n'ajouter que le starter + les modérateurs du salon
  vocal à `users` (au prix de la dépendance à un modérateur en ligne).
- Le starter est à 100. Les modérateurs du salon vocal (PL ≥ 50) peuvent être
  ajoutés à 50 dans `users` pour garder une capacité de suppression si le
  starter part.
- `RoomPreset::PrivateChat` évite le preset public ; `visibility: private`
  évite l'annuaire.
- Ne pas mettre de texte sensible dans `name`/`topic` : ces états sont visibles
  du serveur et des invités.
- Les **états** (`m.room.create`, `com.sion.transcript.parent`,
  `com.sion.transcript.deleted`) ne sont pas chiffrés par le SDK dans la
  configuration actuelle : ils ne contiennent que des identifiants et des
  horodatages, jamais de texte de transcription. Les segments et le résumé sont
  des événements de timeline, donc chiffrés.

### 3.3 Événements

#### 3.3.1 Marqueur vocal v2 — démarrage

```json
{
  "type": "com.sion.transcript.session.v2",
  "content": {
    "action": "start",
    "id": "3f0c9f7e-6a1e-4e2e-9d6f-2a7c1b5e8d10",
    "ts": 1763812320000,
    "v": 1
  }
}
```

Pas de `room` : le salon n'existe pas encore. Pas de texte : « content-free »
au sens **aucun contenu de transcription**.

#### 3.3.2 Marqueur vocal v2 — lien

```json
{
  "type": "com.sion.transcript.session.v2",
  "content": {
    "action": "link",
    "id": "3f0c9f7e-6a1e-4e2e-9d6f-2a7c1b5e8d10",
    "room": "!session:serveur",
    "parent": "!salon-vocal:serveur",
    "ts": 1763812321500,
    "v": 1
  }
}
```

Le `link` est **autoritaire** : c'est lui qui définit le salon de session
courant. Premier `link` par `(origin_server_ts, event_id)` gagne.

#### 3.3.3 Marqueur vocal v2 — fin

```json
{
  "type": "com.sion.transcript.session.v2",
  "content": {
    "action": "end",
    "id": "3f0c9f7e-6a1e-4e2e-9d6f-2a7c1b5e8d10",
    "room": "!session:serveur",
    "reason": "superseded",
    "ts": 1763815920000,
    "v": 1
  }
}
```

`reason` est optionnel (`superseded`, `deleted`, `call_ended`) ; il ne contient
aucun texte de transcription.

#### 3.3.4 Demande de join d'un retardataire

```json
{
  "type": "com.sion.transcript.request",
  "content": {
    "action": "join",
    "id": "3f0c9f7e-6a1e-4e2e-9d6f-2a7c1b5e8d10",
    "room": "!session:serveur",
    "ts": 1763814000000,
    "v": 1
  }
}
```

Émis dans le **salon vocal**. Tout membre du salon de session qui est encore
dans l'appel peut y répondre par une invitation. L'événement ne contient que
des identifiants et un horodatage, aucun texte.

#### 3.3.5 État de lien dans le salon de session

```json
{
  "type": "com.sion.transcript.parent",
  "state_key": "",
  "content": {
    "parent": "!salon-vocal:serveur",
    "session": "3f0c9f7e-6a1e-4e2e-9d6f-2a7c1b5e8d10",
    "v": 1
  }
}
```

Redondant avec `m.room.create` pour les invités, mais lisible par les membres
et utile pour l'historique/les contrôles après `join`.

#### 3.3.6 Segment

```json
{
  "type": "com.sion.transcript",
  "content": {
    "text": "Bonjour, on commence.",
    "t0": 1200,
    "t1": 3450,
    "session": "3f0c9f7e-6a1e-4e2e-9d6f-2a7c1b5e8d10",
    "v": 1
  }
}
```

Émis dans le **salon de session**, chiffré par le SDK. Le type et le payload
sont identiques à aujourd'hui (`transcription.rs:92-100`), seul le salon
change.

#### 3.3.7 Résumé

```json
{
  "type": "com.sion.transcript.summary",
  "content": {
    "session": "3f0c9f7e-6a1e-4e2e-9d6f-2a7c1b5e8d10",
    "text": "## Décisions\n- ...",
    "model": "whisper-small",
    "lang": "fr",
    "complete": true,
    "from_ts": 1763812320000,
    "to_ts": 1763815920000,
    "generated_at": 1763816000000,
    "v": 1
  }
}
```

Émis dans le salon de session. `complete: false` couvre un retardataire qui
n'a pas le corpus complet ; l'UI doit l'afficher comme partiel. Taille : un
événement Matrix fait au plus ~64 Kio ; plafonner le texte (≈ 32 Kio) et
mettre `truncated: true` plutôt que de dépasser.

#### 3.3.8 Fin dans le salon de session

```json
{
  "type": "com.sion.transcript.session",
  "content": {
    "action": "end",
    "id": "3f0c9f7e-6a1e-4e2e-9d6f-2a7c1b5e8d10",
    "ts": 1763815920000,
    "v": 1
  }
}
```

Pour que le salon de session ait son propre marqueur de fin, même si les
marqueurs vocaux v2 sont la source de vérité pour le moteur.

#### 3.3.9 Tombstone de suppression

```json
{
  "type": "com.sion.transcript.deleted",
  "state_key": "",
  "content": {
    "deleted_at": 1763817000000,
    "by": "@alice:serveur",
    "v": 1
  }
}
```

État (pas un message), posé par un modérateur (PL ≥ 50). Les clients qui le
voient quittent et oublient le salon ; les clients hors ligne le voient à la
prochaine synchro.

### 3.4 Règle d'auto-acceptation

À l'arrivée d'une invitation (`client.invited_rooms()`), **avant** la règle
générique `synchro.rs:349-388` :

```text
0. Le client doit avoir une demande locale en attente pour ce couple
   (session, room), émise par le clic « Rejoindre » et non expirée
   (par exemple 10 min). Sinon : refuser, même si le reste est valide.
1. Lire m.room.create (get_state_event, état dépouillé accepté).
2. Refuser si content.type != "com.sion.transcript".
3. Lire content["com.sion.transcript"] :
   - v == 1 ;
   - parent == voix.room (le salon vocal où JE suis actuellement) ;
   - session == l'id de session liée active de ce salon vocal ;
   - la session n'a pas déjà de `end` v2.
4. Refuser si m.room.encryption absent ou algorithme != m.megolm.v1.aes-sha2.
4b. Si m.room.join_rules est présent dans l'état d'invitation, refuser s'il
    n'est pas "invite" (Continuwuity l'inclut).
5. invite_details().inviter_id :
   - doit être membre "join" du salon vocal parent ;
   - doit être dans les participants LiveKit (SFU) si la session vocale est
     connectée, sinon dans voix.participants (m.call.member / voice_users).
6. Si tout est vrai : Room::join().
7. Après join :
   - relire com.sion.transcript.parent ; parent et session doivent correspondre ;
   - relire history_visibility ; doit être "joined" ;
   - relire join_rule ; doit être "invite" ;
   - relire latest_encryption_state().is_encrypted() ; doit être vrai.
8. Si l'une des vérifications post-join échoue : leave() puis forget().
9. Si une vérification pré-join échoue : refuser l'invitation (leave), ne pas
   afficher le salon, journaliser.
```

Points importants :

- **Le critère 0 est la garde de consentement.** Sans lui, un membre
  malveillant pourrait inviter un participant de l'appel qui n'a jamais cliqué
  « Rejoindre » ; son client auto-accepterait. La demande locale doit être
  persistée (ou réémise après redémarrage) pour que l'invitation qui arrive
  après un redémarrage soit acceptée.
- **Où appliquer la règle ?** Les critères 3 et 5 dépendent de l'état vocal
  (`voice.room`, `voice_users`), qui vit dans `sion-gpui`, pas dans
  `sion-matrix`. Le cœur doit donc **exclure les salons de type
  `com.sion.transcript` de l'auto-acceptation générique** et exposer leurs
  invitations ; c'est `sion-gpui` qui applique la règle ci-dessus, puis appelle
  `join` ou `leave`. Sans cette séparation, le cœur rejoindrait aveuglément
  avant que GPUI puisse vérifier.
- `history_visibility` **n'est pas** dans l'état d'invitation Continuwuity :
  elle ne peut être vérifiée qu'après le `join`. C'est acceptable : on ne
  publie rien avant la vérification post-join. Attendre que l'état soit
  synchronisé (ou relire `get_state_event`) ; si la valeur reste inconnue,
  traiter comme un échec (leave/forget).
- L'invitant peut avoir quitté l'appel entre l'invitation et la réception :
  dans ce cas le critère 5 échoue et l'invitation est refusée. Le demandeur
  peut réémettre `com.sion.transcript.request` ; un autre participant répondra.
- Le `parent` lu dans `m.room.create` est la seule source **pré-join** du lien.
  C'est pour cela que le doublon dans `creation_content` est obligatoire.
  Le `link` doit être publié **avant** la première invitation : sinon le
  destinataire ne peut pas vérifier `session == session liée active`.
- Cette clé `com.sion.transcript` dans `m.room.create` est une **extension non
  standard** : elle est vérifiée sur Continuwuity 26.9.1, qui conserve tout le
  JSON de `creation_content`. Sur un autre serveur qui perdrait les clés
  inconnues, l'auto-acceptation doit refuser et le flux retombe sur le legacy
  (7.6).
- `Room::room_type()` existe et peut servir de raccourci, mais la lecture brute
  de `m.room.create` est plus fiable pour les salons invités (le `RoomInfo`
  peut être en retard).

### 3.5 Pouvoirs — justification

| Pouvoir | Valeur | Pourquoi |
|---|---|---|
| `users_default` | 0 | un participant ordinaire ne modère pas |
| `events_default` | 0 | il peut envoyer segments et demandes |
| `state_default` | 50 | un modérateur peut poser le tombstone, renommer |
| `invite` | 0 | n'importe quel membre peut inviter un retardataire |
| `kick` | 50 | un modérateur peut sortir un participant qui ne part pas |
| `ban` | 50 | idem, avec blocage |
| `redact` | 50 | un modérateur peut supprimer les événements des autres ; chacun peut redacter les siens (Continuwuity autorise la redaction de ses propres événements via `events_default: 0`) |
| `com.sion.transcript.parent` | 100 | le lien ne doit pas être modifiable par un modérateur |
| `m.room.encryption`, `m.room.history_visibility`, `m.room.join_rules`, `m.room.guest_access`, `m.room.power_levels`, `m.room.server_acl`, `m.room.tombstone`, `m.room.canonical_alias` | 100 | empêcher l'ouverture du salon, la désactivation du chiffrement ou l'élévation de privilèges |

La redaction de ses propres événements est bien couverte par
`events_default: 0` : Continuwuity vérifie `user_can_redact_own_event`, qui
utilise `events_default`/`m.room.redaction` (ruma-events
`RoomPowerLevels::user_can_redact_own_event`, `power_levels.rs:703-712`).

### 3.6 Visibilité et clés — recommandation

- `history_visibility: joined`.
- `m.room.encryption: m.megolm.v1.aes-sha2`.
- MSC4268 restera **sans effet** pour ces salons tant que `history_visibility`
  est `joined`, même si `with_enable_share_history_on_invite(true)` est global.
- Le retardataire reçoit les clés des **nouveaux** événements après son
  `join`. Les premiers segments peuvent être indéchiffrables tant que le
  client expéditeur n'a pas vu l'adhésion (course de synchro) ; l'UI doit
  afficher un état « déverrouillage… » et laisser le re-déchiffreur faire son
  travail, pas considérer le segment comme perdu.
- Les clés sont partagées avec **tous les appareils** des membres :
  `CollectStrategy::AllDevices` est le défaut du SDK
  (`matrix-sdk-crypto-0.19.1/src/session_manager/group_sessions/share_strategy.rs:43-53`)
  et Sion ne le surcharge pas (`coeur.rs:286-298`). Un appareil non vérifié
  d'un participant peut donc lire les futurs segments. Le seul levier global
  est `with_room_key_recipient_strategy(CollectStrategy::IdentityBasedStrategy)`
  (`matrix-sdk/src/client/builder/mod.rs:557`), mais il changerait **tous** les
  salons chiffrés, pas seulement les transcriptions.

---

## 4. Flux par étape

### 4.1 Démarrage et élection du créateur

1. Le client armé publie `com.sion.transcript.session.v2` `action:"start"`
   dans le salon vocal (`voice.rs:6645-6679` remplacé).
2. Il attend un court délai d'élection (≈ 1,5 s), puis relit les marqueurs v2
   récents du salon vocal.
3. Le **plus ancien** `start` actif au sens `(origin_server_ts, event_id)`
   gagne (même logique de départage que `Sessions::adopt_start`,
   `transcription.rs:418-439`, mais pour les v2 on utilise l'horodatage serveur
   de l'écho, pas le `ts` client). Si le mien gagne, je crée le salon ; sinon
   j'attends le `link`.
4. Création du salon (section 3.2), puis publication du `link` dans le salon
   vocal. Après `createRoom`, attendre que `latest_encryption_state()` soit
   `Encrypted` (ou lire `m.room.encryption`) avant d'ouvrir `publish_allowed` :
   sinon les premiers segments pourraient partir en clair dans un salon que le
   client croit encore non chiffré.
5. Si aucun `link` n'apparaît après ≈ 10 s, le prochain `start` le plus ancien
   crée le salon à son tour (repli). Le premier `link` publié par
   `(origin_server_ts, event_id)` est autoritaire ; les autres créateurs
   publient un `end` pour leur propre id et abandonnent leur salon
   (redaction/leave/forget).
6. Le `start` d'un id non lié est ignoré dès qu'un `link` existe. Le client
   perdant envoie `end` (`reason: "superseded"`) pour ne pas laisser une
   session active fantôme.
7. Le gagnant démarre l'ASR avec `SegmentOrigin { voice_room, session_room,
   session }` ; les segments partent dans le salon de session. Le moteur ne
   démarre **pas** sur le seul `start` : `engine_should_run` doit exiger un
   `session_room` lié pour une session v2, sinon un segment partirait avant
   que le salon existe.

Pourquoi ne pas se contenter du « plus ancien start gagne » actuel ? Parce que
deux clients peuvent créer deux salons avant de voir le `start` de l'autre.
L'élection par le plus ancien `start` réduit la fenêtre ; le `link` autoritaire
tranche les cas restants. Le survivant nettoie son doublon.

### 4.2 Rejoindre (participant présent au démarrage)

1. Le client voit le `link` dans le salon vocal et affiche la bannière
   « X transcrit cet appel — Rejoindre ».
2. Au clic, il publie `com.sion.transcript.request` dans le salon vocal.
3. Tout membre du salon de session encore dans l'appel voit la demande,
   vérifie que l'émetteur est bien un participant courant (LiveKit si connecté,
   sinon `voice_users`) et que la session n'est pas terminée, puis appelle
   `invite_user_by_id`. Une seule invitation par `(session, user)` ; une
   invitation déjà en attente est un succès idempotent.
4. Le demandeur reçoit l'invitation, applique la règle 3.4, rejoint.
5. Il démarre son ASR avec le même `session_room`/`session` et lit l'historique
   du salon de session à partir de son `join` (`history_visibility: joined`).
6. L'UI affiche « Tu as rejoint à HH:MM ; les échanges précédents ne sont pas
   disponibles. »

### 4.3 Retardataire

Même flux que 4.2, déclenché par la bannière vue en direct ou dans l'historique
du salon vocal. Le `request` est le seul mécanisme : aucun membre du salon de
session n'invite spontanément. Si personne ne répond (tous hors ligne), la
demande reste dans le salon vocal ; le prochain membre en ligne la verra et
invitera. L'UI affiche « En attente d'un participant… » et réémet avec backoff
(par exemple 5 s, 15 s, 45 s), sans spam.

À l'entrée en vocal, réévaluer aussi les invitations de transcription en
attente : une invitation reçue avant de rejoindre l'appel peut devenir valide
une fois `voice.room` et `voice_users` connus.

### 4.4 Segment

1. Le moteur ASR local produit une ligne `segment`.
2. `outgoing_segment` construit le payload v1
   (`transcription.rs:68-104`) avec `session_room` comme destination.
3. `Session::start` appelle `core.envoyer_evenement(session_room, ...)`
   (`transcription.rs:281-303`) ; le SDK chiffre.
4. Le relais `com.sion.*` (`fonctions_sion.rs:91-110`) pousse l'événement à
   l'UI ; `Event::Sion` le range dans le cache du **salon de session**
   (`ui/mod.rs:2443-2452`), pas dans celui du salon vocal.
5. L'UI mappe `session_room -> (voice_room, session)` et l'affiche dans le
   volet Transcription. Le salon vocal ne reçoit aucun segment.

### 4.5 Résumé

1. Après la fin (ou pendant), un participant clique « Résumer ».
2. Le corpus est construit depuis les segments déchiffrés de la session
   (`ui/transcripts.rs:608-638`), avec la cible `{account, session_room,
   session}`.
3. La génération locale existante est réutilisée
   (`ui/transcript_summary.rs:401-512`, `inference.rs:111-129`).
4. Le résultat est publié dans le salon de session en
   `com.sion.transcript.summary` (section 3.3.7).
5. Les autres membres le lisent ; l'UI affiche le résumé `complete: true` s'il
   existe, sinon le plus récent. Un résumé `complete: false` porte un badge
   « partiel ».
6. Aucun `m.room.message` n'est créé : le résumé ne doit jamais apparaître
   dans le chat.
7. Un retardataire qui rejoint **après** la publication du résumé ne le voit
   pas (`history_visibility: joined`). Il peut générer un résumé partiel
   (`complete: false`) ou demander au starter de le republier.

### 4.6 Fin

1. Le starter (ou tout participant) clique « Terminer pour tous ».
2. `end_session_request` produit le `end` v2 pour le salon vocal et un `end`
   v1 pour le salon de session.
3. Le `end` vocal est publié ; tous les clients `absorb` et arrêtent leur ASR
   (`voice.rs:2419-2466`).
4. Le salon de session reste rejoint : l'historique et le résumé restent
   lisibles. Il n'est pas automatiquement quitté.

### 4.7 Historique

À l'ouverture du volet Transcription pour un salon vocal :

1. `sion-matrix` liste les salons rejoints, garde ceux dont
   `m.room.create.type == "com.sion.transcript"` et dont
   `content["com.sion.transcript"].parent == voice_room`. Si les clés custom
   de `m.room.create` manquent (serveur qui les a perdues), lire l'état
   `com.sion.transcript.parent` du salon rejoint.
2. Il lit les marqueurs v2 du salon vocal pour identifier la session active et
   son `session_room`.
3. Il lit l'historique du salon de session **à la sélection** (pas pour toute
   la liste) : `com.sion.transcript`, `com.sion.transcript.summary`,
   `com.sion.transcript.session` ; cache par `session_room`.
4. L'UI affiche la liste triée par `started_at` décroissant ; la session
   active est en tête. Sélectionner une session charge son corpus.
5. Les sessions dont le salon a été quitté/oublié ne sont plus listées : c'est
   cohérent avec « retirer ma participation ».

### 4.8 Legacy (sessions dans le salon vocal)

1. Lire `com.sion.transcript` + `com.sion.transcript.session` **v1** dans le
   salon vocal.
2. Filtrer les marqueurs v2 (type distinct, donc absents de cette requête).
3. Reconstruire avec `rebuild` (`ui/transcripts.rs:255-398`) et afficher en
   **lecture seule**, avec un badge « Ancienne session ».
4. Aucun nouveau segment n'est jamais publié dans le salon vocal pour une
   session v2. Si une session v2 est active/liée, les `start` v1 sont ignorés
   (le legacy ne sert qu'à l'historique) : sinon un ancien client ferait
   basculer le moteur dans le salon vocal.
5. Le salon vocal ne contient plus que des marqueurs v2 : la fenêtre
   50 × 100 n'est plus consommée par les segments, et l'historique legacy
   reste petit.

### 4.9 Retrait et suppression

#### « Retirer ma participation »

1. Le client liste les événements du salon de session.
2. Il redacte uniquement les événements dont il est l'expéditeur
   (`com.sion.transcript`, `com.sion.transcript.summary`, `m.room.message`
   éventuel).
3. Il quitte le salon (`leave`) puis l'oublie (`forget`).
4. Les autres membres voient des événements redacted ; l'UI les masque.
5. Si l'utilisateur est le starter, la session continue ; la bannière ne doit
   plus prétendre que le starter est le seul transcripteur (voir 7.1).

#### « Supprimer la session » (modérateur PL ≥ 50)

1. Poser `com.sion.transcript.deleted` (état) dans le salon de session.
2. Les clients qui le voient arrêtent l'ASR, quittent et oublient.
3. Le modérateur énumère les événements de contenu
   (`com.sion.transcript`, `com.sion.transcript.summary`,
   `com.sion.transcript.session`, `m.room.message` éventuel) et les redacte
   un par un.
4. Après un délai de grâce, il kick les membres restants (PL 50) ; les
   clients hors ligne sont ainsi sortis sans dépendre de leur coopération.
   Un membre à 100 (le starter) ne peut pas être kické par un modérateur à
   50 : il doit quitter de lui-même, ou le starter doit coopérer.
5. Il quitte et oublie le salon à son tour.
6. Les marqueurs v2 du salon vocal peuvent être redacted par leur expéditeur
   ou un modérateur du salon vocal ; sinon ils restent (sans contenu) jusqu'à
   la fin de la session.

**Limites dures** : le salon de session reste dans la base du serveur
(`m.room.create` ne peut pas être redacted — Continuwuity
`user_can_redact` `user_can.rs:20-33`), et aucune purge admin n'existe. La
suppression est donc une **suppression de contenu côté client/serveur Matrix**,
pas une suppression physique. Les clés Megolm déjà distribuées ne sont pas
révoquées : un membre qui a déjà les clés peut déchiffrer ce qu'il a en cache.
Il faut le dire dans l'UI (« supprime le contenu du serveur et des clients
Sion ; ne peut pas effacer les copies déjà déchiffrées »).

Autre limite : avec `history_visibility: joined`, un modérateur qui a rejoint
**après** le début ne voit pas les événements antérieurs et ne peut donc pas
les redacter. La suppression complète doit être faite par le starter (ou un
membre présent depuis le début). Les alternatives sont `shared` (mais MSC4268
peut alors partager l'historique) ou une liste d'ids fournie par un membre
ancien (non fiable si ce membre est hors ligne).

#### Algorithme de reprise de la suppression

1. Au démarrage de l'opération, lire le fil du salon de session et extraire
   les `event_id` des types de contenu ; écrire la file `{room, mode, pending,
   done}` dans un fichier JSON du dossier de données.
2. Traiter la file **séquentiellement** : un `Room::redact` à la fois.
3. Après chaque succès, retirer l'id de `pending`, l'ajouter à `done`, et
   réécrire le fichier (ou un journal append-only) avant le suivant.
4. Sur `429`, lire `retry_after_ms`, attendre, réessayer le même id (backoff
   exponentiel si absent). Sur `5xx`/réseau, même logique.
5. Sur `403`, arrêter et laisser la file intacte : l'utilisateur n'a plus le
   droit de redacter (ou le serveur l'interdit, par exemple `m.room.create`).
6. Sur `404` (événement déjà absent/redacted), considérer comme fait.
7. Au redémarrage, recharger la file, relire le fil pour retirer les ids déjà
   redacted (`unsigned.redacted_because`) et reprendre.
8. Ne jamais mettre de texte de transcription dans le fichier de reprise :
   uniquement des ids, le salon, le mode et le curseur.

---

## 5. Points d'accroche dans le code

### 5.1 `sion-matrix`

| Ajout | Emplacement / modèle |
|---|---|
| `creer_salon_transcription` | copier `creer_salon_dans` (`gestion.rs:799-846`) + `creation_content` de `espaces.rs:39` ; envoyer le `creation_content` en `Raw::from_json_string`, pas via `CreationContent` typé, pour conserver la clé `com.sion.transcript` |
| `lister_salons_transcription` | `client.joined_rooms()` (`synchro.rs:59-60`) + `get_state_event(RoomCreate)` (`synchro.rs:227`) |
| Invitations de transcription dans la liste | `tous_les_salons` (`synchro.rs:325-337`) n'ajoute aujourd'hui que les Espaces invités ; ajouter les salons `is_transcript` avec `membership: "invite"` |
| Skip auto-accept générique | `accepter_invitations` (`synchro.rs:349-388`) doit ignorer les salons de type `com.sion.transcript` ; GPUI décide |
| `marqueurs_transcription` | `historique_filtre` (`fonctions_sion.rs:576-589`) |
| `historique_session` | `historique_filtre` sur le salon de session |
| `oublier_salon` | `Room::leave` (`gestion.rs:682-690`) puis `Room::forget` |
| `rediger_evenements` | `Room::redact` (`emission.rs:98-104`) en boucle |
| `invitations` | `client.invited_rooms()` + `invite_details` ; exposer les invitations de transcription à GPUI |
| `regle_push_salon` | `definir_regle_push` (`fonctions_sion.rs:610-617`) |

### 5.2 `sion-gpui`

| Ajout | Emplacement |
|---|---|
| `Salon.is_transcript` | `src-tauri/sion-matrix/src/salons.rs:14-42` ; renseigné dans `synchro.rs:258-288` ; forcer `has_voice = false` et `is_dm = false` pour ce type, quel que soit le topic |
| Auto-acceptation | dans `SionApp` (état vocal disponible), pas dans `synchro.rs:349-388` ; le cœur doit seulement écarter les invitations de type transcription de sa boucle générique |
| Invitations visibles de GPUI | le plus simple : inclure les invitations de transcription dans la liste `Salon` avec `membership: "invite"` et `is_transcript: true`, la sidebar les filtrant ; GPUI les voit dans `self.rooms` |
| Filtre liste | `ui/navigation.rs:292-325` (`sidebar_rooms`) |
| Filtre non-lus | `ui/unread.rs:34-36` (`compte_dans_espace`), `:51-57` (`compter`) |
| Notifications | `notifications.rs:35-47` (`MessageContext::excluded`) + `ui/mod.rs:3139-3148` |
| Mute push | `fonctions_sion.rs:610-617` à la création/au join |
| Mapping session | nouveau `HashMap<session_room, (voice_room, session)>` dans `SionApp` |
| `SegmentOrigin` | `transcription.rs:36-40`, `:243-280` : ajouter `voice_room`/`session_room` |
| `Event::Sion` | `ui/mod.rs:2443-2452` : router selon le type — segments/résumé vers le cache du salon de session, `com.sion.transcript.request` vers le handler d'invitation, marqueurs v2 vers l'état de session |
| `Action::Transcripts` | `backend.rs:1562-1582` : passer le salon de session, pas le vocal |
| Résumé | `ui/transcript_summary.rs:48-52` : cible `session_room` |
| Suppression | nouvelle `Action::DeleteTranscriptSession` + progression |

**Espaces.** Un salon de session n'a **aucun** `m.space.child` : il n'apparaît
donc dans aucun rail d'espace. Le seul point à filtrer est la vue « Tous »
(`active_space == None`) et les compteurs de non-lus. Le filtre central
`compte_dans_espace` suffit si `Salon.is_transcript` y est ajouté. Toute autre
liste globale (apparence, administration) doit réutiliser le même prédicat
plutôt que réimplémenter un filtre.

**Mute par défaut : oui.** Poser une règle push de salon
`dont_notify` à la création et à l'auto-acceptation, et la retirer au
leave/forget. Même si les événements custom ne déclenchent normalement pas de
notification, la règle protège d'un futur message ou d'un changement de
comportement du serveur.

### 5.3 Modèle de données

- `Salon` gagne `is_transcript: bool` (et éventuellement
  `transcript_parent: Option<String>`).
- Le cache `transcripts` doit être indexé par `session_room` (ou par
  `(voice_room, session)`) pour ne pas mélanger les sessions.
- Le cache du résumé est déjà scopé compte + salon + session
  (`ui/transcript_summary.rs:47-58`) : remplacer le salon vocal par le salon
  de session.
- La file de suppression doit être persistée hors du cache mémoire (fichier
  JSON dans le dossier de données, comme `FICHIER_ACTIVITE`) pour survivre à
  un redémarrage.

---

## 6. Lots et tests d'acceptation

### Lot 0 — Contrat et compatibilité (aucun changement visible)

- Constantes, parseurs v1/v2, `Salon.is_transcript`, tests de non-régression.
- **Tests** :
  - un marqueur v2 n'est pas interprété comme une session v1 par
    `rebuild` ;
  - une session v1 existante reste lisible ;
  - un `Salon` de type `com.sion.transcript` est marqué `is_transcript` ;
  - un salon normal ne l'est pas.

### Lot 1 — Création et démarrage

- `creer_salon_transcription` + `start`/`link` + élection.
- **Tests** :
  - la requête crée `m.room.create.type = com.sion.transcript`,
    `m.room.encryption`, `join_rule invite`, `history_visibility joined`,
    `power_level_content_override` complet ;
  - `m.room.create.content["com.sion.transcript"]` contient parent/session ;
  - `com.sion.transcript.parent` correspond ;
  - deux `start` concurrents : le plus ancien gagne, le perdant envoie `end`
    et ne crée pas de salon ;
  - un `link` autoritaire empêche l'adoption d'un `start` non lié ;
  - le salon n'apparaît ni dans `sidebar_rooms`, ni dans les non-lus ;
  - la règle push `dont_notify` est posée.

### Lot 2 — Rejoindre et retardataire

- `request`, invitation, auto-acceptation, vérifications post-join.
- **Tests** :
  - invitation valide (type + parent + session + invitant participant) →
    `join` ;
  - type faux → refus, pas de join ;
  - parent faux → refus ;
  - invitant absent de `voice_users` → refus ;
  - `history_visibility` != joined après join → leave/forget ;
  - demande sans réponse → « en attente », réémission avec backoff ;
  - invitation reçue hors ligne → auto-acceptation à la reconnexion ;
  - un retardataire ne voit aucun segment antérieur à son `join` ;
  - le premier segment post-join peut être UTD : l'UI ne le perd pas et le
    re-déchiffre.

### Lot 3 — Segments, résumé, historique

- `SegmentOrigin` double salon, publication dans le salon de session,
  résumé, liste d'historique.
- **Tests** :
  - un segment est envoyé dans le salon de session, jamais dans le vocal ;
  - le payload est exactement `{text,t0,t1,session,v:1}` ;
  - le salon vocal ne contient plus de `com.sion.transcript` pour une session
    v2 ;
  - le résumé est publié en `com.sion.transcript.summary` et n'apparaît pas
    dans le chat ;
  - la liste d'historique ne contient que les salons liés au bon salon vocal ;
  - une session legacy reste lisible en lecture seule ;
  - le plafond 2000 événements de l'UI est respecté.

### Lot 4 — Retrait et suppression

- `rediger_evenements` avec progression/reprise, `leave`/`forget`, kick.
- **Tests** :
  - « retirer ma participation » ne redacte que mes événements, puis leave +
    forget ;
  - « supprimer la session » pose le tombstone, redacte tous les contenus,
    kick les membres restants, leave/forget ;
  - interruption au milieu : reprise sans doublon, skip des événements déjà
    redacted ;
  - 429 : attente `retry_after_ms`, reprise ;
  - 403 (non-modérateur) : arrêt propre, message ;
  - `m.room.create` n'est jamais tenté (ou l'échec 403 est ignoré) ;
  - après suppression, le salon n'est plus listé et les clients membres ont
    quitté.

### Lot 5 — Options (si retenues)

- MSC4268 avec `history_visibility: shared` pour l'historique complet ;
- knock au lieu de `request` ;
- stratégie de clés `IdentityBasedStrategy` ;
- purge admin Continuwuity (nécessite un patch serveur, hors client).

---

## 7. Risques et cas limites

### 7.1 Le starter quitte l'appel

- Le salon de session survit ; `invite: 0` permet à tout membre restant
  d'inviter les retardataires.
- La bannière ne doit pas afficher « X transcrit » si X n'est plus dans
  l'appel : afficher « Transcription en cours — Rejoindre » ou le nom d'un
  participant encore présent (intersection membres du salon de session /
  `voice_users`).
- Si le starter quitte le **salon de session** (pas seulement l'appel), il
  perd ses droits de modération ; les modérateurs du salon vocal à 50 peuvent
  supprimer, à condition d'être dans le salon de session.
- Si **aucun** membre du salon de session n'est dans l'appel, personne ne peut
  répondre à une demande de join : le retardataire reste « en attente ». C'est
  une limite du modèle « invitation par un pair » ; un knock/approbation aurait
  le même problème s'il n'y a personne pour approuver.

### 7.2 Deux démarrages concurrents

- Élection par le plus ancien `start`, puis `link` autoritaire (4.1).
- Le perdant envoie `end` et nettoie son salon ; un client qui arrive après
  le `link` ignore tout `start` non lié.
- Cas rare : deux salons créés avant que le `link` ne circule. Le premier
  `link` gagne ; l'autre salon est abandonné (redaction/leave/forget). Les
  participants qui auraient rejoint le perdant voient le `link` autoritaire
  et doivent être redirigés (événement `com.sion.transcript.session` `end`
  + `com.sion.transcript.request` vers le bon salon).

### 7.3 Invitation hors ligne / échec

- La demande reste dans le salon vocal ; un membre en ligne la traite plus
  tard. Backoff côté demandeur, idempotence par `(session, user)`.
- Si le serveur refuse les invitations (`block_non_admin_invites`, 403), le
  flux échoue : afficher l'erreur et proposer la transcription legacy.
- Si l'invitant quitte l'appel entre l'invitation et la réception,
  l'auto-acceptation échoue (critère 5) : le demandeur réémet.
- **Limite anti-abuse** : `m.call.member` est auto-déclaré. Un client modifié
  peut se prétendre dans l'appel sans y être. Quand le client est connecté à
  LiveKit, vérifier la présence dans le SFU (identités LiveKit) plutôt que le
  seul état Matrix ; sinon, le contrôle reste plus faible. C'est une limite
  du modèle, pas une faille du salon chiffré.

### 7.4 Appareils non vérifiés

- `CollectStrategy::AllDevices` par défaut : les clés des futurs segments
  vont à tous les appareils des membres, y compris non vérifiés.
- Un appareil compromis ou une session oubliée peut lire les futures
  transcriptions. C'est le même modèle que le chat chiffré Sion.
- Un **nouvel appareil** d'un membre déjà présent voit l'historique autorisé
  par `joined`, mais peut ne pas avoir les clés des anciennes sessions Megolm :
  sans sauvegarde de clés, il affichera des événements indéchiffrables.
- Pour restreindre : `IdentityBasedStrategy` global, au prix d'exiger une
  identité de signature croisée pour tous les salons chiffrés. À décider
  produit, pas dans ce lot.

### 7.5 Comptes multiples

- Chaque compte a sa propre appartenance, ses propres clés et son propre
  historique. Le cache UI doit être scopé compte + salon de session.
- Un même humain avec deux comptes dans l'appel peut apparaître deux fois ;
  les segments des deux comptes sont valides. Ne pas dédupliquer par personne
  physique.

### 7.6 Serveur sans la fonctionnalité / fédération

- Si `createRoom` échoue (création interdite, type refusé, clés custom
  perdues), revenir au mode legacy : marqueur v1 dans le salon vocal,
  avertissement « serveur non compatible ».
- Si le type custom est accepté mais que `m.room.create` n'est pas dans
  l'état d'invitation (serveur ancien), l'auto-acceptation ne peut pas
  vérifier le lien : ne pas auto-accepter ; proposer un join manuel ou
  revenir au legacy.
- Fédération : le salon de session est créé sur le serveur du starter. Les
  participants d'autres serveurs ne peuvent le rejoindre que si la fédération
  fonctionne. Un appel vocal peut très bien fonctionner sans fédération
  Matrix ; dans ce cas, la transcription échouera pour les distants.

### 7.7 Anciens clients

- Un ancien client **auto-accepte toute invitation non-Espace**
  (`synchro.rs:349-388`). S'il est invité manuellement dans un salon de
  session, il le rejoint et peut recevoir les clés des futurs segments. Le
  flux normal ne l'invite jamais (il ne peut pas cliquer « Rejoindre »), mais
  un membre malveillant peut le faire.
- Un ancien client qui verrait un marqueur `com.sion.transcript.session`
  `start` démarrerait son ASR dans le salon vocal. D'où le type distinct
  `…session.v2`.
- Coexistence d'appels : un ancien client armé peut **créer sa propre session
  v1** et publier ses segments dans le salon vocal — les nouveaux clients ne
  peuvent pas l'en empêcher, mais ils doivent **ignorer les `start` v1** tant
  qu'une session v2 est liée pour ne pas basculer leur propre moteur. Il
  n'existe pas de négociation de version dans le protocole actuel. Un appel
  mixte ne garantit donc pas la confidentialité « salon de session » pour les
  segments produits par l'ancien client. C'est un point produit à trancher
  (voir 8) : accepter ce risque, ou réserver la transcription aux appels où
  tous les participants sont à jour.

### 7.8 Suppression, clés et rétention

- Redaction ≠ suppression cryptographique : les clés déjà distribuées ne sont
  pas révoquées. Un membre peut avoir le contenu en cache ou dans une
  sauvegarde de clés.
- `m.room.create` ne peut pas être redacted : le type, le parent et l'id de
  session restent dans l'état du salon.
- Aucune rétention serveur (`m.room.retention` non implémenté) : les salons
  vides restent. Prévoir un ménage client (liste des sessions anciennes,
  suppression) ou une commande admin si elle apparaît un jour.
- Les messages d'erreur de redaction doivent distinguer 403 (droit), 404
  (déjà supprimé), 429 (débit).

### 7.9 Limites de lecture

- `historique_filtre` plafonne à 50 × 100 = 5000 événements ; l'UI plafonne à
  2000 (`ui/transcripts.rs:18`). Une réunion très longue peut être tronquée.
- Dans un salon chiffré, le filtre serveur inclut `m.room.encrypted` : la
  pagination peut charger plus que les seuls segments. Le salon de session
  est petit, donc le problème est surtout hérité du legacy.

### 7.10 Session orpheline

- Si tous les membres du salon de session quittent l'appel sans cliquer
  « Terminer », le `start`/`link` reste actif jusqu'à la fenêtre de fraîcheur
  de 12 h (`transcription.rs:347-350`). Un nouvel appel dans le même salon
  vocal pourrait adopter l'ancienne session.
- Prévoir un contrôle de vivacité : si aucun membre du salon de session n'est
  dans `voice_users`, proposer « terminer la session orpheline » ou la
  marquer comme telle dans l'historique.

---

## 8. Questions ouvertes

### 8.0 Décisions retenues (22 novembre 2026, validées avec l'utilisateur)

Tauri est abandonné : ces changements ne portent que sur GPUI.

1. Marqueur vocal distinct `com.sion.transcript.session.v2`.
2. `invite: 0`, mais GPUI n'invite **que** l'émetteur d'un
   `com.sion.transcript.request` présent dans l'appel ; le destinataire
   n'accepte que sous la règle 3.4 (critère 0 compris).
3. `history_visibility: joined` : un retardataire voit à partir de son arrivée.
4. Demande de join par l'événement custom `com.sion.transcript.request`.
5. Tout participant peut générer et publier un résumé
   (`com.sion.transcript.summary`) ; l'UI affiche le plus récent (`complete`
   prioritaire), avec auteur et date. Jamais de `m.room.message`.
6. Suppression = redaction + leave/forget (+ kick par le starter), sans purge
   serveur ; l'UI le dit.
7. Conservation indéfinie, suppression manuelle.
8. Coexistence avec Tauri acceptée (Tauri abandonné).
9. Clés : `AllDevices`, comme le chat.
10. Fédération : hors périmètre (échec propre, message).
11. Pas de lecture sans participation : « Rejoindre » arme le micro (il peut
    être coupé).
12. Quitter l'appel arrête mon ASR mais je reste dans le salon de session
    (historique conservé).
13. Suppression complète par le starter ; chacun peut retirer sa participation.

1. **Type de marqueur v2** : confirmer le nouveau type
   `com.sion.transcript.session.v2` (recommandé) plutôt qu'un `v:2` dans
   l'ancien type. Sans cela, les anciens clients démarreront leur ASR dans le
   salon vocal.
2. **`invite: 0` ou `50`** : accepte-t-on qu'un participant puisse inviter un
   tiers (risque de fuite des futurs segments), ou exige-t-on un modérateur
   en ligne pour chaque retardataire ?
3. **Historique du retardataire** : `joined` (par défaut, pas d'historique)
   ou `shared` + MSC4268 (historique complet, si identité de signature
   croisée) ? Le produit doit choisir.
4. **Demande de join** : événement custom `com.sion.transcript.request`
   (proposé) ou knock Matrix standard avec `join_rule: knock` et approbation
   par un membre ? Le knock est plus standard mais change la nature
   « invite-only ».
5. **Résumé** : n'importe quel participant peut-il publier un résumé
   (éventuellement partiel), ou seulement le starter/les modérateurs ? Faut-il
   un seul résumé par session (dernier écrase) ou plusieurs ?
6. **Suppression** : accepte-t-on « redaction + leave/forget » sans purge
   serveur ? Si une vraie purge est exigée, il faut une commande admin
   Continuwuity qui n'existe pas en 26.9.1 ; le client ne peut pas la faire.
7. **Durée de vie** : les salons de session restent-ils indéfiniment après la
   fin de l'appel ? Faut-il une suppression automatique à N jours (côté
   client) ou une rétention serveur (non disponible) ?
8. **Coexistence anciens clients** : accepte-t-on qu'un ancien client armé
   crée une session v1 et publie dans le salon vocal (fuite de ses propres
   segments), ou faut-il réserver la transcription aux appels dont tous les
   participants sont à jour ? Un mode de compatibilité qui republie un
   marqueur v1 aurait le même risque.
9. **Appareils non vérifiés** : reste-t-on sur `AllDevices` (comme le chat),
   ou passe-t-on globalement à `IdentityBasedStrategy` ?
10. **Fédération** : la transcription doit-elle fonctionner pour des
    participants dont le serveur ne fédère pas avec celui du starter ? Si oui,
    il faut un autre modèle (salon par serveur, pont, etc.), hors de ce
    contrat.
11. **Rejoindre en lecture seule** : un participant qui clique « Rejoindre »
    doit-il forcément publier son audio, ou peut-il joindre pour lire
    seulement ? Le contrat actuel (`events_default: 0`) ne distingue pas les
    deux ; il faudrait un choix local (ne pas armer l'ASR) ou des pouvoirs par
    utilisateur.
12. **Quitter l'appel** : un participant qui quitte l'appel mais reste dans le
    salon de session continue de recevoir les nouveaux segments. Faut-il
    quitter automatiquement le salon de session à la fin de l'appel, ou
    laisser le choix explicite « retirer ma participation » ?
13. **Suppression par un modérateur tardif** : avec `joined`, seul le starter
    (ou un membre présent depuis le début) voit tous les événements et peut
    tout redacter. Accepte-t-on cette limite, ou faut-il `shared` (avec le
    risque MSC4268) / un mécanisme de liste d'ids pour les modérateurs
    arrivés après le début ?

---

## 9. Sources

### Dépôt Sion

- `src-tauri/sion-matrix/src/gestion.rs:795-846` — création de salon.
- `src-tauri/sion-matrix/src/gestion.rs:616-690` — inviter/rejoindre/quitter.
- `src-tauri/sion-matrix/src/emission.rs:98-104` — redaction.
- `src-tauri/sion-matrix/src/fonctions_sion.rs:120-141` — pagination filtrée.
- `src-tauri/sion-matrix/src/fonctions_sion.rs:443-479` — événements/états.
- `src-tauri/sion-matrix/src/fonctions_sion.rs:576-589` — historique filtré.
- `src-tauri/sion-matrix/src/synchro.rs:222-288` — lecture d'un salon.
- `src-tauri/sion-matrix/src/synchro.rs:311-340` — liste des salons.
- `src-tauri/sion-matrix/src/synchro.rs:349-388` — auto-acceptation actuelle.
- `src-tauri/sion-matrix/src/salons.rs:14-42`, `:118-147` — modèle `Salon`.
- `sion-gpui/src/transcription.rs:28-32`, `:68-104`, `:153-171`,
  `:243-280`, `:418-439` — segments, cycle de vie, élection.
- `sion-gpui/src/voice.rs:2419-2466` — fin de session.
- `sion-gpui/src/voice.rs:6645-6679` — proposition de session.
- `sion-gpui/src/voice.rs:6750-6759` — démarrage du moteur.
- `sion-gpui/src/ui/transcripts.rs:255-398`, `:563-587` — reconstruction,
  historique.
- `sion-gpui/src/ui/transcript_summary.rs:1-20`, `:401-512` — résumé local.
- `sion-gpui/src/ui/navigation.rs:292-325` — rail des salons.
- `sion-gpui/src/ui/unread.rs:34-36`, `:51-57` — non-lus.
- `sion-gpui/src/notifications.rs:35-47` — exclusions de notification.
- `sion-gpui/src/backend.rs:1562-1582` — action `Transcripts`.

### matrix-sdk 0.19.1 (source locale)

- `matrix-sdk/src/room/mod.rs:520-533` — `join`.
- `:471-520` — `leave`.
- `:3793-3820` — `forget`.
- `:3428-3445` — `redact`.
- `:3737-3765`, `:4825-4840` — `invite_details` / `Invite`.
- `:1395-1408` — `get_state_event` (stripped accepté).
- `matrix-sdk-base/src/room/mod.rs:169-171` — `room_type`.
- `:351-359` — `history_visibility`.
- `src/room/shared_room_history.rs:19-120` — MSC4268.
- `src/client/builder/mod.rs:179`, `:557`, `:577` — partage d'historique,
  stratégie de clés.
- `matrix-sdk-crypto/src/session_manager/group_sessions/share_strategy.rs:43-53`
  — `AllDevices` par défaut.
- `ruma-client-api-0.25.0/src/room/create_room.rs:51-110`, `:139-162` —
  requête de création / `CreationContent`.
- `ruma-client-api-0.25.0/src/membership/invite_user.rs:36-44`, `:89-99` —
  pas de `invite_room_state` dans l'invitation.

### Continuwuity 26.9.1 (tag `v26.9.1`, commit `046074b`)

- `src/api/client/room/create.rs:194-235` — `creation_content` complet
  (`CanonicalJsonObject`), clés custom conservées.
- `:461` — `history_visibility` par défaut `shared`.
- `:515-545` — `initial_state` appliqué après les défauts.
- `:622-700` — pouvoirs par défaut + override (l'override remplace `events`).
- `src/service/rooms/state/mod.rs:307-324` — liste `summary_stripped`.
- `:345-360` — sérialisation du PDU complet (create custom inclus).
- `src/service/rooms/state_cache/update.rs:114-123` — état d'invitation local.
- `src/service/rooms/state_accessor/user_can.rs:20-33` — redaction de
  `m.room.create` interdite.
- `src/admin/room/mod.rs:19-63` — commandes admin, pas de suppression.
- `src/admin/room/moderation.rs:49-157` — `ban-room` (pas une purge).
- `src/api/client/redact.rs:14-55` — route de redaction, pas de limiteur
  authentifié.
- `src/api/router/auth.rs:436-445` — limiteur non authentifié par IP.
- `src/core/config/mod.rs:2130-2136` — `block_non_admin_invites`.
- `grep -rn "m.room.retention\|MSC1763\|retention" src docs` → 0 occurrence.

### Spécifications et MSC

- État dépouillé / `invite_state` :
  <https://spec.matrix.org/latest/client-server-api/#stripped-state>
- Invitation :
  <https://spec.matrix.org/latest/client-server-api/#post_matrixclientv3roomsroomidinvite>
- Visibilité d'historique :
  <https://spec.matrix.org/latest/client-server-api/#room-history-visibility>
- MSC4268 (partage chiffré de l'historique) :
  <https://github.com/matrix-org/matrix-spec-proposals/blob/main/proposals/4268-encrypted-history-sharing.md>
- Matrix v1.19 (MSC4268 dans la spec) :
  <https://matrix.org/blog/2026/07/08/matrix-v1.19-release/>
- MSC3061 (ancien mécanisme, remplacé) :
  <https://github.com/matrix-org/matrix-spec-proposals/pull/3061>
- MSC1763 (rétention, non implémentée par Continuwuity) :
  <https://github.com/matrix-org/matrix-spec-proposals/pull/1763>
