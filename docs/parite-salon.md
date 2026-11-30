# Parité du menu et des paramètres d'un salon

État au 15 novembre 2026, branche `feat/gpui-interface`. Référence Tauri :
`src/components/sidebar/ChannelItem.tsx` (menu contextuel), `ConfirmationDepartSalon.tsx`,
`ConservationSalon.tsx`, `GestionEspaces.tsx` (anatomie des fenêtres de gestion
d'Espace), `NavigationEspaces.tsx` (nettoyage des MP vides). Côté GPUI :
`sion-gpui/src/ui/room_settings.rs`, `ui/mod.rs` (actions), `ui/preview.rs`
(fixtures), `build-scripts/check-gpui-room-settings.py`.

## Ce que fait Tauri

- **Clic droit sur un salon** : deux entrées seulement — « Quitter le salon »
  (confirmation, déconnexion vocale préalable) et « Conservation » pour un
  salon qui n'est ni MP, ni bibliothèque, ni Espace. Aucune fenêtre de
  paramètres de salon : les onglets Général / Salons / Bibliothèque / Membres /
  Conservation / Accès de `GestionEspaces.tsx` ne s'ouvrent que pour un
  **Espace**.
- **Clic droit sur un MP** : « Quitter cette conversation » uniquement.
- **Clic droit sur l'onglet « Conversations privées »** : règle de nettoyage
  des MP dont je suis le seul membre vivant (`NavigationEspaces.tsx`), avec
  `window.confirm` puis départ séquentiel.
- **Aucun réglage de notifications par salon** dans Tauri. Les notifications
  sont globales (Paramètres → Notifications, `notificationsMessages.ts`) ; il
  n'existe ni sourdine ni niveau par salon.

## Ce que fait GPUI

### Menu contextuel

Le vrai clic droit (rail large, tuile compacte et onglet MP) ouvre un menu
ancré, borné à la fenêtre, avec les entrées suivantes :

| Entrée | Salon gérable | Salon sans droits | MP | Onglet MP |
|---|---|---|---|---|
| Marquer comme lu | oui | oui | oui | — |
| Paramètres du salon | oui | oui (lecture seule) | oui (infos du MP) | — |
| Inviter | si `moi >= niveau_invitation` | non | non | — |
| Copier le lien | oui | oui | oui | — |
| Conservation | si `moi >= niveau_etat` | non | non | — |
| Quitter | oui | oui | oui | — |
| Nettoyer les conversations vides | — | — | — | oui |

Ajouts volontaires demandés : « Paramètres du salon », « Inviter », « Copier le
lien » et « Marquer comme lu » au clic droit. Le menu de l'onglet MP ne propose
que le nettoyage, comme Tauri.

« Copier le lien » écrit le lien `matrix.to` du salon (même encodage que
`space_link` : identifiant encodé + `via=` des serveurs du compte et du vocal)
dans le presse-papiers et affiche le toast « Copié », comme le menu des
espaces. Le hook d'aperçu relit le presse-papiers (champ `clipboard`) et le
vérificateur le relit aussi par un client X indépendant (Tk) : la preuve porte
sur l'écriture réelle, pas sur la construction de l'action.

### Fenêtre « Paramètres du salon »

Anatomie reprise de « Gérer l'Espace » : colonne d'onglets à gauche, contenu
défilant, ligne de statut en bas, fermeture par la croix, le fond ou Échap.
Six onglets, tous conditionnés aux droits réels (`m.room.power_levels`) :

| Onglet | Contenu | Sans droits |
|---|---|---|
| Général | nom, sujet, « Enregistrer le nom et le sujet », Type en lecture seule avec son aide, identifiant copiable | identité et identifiant en lecture seule, aucun champ ni Enregistrer |
| Accès | règle d'accès (public / restreint à l'Espace / invitation), historique, adresse publiée éditable (alias canonique), lien d'invitation | valeurs en lecture seule, aucun choix cliquable, aucune édition d'adresse |
| Rôles | sept seuils (`events_default`, invitation, exclusion, bannissement, état, gestion des pouvoirs, épinglage) et niveau par membre (0/50/100) | aucun seuil ni sélecteur, rôles affichés seulement |
| Membres | liste, invitations en attente, bannis avec débannissement, recherche et invitation | liste et rôles en lecture, ni débannissement ni invitation |
| Conservation | durée effective, case illimité, jours, aperçu avant application | durée et mention « administrateurs seulement », aucun contrôle |
| Avancé | chiffrement (confirmation explicite), version du salon, versions des clients, départ avec confirmation | chiffrement absent, départ toujours possible |

Détails de la fenêtre :

- Le **logo** s'édite depuis l'**en-tête** : vignette 36 px cliquable avec badge
  crayon et infobulle localisée quand le compte a le droit de renommer ; simple
  vignette sans badge ni clic sinon. Il ouvre le même flux que l'ancien bouton
  (sélecteur de fichier puis éditeur de recadrage 256 px).
- **Enregistrer le nom et le sujet** est le libellé exact du bouton, placé sous
  le champ Sujet. Il reste grisé tant que la saisie ne diffère pas des valeurs
  chargées, et pendant l'envoi ; au succès, les valeurs chargées sont mises à
  jour et il redevient grisé.
- **Identifiant du salon** : le bouton dit « Copier l'identifiant » et copie
  l'identifiant brut (`!…`). Le lien `matrix.to` reste dans Accès et dans le
  partage.
