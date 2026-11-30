# Parité du menu Compte / utilisateur — GPUI vs Tauri 2.0.2

Audit en lecture seule, 15 novembre 2026, branche `feat/gpui-interface`.
Référence : le client Tauri `v2.0.2` (`src/components/sidebar/AccountPopover.tsx` et
ses dépendances). Port : `sion-gpui/src/ui/account.rs`, `settings.rs`, `dialogs.rs`,
`backend.rs`. Audit initial sans modification de code ; le port qui en découle est
décrit en section 7.

> **État au 15 novembre 2026 : lots 1 à 7 livrés, éditeur de recadrage compris.**
> Le lot 8 (essai sur un compte réel) reste à faire, hors harnais. Preuve de bout
> en bout : `bash build-scripts/verify-gpui-chat-appearance.sh --account-only` →
> `OK Compte FR…`, `OK parity-account`, `OK Compte EN…`,
> `OK parity-account-en` ; `--cropper-only` → les quatre scénarios
> `OK éditeur d’image…` ; `OK 1046 clés GPUI référencées dans les catalogues
> FR/EN`. Détail et captures en section 7.

**Périmètre.** Le panneau Compte et ce qu'il ouvre : profil (avatar, nom, identifiant,
bannière), sécurité (mot de passe, clé de récupération, appareils/sessions, ignorés),
ajout d'un téléphone par QR, suppression du compte, déconnexion, et la bannière de
vérification qui lui est liée. `ProfilModal.tsx` (export/import de profil : thème,
fonds, sons) n'appartient pas au panneau Compte mais à Paramètres ; il est donc
seulement noté en fin de document.

**Vocabulaire de preuve.** « Vérifié » = lu dans le code avec `fichier:ligne`, ou
observé dans une capture du harnais privé. Aucune action n'a été envoyée à un serveur
réel : les seules exécutions sont des scénarios `--preview` (données fictives).

## Résumé des écarts majeurs

1. **Appareils et sessions : cassés.** Le rendu lit `deviceId` / `displayName` /
   `lastSeenTs` alors que le moteur sérialise `device_id` / `display_name` /
   `last_seen_ts` : lignes vides, « session actuelle » jamais marquée, bouton de
   suppression proposé sur **tous** les appareils (y compris le courant) avec une cible
   vide, donc une suppression qui échoue toujours. Et la liste n'est pas rechargée
   après une mutation (§2).
2. **Avatar : l'édition n'est pas visible et n'est pas outillée.** Pas de badge ✎, pas
   de tooltip, pas d'état d'envoi, pas de limite de taille, pas de recadrage carré —
   Tauri recadre en 256 px avant de téléverser.
3. **Ajout d'un téléphone : parcours incomplet et non testé.** Ni les 3 étapes, ni le
   compte à rebours, ni la détection du téléphone connecté, ni la passation vers la
   vérification ; le mot de passe n'est pas conservé pour régénérer ; Entrée ne
   soumet pas ; en aperçu, la soumission reste sur « Chargement… » sans QR.
4. **Bannière de vérification absente.** Une demande de vérification venue d'un autre
   appareil (ou du téléphone) n'est signalée nulle part : la vérification n'existe que
   dans Compte → Sécurité, et il faut déjà savoir qu'elle est là.
5. **Déconnexion sans confirmation**, et placée dans le panneau alors que Tauri la met
   dans l'en-tête serveur avec une boîte de confirmation.
6. **Harnais : rien ne prouve cette zone.** Pas de scénario `parity-account`, pas de
   `check-gpui-account.py`, pas de `--account-only` ; le cas `account-rail` existant
   n'asserte que l'ouverture de la page Appareils et n'est pas branché au vérificateur.

Sept fonctions manquent entièrement, une est cassée, le reste est partiel ou conforme.

---

## 1. Inventaire, section par section, dans l'ordre d'affichage Tauri

Légende : **OK** conforme · **Partiel** présent mais incomplet · **Cassé** présent et
défectueux · **Absent**.

### 1.1 Entrée et panneau

| Comportement Tauri | GPUI | Preuve | Ce qu'il faut faire | Moteur dispo ? |
| --- | --- | --- | --- | --- |
| Carte de profil en bas de barre (avatar 36, nom, pastille verte, sous-titre vocal), clic = ouvre/ferme le panneau (`CarteProfil.tsx:62-72`) | **OK** — même carte, clic sur le nom ouvre `Page::Profile` | `ui/navigation.rs:930-980` ; capture `01-account-profile.png` | rien | — |
| Panneau ancré au-dessus de la carte, largeur de la barre (320 en rail), défilement, fermeture au clic extérieur et à Échap, état remis à zéro à l'ouverture (`AccountPopover.tsx:62-77, 114-133, 211-257`) | **OK** — ancrage, hauteur bornée, `on_mouse_down_out`, overlay recréé à chaque ouverture | `ui/account.rs:12-97` ; `ui/dialogs.rs:702-713` ; cas `account-rail` de `check-gpui-feedback.py` passé | rien | — |
| En-tête « Compte » (12 px, majuscules) | **OK** | `ui/account.rs:88-93` | rien | — |
| Variante mobile plein écran avec flèche retour (`AccountPopover.tsx:213-221, 263-267`) | **Absent** (client de bureau ; le mode rail a son propre ancrage) | `ui/account.rs:21-43` | hors périmètre tant que GPUI n'a pas de mode mobile | — |

