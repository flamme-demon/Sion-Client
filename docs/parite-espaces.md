# Parité « Espaces » GPUI ↔ client Tauri — 13 novembre 2026

Référence : `src/components/sidebar/GestionEspaces.tsx`, `NavigationEspaces.tsx`,
`BibliothequeEspace.tsx`, `InvitationEspace.tsx`, `DepartEspace.tsx`,
`ConservationPanel.tsx`, `ChoixLogoEspace.tsx`, `src/services/espacesService.ts`,
`bibliothequeEspaceService.ts`, `quitterEspace.ts`.

Fenêtre GPUI : `sion-gpui/src/ui/spaces.rs` (état `SpaceDialog`, rendu
`render_space_dialog`). Menu : `sion-gpui/src/ui/desktop.rs`
(`render_space_menu`). Orchestrations : `sion-gpui/src/backend.rs`
(`Query::SpaceOverview`, `Query::SpaceLibrary`, `Mutation::Space*`).
Textes : clés partagées `spaces.*` / `conservation.*` des catalogues
`public/locales` ; depuis le 19 novembre, trois clés natives s'y ajoutent pour
les échecs partiels (`gpui.spaceMemberBanned`, `gpui.spaceMembersUnreadable`,
`gpui.ui.space_partial`), les deux catalogues FR/EN restant alignés.

**État au 19 novembre 00:50.** Après `creer_espace`, plus aucune erreur ne
court-circuite le retour : lectures `details_salon`/membres et `m.room.member`
deviennent des `partial_failures`, un membre `ban` est signalé, et
`Backend::space_create_payload` renvoie toujours `{space, partial_failures}`
(test `un_echec_de_lecture_apres_creation_conserve_l_id_de_l_espace`). L'UI
affiche `gpui.ui.space_partial` avec `count` et conserve `created_space` pour
le retry. Le harnais `check-gpui-add-space.py` **n'a pas pu valider** ce
parcours : la sonde `add-space` n'apparaît jamais dans `preview-layout.json`
(au démarrage comme après fermeture du parcours, alors que le « + » pointillé
est peint sur la capture), donc le clic réel sur « + » et la reprise
`created_space` restent non prouvés graphiquement.

Le premier passage du scénario s'arrêtait à l'onglet Bibliothèque :
`render_space_library` posait deux fois `.hover` sur le même élément
(`self.control(...)` en pose déjà un), et GPUI panique en debug
(`hover style already set`, `vendor/gpui/src/elements/div.rs:671`). Les quatre
contrôles concernés (compteurs de bibliothèque, confirmation d'exclusion,
départ et confirmation de départ) utilisent maintenant `bare_control` avec leur
propre survol. La trace `preview-layout.json` est revenue au mécanisme
d'origine (écriture par `private_write` seulement quand un rectangle change) ;
les clés du menu sont purgées à chaque frame et celles de la fenêtre d'espace
sont effacées à l'ouverture, à la fermeture et au changement d'onglet. Le
`clear()` global et `preview_flush()` ajoutés pour masquer le panic sont
supprimés. Les libellés d'onglets tiennent désormais sans ellipse (colonne de
240 px, contenu 520 px comme la fenêtre Tauri) et le titre « Quitter cet
Espace ? » n'est plus dupliqué.

## Menu contextuel d'un espace

- [x] Trois entrées, dans l'ordre Partager l'invitation / Gérer l'Espace /
      Membres de l'Espace (clés `spaces.shareInvitation`, `spaces.manageSpace`,
      `spaces.members`).
      *Critère :* clic droit sur un espace → les trois libellés, dans cet ordre.
- [x] « Membres » absent quand l'espace est en invitation.
      *Critère :* clic droit sur l'espace `invite` → deux entrées seulement.
- [x] Clic gauche sur un espace en invitation : ouvre la fenêtre (vue invitation).
      *Critère :* la fenêtre montre `spaces.invitation`, sans onglets.
- [x] Lien d'invitation au format Tauri `lienEspace` :
      `https://matrix.to/#/<id encodé>?via=<serveur>` (serveurs du compte puis
      du vocal, trois au plus).
      *Critère :* unitaire `le_lien_d_invitation_reprend_le_format_du_client_tauri`
      + capture `preview-space-action.json` (`action: copy`, lien exact).
- [x] Retour visible « Copié » (toast court), échec → `spaces.shareFailed`.
      *Critère :* notification `spaces.copied` à la copie ; un lien vide ne
      produit pas de copie silencieuse.

## Fenêtre

- [x] Modale au niveau racine : scrim différé, clic dehors ferme, clic dedans
      ne ferme pas, Échap ferme, titre = nom de l'espace + bouton fermer.
      *Critère :* `space-dialog` dans `workspace`, `space-dialog-close`, Échap
      ferme (`UiAction::Close` prioritaire).