- **Type** : lecture seule (le type vocal/texte est fixé dans `m.room.create`)
  avec l'aide « Fixé à la création du salon, non modifiable ».
- **Adresse publiée** : l'alias canonique Matrix (`#nom:domaine`), expliqué par
  une ligne d'aide. Modifiable avec le droit d'écrire `m.room.canonical_alias` :
  champ « # … :domaine », boutons Publier / Retirer ; le moteur fait
  `PUT /directory/room/{alias}` (ou `DELETE`) puis pose
  `m.room.canonical_alias` (`sion-matrix::CoeurMatrix::publier_alias_salon`).
  Un alias déjà pris remonte « Cette adresse est déjà utilisée par un autre
  salon ».
- **Pendant une opération** (busy) : tout le contenu modifiable est grisé
  (opacité) et un voile absorbe les clics ; les onglets et la croix restent
  utilisables. Le contrôle cliqué affiche « … ».
- **Après une mutation** : la valeur envoyée est appliquée tout de suite à
  l'aperçu (sélection, seuil, chiffrement, alias) et conservée tant que la
  relecture ne l'a pas confirmée. Cause : la relecture lit le magasin local de
  matrix-sdk (`get_state_events`), pas le serveur ; l'événement d'état n'y
  entre qu'à la synchro suivante, donc la relecture immédiate renvoyait
  l'ancienne valeur et réaffichait l'ancienne sélection. Une synchro
  suivante relit l'aperçu (au plus une fois toutes les deux secondes) et
  libère la valeur une fois confirmée.

Payloads de mutation écrits par le hook d'aperçu et assertés :
`edit` (name, topic), `join-rule` (rule, allow), `history` (value), `power`
(key/level ou user/level), `unban`, `invite`, `conservation-preview`
(roomId, policy), `encryption` (confirmed), `alias` (alias vide pour retirer),
`leave`. Les garde-fous de niveau
refusent l'auto-rétrogradation, un pair de niveau égal ou supérieur et un
niveau qui dépasse le mien, sans écrire de payload.

### Informations d'un MP

La même fenêtre affiche l'identité, le nombre de membres, l'identifiant, le
lien et le départ avec confirmation (`channels.leaveConversationConfirm`).
Aucun onglet de gestion n'est monté.

### Nettoyage des MP vides

La règle de Tauri est reprise telle quelle : MP rejoint, sans participant
vocal, dont je suis le seul membre (`clean_dm_rule`, testée). La confirmation
liste les conversations concernées, puis un payload `clean-dms` porte les
identifiants ; l'aperçu retire les lignes. Le serveur n'est jamais appelé par
l'exécuteur GPUI : tout passe par `Action::Query` / `Action::Mutate`.

## Écarts assumés

- **Fenêtre de paramètres par salon** : absente de Tauri, ajoutée ici à la
  demande. Elle reprend l'anatomie des fenêtres d'Espace, pas leur contenu
  (pas d'onglet Salons/Bibliothèque pour un salon).
- **Onglets Rôles et Avancé** : ajoutés pour couvrir les seuils de pouvoir,
  le chiffrement, les versions et le départ ; Tauri ne les expose pas pour un
  salon.
- **Entrées de menu supplémentaires** : paramètres, invitation, copie du lien
  et marquage lu, demandées explicitement ; la conservation reste masquée
  sans droit de gestion, alors que Tauri l'affiche puis laisse le serveur
  refuser.
- **Notifications par salon** : absentes des deux clients ; rien à porter.
  Les préférences de notification restent globales (Paramètres →
  Notifications).

## Preuves

`bash build-scripts/verify-gpui-chat-appearance.sh --room-settings-only` :

- `OK salon : menu large et compact, copie du lien, marquage lu, 6 onglets,
  renommage, accès, rôles et garde-fous, bannis, invitation, conservation,
  chiffrement confirmé, départ, lecture seule et nettoyage des MP`
- copie du lien relue par un client X (Tk) en plus du hook ; copie de
  l'identifiant brut ; logo d'en-tête (36 px, badge) cliquable avec droits et
  inerte sans droits ; Enregistrer grisé → actif → grisé ; visibilité
  « invited » conservée malgré une relecture qui renvoie « shared » ;
  publication/retrait d'alias ; voile d'occupation avec « … » sur le contrôle
  cliqué et onglets toujours actifs
- `OK salon EN : menu et six onglets capturés`
- `OK parity-room-settings` et `OK parity-room-settings-en`

Les trois menus sont ouverts par un vrai clic droit (reçu par le log : « ouvert
par clic droit »), avec un seul nouvel essai puis le hook de secours. Les
captures `sion-gpui/artifacts/room-settings/*.png` ont été regardées : menu
large et compact, six onglets FR, garde-fou de niveau, lecture seule, MP,
nettoyage, et les équivalents EN.

Limites : fixtures Xvfb/Lavapipe, aucun serveur ni compte réel ; les mutations
sont des payloads de hook, pas des écritures Matrix. Le clavier n'est pas
exercé au-delà d'Échap dans cette fenêtre. La copie du presse-papiers est
prouvée sous X11 (hook + client Tk) ; sur Wayland, la série envoyée à
`wl_data_device.set_selection` vient désormais du dernier événement d'entrée
(clavier ou souris) au lieu du seul clavier — un clic de menu n'a pas de série
clavier, ce qui pouvait laisser le presse-papiers vide ; ce correctif n'a pas
été reproduit sur la session Wayland de l'utilisateur, il est préventif.