### 1.2 Ajout d'un téléphone (QR)

| Comportement Tauri | GPUI | Preuve | Ce qu'il faut faire | Moteur dispo ? |
| --- | --- | --- | --- | --- |
| Carte « Sion dans ta poche » : icône 42×48, titre, sous-titre, action « Connecter mon téléphone » + chevron, aria-describedby (`AccountPopover.tsx:276-294`, `AccountPopover.css:27-97`) | **Partiel** — icône, titre, sous-titre et action présents ; **pas de chevron**, carte non enregistrée dans la trace (impossible à viser par le harnais) | `ui/account.rs:136-192` ; capture `01-account-profile.png` | ajouter le chevron, `record_bounds("account-phone")` | — |
| Modale : hint du mot de passe, champ (Entrée valide), bouton « Afficher le code », erreur « mot de passe incorrect » (`ConnexionTelephoneModal.tsx:137-168`) | **Partiel** — champ + Annuler/Confirmer ; **pas de hint**, **Entrée n'envoie pas** (seuls les imports sons/mèmes ont un abonnement `PressEnter`, `dialogs.rs:489-503`) | `ui/dialogs.rs:327-334, 915-923` ; capture `41-phone-password.png` (Entrée sans effet, capture `43` identique) | abonner `PressEnter` → `UiAction::Submit` pour `LoginQr` (et les autres formulaires d'action) ; ajouter `qr.passwordHint` | `jeton_connexion` existe (`coeur.rs:326-354`) |
| QR 240 px, 3 étapes numérotées, compte à rebours « Valable encore m:ss », avertissement « ne le montrez à personne » (`ConnexionTelephoneModal.tsx:88, 111-136`) | **Partiel** — QR affiché, expiration détectée, bouton « Créer un nouveau code » ; **pas d'étapes**, **pas de compte à rebours** (seulement une notification à l'expiration, `mod.rs:1362-1371`), avertissement réduit à une ligne | `ui/dialogs.rs:1412-1435` ; `ui/mod.rs:1344-1376` ; `backend.rs:1111-1143` | ajouter les 3 étapes, un timer 1 s pour le décompte, et le texte `qr.keepPrivate` | payload identique à Tauri (`sion://connexion?v=1&s&u&t`), donc compatible téléphone |
| Le mot de passe est gardé en mémoire le temps de la fenêtre pour régénérer sans le redemander (`ConnexionTelephoneModal.tsx:33, 44, 124`) | **Absent** — `overlay.fields.clear()` après génération ; « Créer un nouveau code » rouvre un formulaire vide | `ui/mod.rs:1359` ; `ui/dialogs.rs:1429-1434` | garder le mot de passe (champ `secret` conservé hors affichage) pour la régénération | — |
| Sonde des appareils toutes les 3 s après le QR : un nouvel appareil ⇒ état « “X” est connecté » + hint, QR masqué, bouton « Fermer » (`ConnexionTelephoneModal.tsx:60-73, 106-110`) | **Absent** — aucune lecture de `appareils()` depuis l'interface en dehors de la page Appareils | `grep Query::Devices` : une seule occurrence côté interface, `ui/dialogs.rs:716` | sonder `Query::Devices` toutes les 3 s pendant que le QR est affiché, comparer l'ensemble initial, afficher `qr.phoneConnected` | `appareils()` existe (`gestion.rs:516-533`) |
| La demande de vérification du téléphone fait fermer la modale et déplier la bannière de vérification (`ConnexionTelephoneModal.tsx:75-84` ; `AccountPopover.tsx:295-300`) | **Absent** — aucune bannière, aucune passation | `grep self.trust` : uniquement `settings.rs:316` | dépend du lot « bannière de vérification » (§1.5) | `verification()` (watch) existe (`confiance.rs:391`) |

**Conséquence directe du retour utilisateur « l'ajout d'un mobile n'est pas testé » :**
aucun scénario `--preview` ne couvre ce parcours et aucune sonde d'appareil n'existe.
Soumettre le formulaire en aperçu laisse la modale sur « Chargement… », sans QR ni
erreur, encore après 10 s (captures `43`/`44`) : `Action::LoginQr` attend un client
que l'aperçu n'a pas. Le parcours n'est donc ni testé ni testable aujourd'hui (§3).

### 1.3 Section Profil