- [x] Colonne d'onglets icône + libellé (Général, Salons, Bibliothèque,
      Membres, Conservation, Accès) avec l'onglet actif en surbrillance ; la
      pastille du nombre d'invitations sur « Membres ».
      *Critère :* six clés `space-tab-*` dans la trace de rectangles, capture FR
      et EN par onglet.
- [x] Contenu défilable avec barre de défilement.
      *Critère :* `with_scrollbar("space-content-<onglet>")` + `scroll-thumb-*`
      présent quand le contenu dépasse.
- [x] Ligne de statut : `spaces.working` pendant une opération, message vert
      (`spaces.saved`) ou rouge (erreur backend).
      *Critère :* `space-status-line` + texte coloré après mutation.
- [x] État dédié portant l'identifiant d'espace et l'onglet ; caches asynchrones
      `(espace, valeur)` jetés si l'espace diffère.
      *Critère :* `SpaceDialog::cached` filtre par identifiant ; rouvrir sur un
      autre espace ne montre jamais les données du précédent.

## 1. Général

- [x] Gestion : formulaire nom (requis) + description multiligne + logo
      (sélection de fichier image, téléversement `changer_avatar_salon`) +
      Enregistrer (`spaces.saved`).
      *Critère :* `Mutation::SpaceEdit`, `Action::SpaceAvatar`, statut vert.
- [x] Sans gestion : identité en lecture seule (logo, nom, description ou
      `spaces.noDescription`).
      *Critère :* `space-identity` présent, aucun `space-field-name`.

## 2. Salons

- [x] Bouton `spaces.browseRooms` qui ouvre la fenêtre existante
      « Choisir des salons » (`UiAction::SpaceBrowse`).
      *Critère :* clic → `render_choose_rooms` pour le même espace.
- [x] Liste des enfants de la hiérarchie (`children_state`) avec nom et
      `spaces.private` / `spaces.common` selon `join_rule`.
      *Critère :* unitaire `les_enfants_de_l_espace_suivent_children_state...`.
- [x] « Rejoindre » si le salon n'est pas rejoint, **avec les serveurs `via`**
      (`Mutation::SpaceJoin` → `rejoindre_avec_via`).
      *Critère :* action `join` avec `via` non vide issu de `children_state`.
- [x] « Retirer » (`spaces.unlink`) si gestion : `m.space.child` vidé,
      `m.space.parent` vidé, accès commun nettoyé.
      *Critère :* action `unlink` + relecture de l'onglet.
- [x] `spaces.noRooms` si aucun enfant.
      *Critère :* texte présent quand la liste est vide.
- [x] Gestion : « Nouveau salon » (nom, vocal / salon commun / chiffré +
      `spaces.encryptedRoomHelp`) → `creer_salon_dans(..., Some(espace), false)`
      puis rattachement (`m.space.child`) et invitations des membres si commun.
      *Critère :* action `create-room` (nom/vocal/public/encrypted) puis liste
      actualisée.
- [x] Gestion : « Salon existant », liste déroulante des salons rejoints hors
      espace → `lierSalon` (`m.space.child` avec `via` + `m.space.parent`, accès
      commun selon `join_rule`).
      *Critère :* unitaire `les_salons_candidats_excluent_enfants_mp_et_bibliotheques`
      + action `link`.
- [x] Actualisation après chaque action.
      *Critère :* la mutation réussie jette les caches et redemande l'onglet.

## 3. Bibliothèque

- [x] État du salon `com.sion.space` (`Query::SpaceLibrary`) : chargement,
      indisponible, vide, membres / invitations / non invités / exclus.
      *Critère :* les quatre compteurs et leurs listes, capture `library`.
- [x] Créer (administrateur seulement, sinon `spaces.libraryAdminOnly`) :
      salon bibliothèque, désignation, invitations (`Mutation::SpaceLibraryCreate`).
      *Critère :* action `library-create`; bouton absent sans droits.
- [x] Synchroniser / inviter les membres manquants.
      *Critère :* action `library-invite`, invitations comptées.
- [x] Expulser / bannir (motif, case « empêcher le retour ») / rétablir, avec
      les règles `peutExpulser` / `peutBannir` / `peutRetablir`.
      *Critère :* actions `library-moderate` (`expulser`/`bannir`/`retablir`).
- [x] Réutilise les boards existants (`Query::Boards`, `Mutation::BoardInitialize`)
      sans dupliquer le portage : la bibliothèque d'espace n'est qu'un salon
      `com.sion.board` désigné par `com.sion.space`.
      *Critère :* aucun second chemin d'initialisation de board.

## 4. Membres

- [x] Titre + bouton actualiser.
      *Critère :* `space-members-refresh` relit `Query::SpaceOverview`.