| Comportement Tauri | GPUI | Preuve | Ce qu'il faut faire | Moteur dispo ? |
| --- | --- | --- | --- | --- |
| Avatar 36 px, cliquable, **badge crayon** en bas à droite, tooltip « Changer l'avatar », opacité pendant l'envoi (`AccountPopover.tsx:304-339`) | **OK** — badge ✎, tooltip `settings.changeAvatar`, état d'envoi (opacité + « … »), `record_bounds("account-avatar")` | `ui/account.rs:256-287` ; capture `sion-gpui/artifacts/account/02-avatar-editor.png` | rien | `changer_avatar` existe (`gestion.rs:801-811`) |
| Recadrage carré 256 px (déplacement + zoom) avant l'envoi (`AccountPopover.tsx:150-170, 204-210` ; `ImageCropper.tsx`) | **OK** — éditeur modal (`ui/image_cropper.rs`) : molette ×1,1, glisser borné, curseur de zoom, aperçu rond pour le compte, sortie JPEG 256 px ; géométrie pure testée (`image_crop.rs`) | `image_crop.rs` ; `ui/image_cropper.rs` ; `check-gpui-image-cropper.py` → `OK éditeur d’image FR : avatar (molette, glisser, 256×256)…` | rien | — |
| Limite/erreur d'envoi visible dans la section, message de succès inline (`AccountPopover.tsx:161-169, 382-389`) | **OK/Partiel** — fichier borné (`AVATAR_MAX_BYTES`) et image limitée à 4096 px (`image_crop::decode`), message de succès/erreur inline dans le panneau ; l'erreur de décodage s'ajoute au toast global | `backend.rs:1500-1515` ; `image_crop.rs:110` ; `ui/image_cropper.rs:135-141` ; `ui/account.rs:339-347` | message global pour un fichier refusé avant l'éditeur (assumé) | — |
| Nom d'affichage : libellé, champ, bouton « Enregistrer » **seulement si modifié**, état « Enregistrement… » (`AccountPopover.tsx:340-380`) | **OK/Partiel** — champ + bouton conditionnel ; pas d'état « Enregistrement… » (le bouton reste actif) | `ui/account.rs:199-235` ; `ui/mod.rs:2529-2552` | état occupé sur le bouton | `changer_nom` (`gestion.rs:791-799`) |
| Message de succès/erreur du profil dans le panneau | **Partiel** — toast global « Modification enregistrée » | `ui/mod.rs:1865` | message inline comme Tauri | — |
| Identifiant Matrix (libellé + valeur sélectionnable) | **OK** | `ui/account.rs:239-247` ; capture zoomée (valeur `@apercu:sion.test`) | rien | — |
| Bannière : libellé, zone 3:1, clic = choisir, bouton « Retirer la bannière », erreur inline, état occupé, bordure pointillée (`AccountPopover.tsx:391` ; `SectionsCompteRust.tsx:22-81`) | **Partiel** — ratio 3:1, image, choix et retrait fonctionnels ; pas de bordure pointillée (GPUI n'en a pas), pas d'état occupé, pas de message inline, zone non enregistrée dans la trace | `ui/account.rs:248-289` ; capture `31-scrolled.png` ; intention `{"action":"account-banner","key":"pick"}` relevée | état occupé + message inline ; tracer `account-banner` est déjà fait | `banniere`/`changer_banniere` (`social.rs:163-190`) |

### 1.4 Section Sécurité et appareils

| Comportement Tauri | GPUI | Preuve | Ce qu'il faut faire | Moteur dispo ? |
| --- | --- | --- | --- | --- |
| « Changer le mot de passe » déplie un formulaire inline (actuel, nouveau), bouton désactivé tant que vide, état « Enregistrement… », message inline (`AccountPopover.tsx:396-457`) | **OK/Partiel** — formulaire modal (3 champs : ancien, nouveau, confirmation), validation, annulation ; pas d'état occupé, message en toast | `ui/account.rs:290-296` ; `ui/dialogs.rs:293-318, 925-928, 1001` ; capture `23-password-form.png` | état occupé, message inline si l'on veut l'égalité stricte | `changer_mot_de_passe` (`gestion.rs:813-832`) |
| Clé de récupération : hint + bouton **masqués tant que l'appareil n'est pas vérifié**, confirmation inline (titre + avertissement + Annuler/Renouveler), erreur inline (`AccountPopover.tsx:459-551`) | **Partiel** — hint et bouton toujours affichés ; la confirmation est remplacée par la page Sécurité, où « Renouveler » n'apparaît que si vérifié | `ui/account.rs:297-309` ; `ui/settings.rs:300-307` | masquer le bloc quand `needsVerification` (l'info est déjà dans `Query::Security.verified`), ou assumer le renvoi vers la page et retirer le bouton du panneau | `appareil_verifie`, `nouvelle_cle_recuperation` (`confiance.rs:611`) |
| « Mes appareils et sessions » : chargement, « Aucune autre session active », une carte par appareil (nom ou id, badge « Session actuelle », « Dernière activité : date »), corbeille sur les autres, confirmation par mot de passe, état « Suppression… », message succès/erreur, **rechargement après suppression** (`AccountPopover.tsx:84-112, 553-727`) | **Cassé** — la requête et les mutations existent, mais le rendu lit des clés inexistantes et la cible de suppression est vide ; pas d'état vide, pas de chargement, pas de rechargement (voir §2) | `ui/settings.rs:414-473` ; `src-tauri/sion-matrix/src/gestion.rs:86-95, 516-533` ; `ui/mod.rs:1853-1868` ; capture `03-devices.png` (page vide, aucun message) | corriger le parsing, le badge, l'état vide, le libellé d'action, la cible, le rechargement et le message (§2) | `appareils` / `supprimer_appareil` (`gestion.rs:516-533, 834-849`) |
| « Utilisateurs ignorés (n) » dépliable : liste d'identifiants, « Ne plus ignorer », état vide, rafraîchissement à l'ouverture (`AccountPopover.tsx:728` ; `SectionsCompteRust.tsx:84-124`) | **Partiel** — page dédiée avec compte, lignes, bouton « Débloquer », état vide et bouton « Actualiser » ; **pas de rafraîchissement après déblocage** (la ligne reste jusqu'à « Actualiser ») ; vocabulaire « Personnes bloquées / Débloquer » au lieu de « Utilisateurs ignorés / Ne plus ignorer » | `ui/account.rs:316-327` ; `ui/settings.rs:475-516` ; capture `08-ignored.png` (fixture vide alors que le compte affiche « (2) ») | relancer `Query::Ignored` après `Mutation::Unignore` ; unifier le vocabulaire sur les clés Tauri existantes | `ignores` / `ne_plus_ignorer` (`social.rs:121-141`) |

### 1.5 Suppression, déconnexion, vérification

| Comportement Tauri | GPUI | Preuve | Ce qu'il faut faire | Moteur dispo ? |
| --- | --- | --- | --- | --- |
| Suppression du compte : bouton rouge, avertissement, case « Effacer aussi mes messages », mot de passe, « Supprimer définitivement », erreur (`AccountPopover.tsx:730-732` ; `SectionsCompteRust.tsx:128-186`) | **OK** — tout est là ; le libellé de la case est tronqué à une ligne dans la modale | `ui/account.rs:328-336` ; `ui/dialogs.rs:120-129, 506-508, 1347-1369, 1372` ; capture `32-delete-form.png` | faire passer le libellé de case sur deux lignes (il est rogné) | `supprimer_compte` (`coeur.rs:530-566`), la session est oubliée ensuite |
| Déconnexion : dans l'en-tête serveur, avec **confirmation** (titre + message + Annuler/Se déconnecter) (`ServerHeader.tsx:188, 318-362`) | **Partiel** — bouton dans le panneau Compte (section supplémentaire), **sans confirmation** | `ui/account.rs:358-363` ; `ui/mod.rs:3768-3774` | ajouter la confirmation, ou déplacer le bouton dans l'en-tête serveur comme Tauri | `Action::Logout` |
| Bannière de vérification permanente dans la barre (appareil non vérifié **ou** demande entrante), pastille en rail, flux choisir / autre appareil / clé de récupération / QR + scanner / emojis, fermeture (`VerificationBanner.tsx:11-83, 132-334` ; `Sidebar.tsx:102, 143`) | **Absent** — la vérification n'existe que dans `Page::Security`, atteinte par Compte → « Renouveler ma clé » ; aucune surface pour une demande entrante (le flux `Event::Trust` est reçu mais seul `settings.rs:316` le lit) | `ui/mod.rs:1697-1713` ; `ui/settings.rs:272-413` | bannière persistante dans la barre (et pastille en rail) alimentée par `self.trust` + `verified`, avec les étapes déjà écrites dans la page Sécurité | `verification()` et toutes les mutations (`confiance.rs:391-620`) |
| Page Sécurité : « Vérifier cet appareil », restauration par clé, renouvellement, QR de vérification, emojis, annulation (`VerificationBanner.tsx` équivalent) | **OK/Partiel** — tout cela existe, sans scanner caméra ni bouton « ignorer » | `ui/settings.rs:272-413` | scanner caméra seulement si le desktop en a un (Tauri le conditionne) | oui |

### 1.6 Finitions visuelles du panneau

| Comportement Tauri | GPUI | Preuve | Ce qu'il faut faire | Moteur dispo ? |
| --- | --- | --- | --- | --- |
| Boutons de section = lignes de liste : texte **à gauche**, 13 px, graisse normale, rayon 12, contour 1 px, fond `surface-container-high` (`AccountPopover.tsx:396-412, 462-478, 554-577`) | **Partiel** — pastilles **centrées** (`control()` pose `justify_center`, `components.rs:54`), 12 px semi-gras, `min_h 36` | `ui/settings_parity.rs:38-70` ; captures `01`, `31` | builder « ligne de compte » aligné à gauche (le reste des réglages peut garder la pastille) | — |
| Sections séparées par un filet + titre 13 px semi-gras (`AccountPopover.css:1-25`) | **OK** | `ui/account.rs:118-135` | rien | — |
| Le panneau ne contient que téléphone / profil / sécurité / suppression | **OK** — « Disposition » a rejoint Paramètres → Général ; « Administration » reste le bouton de l'en-tête serveur ; « Déconnecter ce client » est l'ajout GPUI assumé | `ui/account.rs:454-462` ; `check-gpui-account.py` vérifie l'absence de `profile-layout` et `account-admin` dans le panneau | rien | — |

---

## 2. Causes des appareils / sessions cassés

Le parcours existe de bout en bout (requête, page, formulaire, mutation), mais cinq
causes indépendantes le rendent inutilisable. Aucune n'est visible dans le harnais
actuel, d'où le « ça a l'air fini » côté documentation.

### Cause 1 — les clés lues ne sont pas celles que le moteur sérialise (cause principale)

`Appareil` est sérialisé en **snake_case**, sans `rename_all` :

```rust
// src-tauri/sion-matrix/src/gestion.rs:86-95
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Appareil {
    pub device_id: String,
    pub display_name: Option<String>,
    pub last_seen_ts: Option<u64>,
    pub last_seen_ip: Option<String>,
}
```

`Query::Devices` renvoie directement `serde_json::to_value(self.core.appareils())`
(`backend.rs:1540`), soit un tableau d'objets `device_id` / `display_name` /
`last_seen_ts`. La forme est confirmée côté Tauri par le test
`matrixCore.test.ts:170-173` (« rend les appareils sous la forme de getDevices » avec
`device_id`).

Or le rendu GPUI lit des clés **camelCase** :

```rust
// sion-gpui/src/ui/settings.rs:426-428
let id = device["deviceId"].as_str().unwrap_or_default();
let name = device["displayName"].as_str().unwrap_or(id);
let last_seen = device["lastSeenTs"]...
```

Effets en chaîne, tous vérifiés :

1. `id` vaut toujours `""` et `name` aussi ⇒ **chaque ligne s'affiche vide** (juste
   « · » et une date vide), alors que la carte existe.
2. `id == current` est toujours faux ⇒ **le badge « Session actuelle » ne s'affiche
   jamais**, et l'appareil courant n'est plus distingué.
3. `id != current` est toujours vrai ⇒ **le bouton de suppression apparaît sur toutes
   les lignes, y compris l'appareil courant**. C'est exactement la régression que
   Tauri documente et a corrigée en 2.0 beta 2 (`AccountPopover.tsx:79-82` :
   « on pouvait le supprimer soi-même »).
4. La cible du formulaire est vide : `UiAction::Form(FormKind::RemoveDevice, id.into())`
   avec `id = ""` (`settings.rs:464-468`), donc `Mutation::RemoveDevice` appelle
   `supprimer_appareil("")` (`backend.rs:1741-1745`) et le serveur refuse. **La
   suppression échoue toujours**, avec une erreur dans la modale.

C'est un défaut de lecture, pas de moteur : `appareils()` et `supprimer_appareil()`
sont corrects et testés côté Tauri.

### Cause 2 — aucun rechargement après une mutation

Le formulaire de suppression est ouvert depuis la page Appareils : `open_form` met la
page dans `previous_overlay` (`dialogs.rs:4-21`). À la réussite, `Event::Completed`
avec `data = null` ferme le formulaire, revient à la page et affiche le toast générique
« Modification enregistrée » (`mod.rs:1853-1868`) — **sans redemander `Query::Devices`**.
Même une fois la cible corrigée, l'appareil supprimé resterait affiché jusqu'à la
fermeture/réouverture du panneau. Tauri recharge explicitement (`loadSessions()` après
`deleteDevice`, `AccountPopover.tsx:106`).