- [x] Liste (avatar, nom, identifiant).
      *Critère :* `space-member-*` avec les trois champs.
- [x] Gestion : sélecteur de rôle 0/50/100 (`spaces.member` / `spaces.moderator`
      / `spaces.admin`) → `changerRoleEspace` (espace + salons communs enfants),
      message `spaces.rolePartial` avec le nombre d'échecs.
      *Critère :* action `role` avec `level`, statut partiel si `failures > 0`.
- [x] Sans gestion : libellé du rôle.
      *Critère :* aucun `space-role-*`, libellé texte à la place.
- [x] Invitations en attente (`spaces.pendingInvitations` avec `count`,
      `spaces.noPendingInvitations`, `spaces.awaitingAcceptance`) = états
      `m.room.member` en `invite`.
      *Critère :* unitaire `les_invitations_en_attente_sont_lues_sans_doublon`.
- [x] Gestion : invitation par recherche d'utilisateur (`rechercher_utilisateurs`
      + `inviter`) avec `spaces.invited`.
      *Critère :* action `invite` sur l'identifiant choisi.

## 5. Conservation

- [x] Panneau de conservation intégré à l'onglet (`Query::Conservation`,
      `Mutation::ConservationPreview` / `ConservationSave`) au lieu d'un
      formulaire séparé.
      *Critère :* action `conservation-preview` avec les changements de l'espace,
      puis `conservation-save` avec la révision.

## 6. Accès

- [x] `spaces.share` / `spaces.shareHelp`, lien en lecture seule,
      `spaces.copy` → « Copié ».
      *Critère :* action `copy` avec le lien `matrix.to` complet.
- [x] `spaces.leave` / `spaces.leaveHelp` → confirmation dans l'onglet
      (`DepartEspace`) : quitter l'espace et ses salons ou seulement l'espace,
      liste des salons avec les partages conservés par défaut.
      *Critère :* action `leave` avec la liste des salons sélectionnés, fermeture
      et désélection de l'espace.
- [x] `spaces.leaveRoomsFailed` / `spaces.leaveSpaceFailed` : l'espace reste
      rejoint tant qu'un salon n'a pas pu être quitté.
      *Critère :* `Mutation::SpaceLeave` s'arrête avant `quitter(espace)`.

## Vue invitation

- [x] `spaces.invitation`, `spaces.accept` (rejoindre avec `via`),
      `spaces.decline` (quitter + fermer), pas d'onglets.
      *Critère :* actions `join` (via) et `leave`, `space-tab-*` absent.

## Points d'entrée et ménage

- [x] Ancienne page de boutons `Page::Space` supprimée : `open_page` redirige
      vers la fenêtre ; `render_room_management` ne garde que les salons.
- [x] `UiAction::AdminManageSpace`, l'en-tête de la barre latérale et le menu
      contextuel ouvrent la même fenêtre.
- [x] `FormKind::SpaceRename/SpaceTopic/SpaceInvite/SpaceLeave/SpaceAttach/SpaceDetach`
      retirés (plus d'appelant).

## Vérification

- [x] `bash build-scripts/run-gpui.sh --check` (dernier passage : aucune erreur)
- [x] `bash build-scripts/run-gpui.sh --test -- --test-threads=1`
      (`test result: ok. 135 passed; 0 failed; 3 ignored`)
- [x] `python3 build-scripts/check-gpui-translations.py`
      (`OK 940 clés GPUI référencées dans les catalogues FR/EN`)
- [x] `bash build-scripts/verify-gpui-chat-appearance.sh --spaces-only`
      (scénarios `parity-spaces` et `parity-spaces-en` complets, sans
      `try/except` de contournement ; `grep '[panic]'` vide ; captures dans
      `sion-gpui/artifacts/spaces`, 13 PNG par langue)
- [x] Clic droit réel du menu (xdotool, pas le hook) sur les deux passages
      FR/EN ; le hook reste le repli documenté si X ne délivre pas le bouton 3.
- [x] Défilement de la bibliothèque débordante : `scroll-thumb-space-content-library`
      présent, confirmé par assertion avant la capture `library-remove`.
- [x] Non-régression : `check-gpui-admin.py` (8 et 1512 comptes, OK),
      `check-gpui-controls.py` (éditeurs, rail, menu membre ; `parity-shortcuts`
      OK au second essai après un clic xdotool manqué),
      `check-gpui-feedback.py account-rail` (compte + rail), et
      `check-gpui-share-stream.py` (PiP, 120 frames, rejoindre/quitter).
- [ ] Serveur Matrix réel : droits réels, fédération `via`, téléversement du
      logo sur un vrai média, conservation appliquée par le serveur.
- [ ] Vrai GPU / Wayland : rendu de la modale hors Xvfb.