### Cause 3 — les états de la liste n'existent pas

`Page::Devices` ne rend que le titre puis les cartes (`settings.rs:414-473`). Il n'y a
ni « Chargement… », ni « Aucune autre session active », ni rafraîchissement, ni
message de succès/erreur propre à la section. Avec un seul appareil, Tauri affiche un
texte (`AccountPopover.tsx:585-588`) ; GPUI affiche une carte vide. Les clés existent
pourtant dans les catalogues (`settings.loadingSessions`, `settings.noOtherSessions`,
`settings.currentSession`, `settings.lastSeen`, `settings.deleteSession*`,
`settings.sessionDeleted`, `settings.errorDeleteSession` — `public/locales/{fr,en}/translation.json`),
donc rien à traduire.

### Cause 4 — la fixture de preview masque le défaut

En mode aperçu, la page Appareils reçoit `json!([])` en dur (`dialogs.rs:742-749`), et
la page Ignorés aussi, alors que le compte de test annonce « Utilisateurs ignorés (2) ».
Aucun appareil n'est donc jamais rendu dans le harnais : le parsing faux ne peut pas
être vu. La même fixture ne fournit ni bannière ni `verified` réaliste
(`Page::Security => json!({"verified":true})`).

### Cause 5 — le contrôle existant n'asserte que l'ouverture de la page

`build-scripts/check-gpui-feedback.py:126-128` (cas `account-rail`) clique
« Mes appareils et sessions » et vérifie seulement que les champs du panneau ont
disparu (« La page Appareils ne s'ouvre pas »). Il n'asserte ni ligne, ni nom, ni badge,
ni suppression. Ce cas **n'est pas branché** dans
`verify-gpui-chat-appearance.sh` (aucune occurrence de `feedback` dans le script,
aucun drapeau `--account-only`) : il n'est joué que si on l'appelle à la main. Il passe
aujourd'hui — ce qui donne un faux sentiment de couverture.

### Ce qu'il faut faire, concrètement

1. Lire `device_id` / `display_name` / `last_seen_ts` / `last_seen_ip` (4 lignes).
2. Ajouter le badge « Session actuelle » (clé existante) et **ne pas** proposer la
   suppression sur l'appareil courant (`id != current && !current.is_empty()`).
3. Libellé d'action : `settings.deleteSession` (ou la corbeille + `title`) au lieu de
   `voice.disconnect` (« Déconnecter ») qui prête à confusion avec le vocal.
4. Écrire « Aucune autre session active » quand la liste ne contient que l'appareil
   courant, et « Chargement… » pendant la requête.
5. Après `Mutation::RemoveDevice` : relancer `Query::Devices` et afficher
   `settings.sessionDeleted` / `settings.errorDeleteSession` dans la page.
6. Ajouter un test unitaire du parseur (une fonction pure `appareil(json) -> Ligne`) :
   c'est le test qui aurait attrapé la cause 1.
7. Fixture `parity-account` : 3 appareils dont le courant (display_name, last_seen_ts,
   ip), une bannière, 2 ignorés ; et un `check-gpui-account.py` avec assertions de
   contenu (nom affiché, badge, absence d'action sur le courant, suppression →
   intention enregistrée), branché en `--account-only`.

---

## 3. Écarts hors du tableau, vérifiés

- **Harnais** : pas de scénario `parity-account*` (`grep account sion-gpui/src/ui/preview.rs`
  ne renvoie que des comptes d'administration), pas de `check-gpui-account.py`, pas de
  drapeau `--account-only` (`verify-gpui-chat-appearance.sh:6`). Le seul contrôle qui
  touche le panneau est le cas `account-rail` de `check-gpui-feedback.py`, non branché.
- **Aucun test unitaire** sur le QR (payload, expiration) ni sur les appareils
  (`grep "sion://connexion\|LoginQr" | grep test` : néant).
- **Ajout d'un mobile non testable en aperçu** : soumettre le formulaire appelle
  `Action::LoginQr` → `core.jeton_connexion`, qui exige un client connecté
  (`backend.rs:1111-1118`). En aperçu, l'action reste sur « Chargement… » (constaté
  10 s, captures `43`/`44`) : ni QR, ni erreur, donc rien à capturer. Il faut soit une
  fixture de jeton, soit un hook de preview qui enregistre l'intention et affiche un
  QR factice ; Échap ou « Annuler » sortent par `CancelOperation`.
- **`ProfilModal.tsx`** (export/import thème + fonds + sons) est ouvert depuis
  Paramètres (`SettingsPanel.tsx:575-578`), pas depuis le panneau Compte. GPUI n'a pas
  d'équivalent (`grep profile.exportButton` : néant) ; c'est un écart de Paramètres, à
  traiter dans le lot « Avancé/Profil », pas ici.
- **Bannière de vérification** : la clé `auth.verificationNeeded`,
  `auth.incomingVerification`, `auth.keysNeeded` et tout le flux sont disponibles dans
  les catalogues ; rien n'est à traduire, tout est à peindre.

---

## 4. Plan de lots, dans l'ordre

| # | Lot | Contenu | Taille |
| --- | --- | --- | --- |
| 1 | **Appareils : réparer** | clés snake_case, badge session actuelle, protection de l'appareil courant, libellé d'action, état vide/chargement, rechargement après suppression, messages, test unitaire du parseur | petit (½ j) — 1 fichier + 1 test |
| 2 | **Harnais Compte** | fixture `parity-account` (3 appareils dont le courant, bannière, 2 ignorés, `verified`), `check-gpui-account.py`, `--account-only`, branchement dans le vérificateur | petit-moyen (½–1 j) |
| 3 | **Ajout d'un téléphone** | Entrée = valider, hint mot de passe, étapes 1-3, décompte 1 s, mot de passe conservé pour régénérer, sonde des appareils (3 s) + état « connecté », hook de preview pour le QR | moyen (1 j) — dépend du lot 5 pour la passation |
| 4 | **Avatar** | badge ✎ + tooltip + état occupé, limite de taille, recadrage carré 256 px (nouveau composant), message inline | moyen (1 j) — composant neuf |
| 5 | **Bannière de vérification** | bannière persistante dans la barre + pastille en rail, états entrante / choisir / autre appareil / clé / QR+scanner / emojis, passation depuis le QR | moyen (1 j) — réutilise la page Sécurité |
| 6 | **Ignorés + clé de récupération** | rechargement après déblocage, vocabulaire « ignorés », masquage du renouvellement tant que non vérifié, message inline | petit (½ j) |
| 7 | **Finitions du panneau** | boutons de section alignés à gauche (builder dédié), chevron de la carte téléphone, confirmation de déconnexion, libellé de case de suppression sur deux lignes | petit (½ j) |
| 8 | **Vérification réelle** | essai sur le compte réel : appareils (dont un autre client), suppression par mot de passe, QR avec un téléphone, vérification croisée | humain — hors harnais |

Les lots 1 et 2 sont à faire ensemble : sans fixture, la réparation n'est pas prouvée.
Les lots 3 et 5 sont liés (la fin du parcours QR est la bannière) ; les faire dans cet
ordre évite d'écrire deux fois la passation.

---

## 5. Preuves exécutées

Commandes (aucune action réelle sur le compte) :

```sh
SION_GPUI_HEADLESS=1 python3 build-scripts/run-gpui-headless.py \
    python3 /home/flamme/.hermes/cache/scratch/probe-account-rail.py
# OK Compte : ancrage, nom/bannière simulés, pages et retours ; rail : ordre stable…

SION_GPUI_HEADLESS=1 python3 build-scripts/run-gpui-headless.py \
    python3 /home/flamme/.hermes/cache/scratch/probe-compte.py     # panneau, appareils, ignorés
SION_GPUI_HEADLESS=1 python3 build-scripts/run-gpui-headless.py \
    python3 /home/flamme/.hermes/cache/scratch/probe-compte4.py    # défilement + suppression
SION_GPUI_HEADLESS=1 python3 build-scripts/run-gpui-headless.py \
    python3 /home/flamme/.hermes/cache/scratch/probe-compte5.py    # formulaire téléphone
```

Captures regardées (`~/.hermes/cache/scratch/probe-compte/`) :

- `01-account-profile.png` — panneau complet : carte téléphone, profil, avatar sans
  badge, bannière vide, sécurité, titre « Suppression du compte » coupé (défilement).
- `03-devices.png` — page « Appareils connectés » : ni ligne, ni état vide, ni action.
- `08-ignored.png` — « Personnes bloquées » vide alors que le compte annonce (2).
- `12/14/15` — après un défilement, des clics à coordonnées fixes ont visé d'autres
  zones : c'est ce qui rend `record_bounds` nécessaire pour viser la carte téléphone.
- `21-phone-form.png`, `23-password-form.png` — formulaires modaux (téléphone, mot de
  passe 3 champs).
- `31-scrolled.png` — bas du panneau : boutons centrés, « Supprimer mon compte » enfin
  visible après un cran de molette.
- `32-delete-form.png` — suppression : mot de passe, case « effacer » (libellé rogné),
  avertissement, Annuler/Confirmer.
- `43-phone-submit.png`, `44-phone-submit-late.png` — après « Confirmer » : « Chargement… »
  puis toujours « Chargement… » 10 s plus tard, sans QR ni erreur. Entrée, elle, n'a
  aucun effet (`dialogs.rs:489-503`).

Un arrêt `ERROR_SURFACE_LOST_KHR` (blade, `vulkan/surface.rs:52`) a interrompu une
sonde sous Xvfb/Lavapipe ; c'est une perte de périphérique du rendu logiciel, pas un
défaut du panneau. La sonde a été rejouée et a abouti.

## 6. Ce que cet audit ne prouve pas

- Rien sur un vrai serveur : aucun appareil réel n'a été listé ni supprimé, aucun QR
  n'a été scanné, aucune vérification n'a été menée.
- Rien sur le rendu GPU réel ni sur Wayland/Windows : les captures sont Xvfb/Lavapipe.
- Rien sur le compte de l'utilisateur : les libellés et valeurs vus sont ceux des
  fixtures (`@apercu:sion.test`).
- Le style « Tauri » est déduit du JSX/CSS de `v2.0.2`, pas d'une capture côte à côte.

## 7. État du port — 15 novembre 2026

Les lots 1 à 7 de la section 4 sont livrés. Le lot 8 (essai sur un compte réel :
suppression d'un appareil, QR scanné par un téléphone, vérification croisée) reste
humain et n'a **pas** été exécuté.

**Appareils et sessions (lot 1).** `sion-gpui/src/ui/account_devices.rs` lit la forme
du moteur (`device_id`, `display_name`, `last_seen_ts`, `last_seen_ip`) au lieu du
camelCase de l'ancien client ; `parse_devices` ignore les entrées sans identifiant,
`DeviceRow::removable` refuse la session courante, la page (`render_account_devices`,
`account_devices.rs:101`) peint le badge « Session actuelle », l'état vide, l'état de
chargement, et relit la liste après suppression. Six tests purs
(`mod tests`, `account_devices.rs:288`) couvrent le parseur, l'appareil courant
inconnu, la liste « courant seulement », le compte à rebours du QR, les trois
étapes et l'activité d'une demande entrante.

**Avatar (lot 4).** Badge ✎ + infobulle sur `account-avatar`
(`account.rs:252-278`), opacité 0,5 et « … » dans le badge pendant l'envoi, message
inline ; `backend.rs:17-40` recadre au centre en carré 256 px et encode en JPEG
(qualité 90) avant `changer_avatar`, et refuse un fichier illisible ou trop lourd
(`gpui.avatarTooLarge`).

**Téléphone par QR (lot 3).** Entrée soumet le mot de passe, qui est conservé pour
régénérer (`dialogs.rs:956-971`) ; la modale peint le QR 240×240, les trois étapes,
le décompte à la seconde, le bouton de renouvellement (`dialogs.rs:1595`) et l'état
« téléphone connecté » (`dialogs.rs:1525`) ; la sonde `ProbePhone` interroge les
appareils toutes les 3 s (`backend.rs:193`, `1209-1219`) et la passation ferme la
modale puis ouvre la bannière.

**Bannière de vérification (lot 5).** `sion-gpui/src/ui/verification_banner.rs`
peint la demande entrante au-dessus de la carte de profil (pastille dans le rail,
dépliée en QR + étapes, ou en comparaison d'emojis avec « Identiques » /
« Différents »), ouvre la page Sécurité et mémorise sa fermeture. Elle est peinte
après le panneau Compte (`mod.rs:5139`) : panneau ouvert, elle se pose en haut de
celui-ci et reste cliquable.

**Ignorés, clé de récupération, finitions (lots 6-7).** Page « Utilisateurs
ignorés » avec déblocage et rafraîchissement (`settings.rs:415-455`), renouvellement
de clé masqué tant que le compte n'est pas vérifié, chevron et carte téléphone
(`account.rs:188-246`), confirmation de déconnexion
(`FormKind::LogoutConfirm`, `dialogs.rs:830` et `:1511`), libellé de la case de
suppression sur deux lignes.

*Preuves.* `bash build-scripts/verify-gpui-chat-appearance.sh --account-only` :

```
OK Compte FR : appareils, avatar, QR, bannière et déconnexion
OK parity-account : sion-gpui/artifacts/account/parity-account.png
OK Compte EN : panneau, appareils, QR et bannière
OK parity-account-en : sion-gpui/artifacts/account/parity-account-en.png
OK 1039 clés GPUI référencées dans les catalogues FR/EN
```

La non-régression du rail passe aussi (`check-gpui-feedback.py account-rail` → `OK
Compte : ancrage, nom/bannière simulés, pages et retours ; rail : ordre stable`).
Captures regardées dans `sion-gpui/artifacts/account/` :

- `01-profile.png` — badge ✎ lisible sur l'avatar, carte téléphone avec chevron.
- `02-avatar-busy.png` — avatar atténué, badge « … », « Enregistrement… ».
- `06-devices.png` / `06b-devices-bottom.png` — trois appareils, badge « Session
  actuelle » sur `APERCU`, corbeille seulement sur `PHONE`/`PORTABLE`.
- `09-devices-deleted.png` — ligne supprimée, liste rechargée, courant intact.
- `11-phone-qr.png` — QR 240 px, trois étapes, « Valable encore 3:30 »,
  « Annuler » ; `12`/`13` — renouvellement ; `14` — « Sion sur Pixel 8 » connecté.
- `15-verification-banner.png` — bannière QR au-dessus de la carte de profil ;
  `17-verification-emojis.png` — « Identiques » / « Différents » au haut du panneau
  Compte ouvert ; `18` — bannière fermée.
- `19-logout-confirm.png` — confirmation de déconnexion.
- `en-01…en-06` — même parcours en anglais, aucun libellé résiduel.

*Restes.* Le QR affiché (téléphone et bannière) est une charge `sion://` fictive :
il n'est scannable que dans l'aperçu, et `ProbePhone` n'a jamais vu de vrai
appareil. Aucune action réelle n'a été envoyée. Le lot 8 reste à faire.
