# Parité — menu d'administration du serveur

Audit de lecture seule du 15 novembre 2026, branche `feat/gpui-interface`.
Référence : client Tauri/React (`src/components/layout/AdminPanel.tsx` et les
composants qu'il ouvre). Port : `sion-gpui/src/ui/admin_menu.rs` et
`sion-gpui/src/admin.rs`. Aucun fichier de code n'a été modifié ; seul ce
document est créé.

Ce document remplace le constat « bouton dédié de gestion du serveur » de
`docs/parite-gpui.md` (lignes 106-107 de la version courante) par un inventaire
ligne à ligne. Les vérifications graphiques citées ont été exécutées aujourd'hui
sur la même arborescence que le binaire (`src-tauri/target/debug/sion-gpui`,
aucun source plus récent que lui) ; les captures sont dans
`sion-gpui/artifacts/admin-nov9/` et `sion-gpui/artifacts/remainder-nov9/`.

Synthèse : 73 comportements inventoriés — 38 conformes, 16 partiels, 10 absents,
3 cassés, 2 divergents assumés et 4 ajouts propres à GPUI. Le panneau est
utilisable et ses parcours fictifs passent ; ce qui manque est surtout
l'**alerte d'inscription hors panneau**, le **défilement des listes longues**,
la **création de salon rattachée à l'Espace** et une série de finitions
visibles (pastille ADMIN, infobulles, confirmation dans la ligne).

## 1. Harnais : ce qui existe réellement

| Commande | Résultat observé |
| --- | --- |
| `bash build-scripts/verify-gpui-chat-appearance.sh --admin-only` | **N'existait pas** au moment de l'audit (`verify-gpui-chat-appearance.sh:3` refusait tout drapeau hors liste). **Ajouté depuis** (`:74`) : le drapeau renvoie à `verify-gpui-admin.sh` et sort. |
| `bash build-scripts/verify-gpui-admin.sh` | Point d'entrée réel du lot : build, puis `check-gpui-admin.py`, puis `check-gpui-remainder.py admin member`, puis tests et contrôle des traductions (`verify-gpui-admin.sh:6-16`). |
| `python3 build-scripts/run-gpui-headless.py -- python3 build-scripts/check-gpui-admin.py` | **OK** — à l'audit `OK administration: 8 accounts, 8 rendered rows, …` ; après le lot, `OK administration: 5 accounts, 5 rendered rows, …` (fixture à 5 comptes) et `OK administration: 1512 accounts, 9 rendered rows, …`. `report.json` : recherche, confirmation de salle, réponse périmée ignorée, révocation, pastille et défilement à `true`. |
| `… check-gpui-remainder.py admin member` | **OK** — `OK admin : deux boutons, ouverture du salon, autre espace et mode réduit` et `OK non-admin : outils d’administration absents`. |
| Sonde `parity-admin-member` (écrite pour cet audit, hors dépôt) | **OK** — `server_admin: False`, aucun `admin-panel` / `header-admin` / `rail-admin` / `account-admin` dans la trace de disposition. |
| `python3 build-scripts/check-gpui-translations.py` | **OK** — `975 clés` à l'audit, `1039 clés GPUI référencées dans les catalogues FR/EN` après le lot. |

Les scénarios `parity-admin-*` sont fournis par `sion-gpui/src/ui/preview.rs:12`
et `:280-300` (profil fictif, `administrateur` faux pour `parity-admin-member`).

## 2. Inventaire des comportements

Légende : **OK** = conforme, **Partiel** = présent mais incomplet ou différent,
**Cassé** = présent et fautif, **Absent** = non porté, **Divergent** = choix
volontairement différent de Tauri (à valider ou à documenter comme dérogation),
**Ajout** = existe seulement dans GPUI (à assumer ou retirer).

### 2.1 Accès, visibilité, fermeture

| Comportement Tauri | État GPUI | Preuve | À faire | Moteur disponible ? |
| --- | --- | --- | --- | --- |
| Panneau latéral droit de 280 px, ouvert par le bouton d'en-tête, le bouton du rail et le menu du profil | OK | `AdminPanel.tsx:66-74`, `App.tsx:442` ; `desktop.rs:331-333`, `838-840` ; `navigation.rs:705-706` ; `account.rs:350-357` ; `panel.png` | — | UI seule |
| Pastille rouge du nombre d'inscriptions en attente **sur le bouton d'en-tête**, avant toute ouverture | Absent | `ServerHeader.tsx:143-166` (pastille) et `:263` (menu profil) ; `admin_control` GPUI n'a pas de badge (`navigation.rs:92-110`) ; aucune pastille sur `panel.png` | Calculer un compteur global et le peindre sur `header-admin`/`rail-admin` | Partiel : la donnée existe (`Query::AdminAccounts`), la découverte permanente est à câbler |
| Bouton du rail visible seulement pour un administrateur | OK | `RailServeurs.tsx:62` ; `desktop.rs:838-839` ; `check-gpui-remainder` admin | — | UI |
| Entrée « Admin Continuwuity » dans le menu du profil | Partiel | `ServerHeader.tsx:252` (`admin.title`) ; `account.rs:350-357` (`gpui.ui.server_administration`, « Administration du serveur ») | Réutiliser `admin.title` ou assumer le libellé | UI |
| Aucun outil d'administration pour un non-admin | OK | `RailServeurs.test.tsx:99-106` ; sonde `parity-admin-member` ; `admin-member-no-tools.png` | — | UI |
| Fermeture par clic extérieur, Échap et bouton | OK | `AdminPanel.tsx:19` ; `admin_menu.rs:482-495` (clic extérieur), `452-481` (Échap) ; `remainder admin` (Échap) | — | UI |
| Une démotion ferme le panneau et coupe les requêtes en cours | OK | `useAdminStore.ts:100-130` (poll 15 s) ; `mod.rs:1236-1237` ; `check-gpui-admin` (étape `revoke`) | — | Oui (`ServerNavigation`) |
| Mobile : panneau plein écran avec flèche de retour | Partiel | `AdminPanel.tsx:21-63` (flèche + engrenage + titre) ; `mod.rs:4808-4814` et `admin_menu.rs:943-956` (plein écran, croix au lieu de la flèche) | Flèche de retour explicite | UI |

### 2.2 Panneau et cartes

| Comportement Tauri | État GPUI | Preuve | À faire | Moteur disponible ? |
| --- | --- | --- | --- | --- |
| En-tête engrenage + « Admin Continuwuity » (15 px, semi-gras) | OK | `AdminPanel.tsx:75-83` ; `admin_menu.rs:906-923` ; `panel.png` | — | UI |
| Ordre : actions, inscriptions, utilisateurs, salons, serveur | OK | `AdminPanel.tsx:85-89` ; `admin_menu.rs:971-975` ; `panel.png` | — | UI |
| Panneau défilable avec barre | OK | `AdminPanel.tsx:73` ; `admin_menu.rs:958-993` (`with_scrollbar("admin", …)`) | — | UI |
| Trois actions pleine largeur, icône + libellé, survol | OK | `AdminActions.tsx:252-296` ; `admin_menu.rs:663-711` ; `panel.png` | Ajouter les infobulles (`title` côté Tauri) | UI |
| — | **Ajout** : menu « … » en bas du panneau (commande libre + `!admin token list`) | `admin_menu.rs:976-992` ; `panel.png` (un « ... » orphelin en bas à gauche, sans libellé ni bordure) | Nommer ce contrôle, le sortir du flux ou le supprimer ; lui donner un `record_bounds` | UI |
| — | **Ajout** : bouton « ouvrir le salon d'administration » dans l'en-tête | `admin_menu.rs:924-936` (`open-admin-room`) | — | Oui |
| Bloc « Tokens d'inscription » (présent seulement dans le panneau **mobile** Tauri, entre les admissions et les statistiques) | Partiel | `AdminPanel.tsx:56-60` (mobile) contre `:85-89` (bureau, sans tokens) ; `RegistrationTokens.tsx:14-44` (extraction), `131-146` (bandeau « inscription limitée »), `148-182` (compte, erreur, liste) ; GPUI : simple entrée de menu qui ouvre `FormKind::AdminCommand` prérempli `!admin token list` (`admin_menu.rs:984-989`) et affiche la réponse brute | Porter l'analyse des tokens et ses états, ou documenter que seule la commande brute est offerte | Oui (`commande_admin`) ; l'analyse est du code à porter |

### 2.3 Créer un salon

| Comportement Tauri | État GPUI | Preuve | À faire | Moteur disponible ? |
| --- | --- | --- | --- | --- |
| Modale : titre, nom, Texte/Vocal, Public/Invitation, Clair/Chiffré, encart d'avertissement, Annuler/Créer | OK | `AdminActions.tsx:300-514` ; `admin_menu.rs:1593-1651` ; `create.png` | — | UI |
| **Le salon est créé dans l'Espace actif**, lié à lui et ses membres sont invités | Cassé | `matrixService.ts:1697-1705` → `creerSalonDansEspace` (`verifierResponsable`, `core.creerSalon(..., espace, ...)`, `lierSalon`, `inviterMembresEspace`) ; GPUI vide la cible : `admin_menu.rs:440-450` (`o.room.clear()`), `dialogs.rs:75-81` (cible calculée puis effacée), et le contrôle l'exige (`check-gpui-admin.py:47`, « Server creation inherited the active Space ») | Trancher : rattacher à l'Espace actif comme Tauri (recommandé pour la parité), ou documenter le salon hors espace comme choix assumé | Oui : `creer_salon_dans(nom, vocal, public, chiffre, Some(espace), …)` et `Mutation::CreateRoom` accepte déjà `room` |
| Refus explicite quand des Espaces existent mais aucun n'est actif | Absent | `matrixService.ts:1700-1701` (erreur) ; GPUI crée quand même un salon détaché | Aligner avec la ligne précédente | Oui |
| Bouton de validation « Créer » (`channels.create`) | Partiel | `AdminActions.tsx:509` ; `admin_menu.rs:1684-1688` (`admin.actions.createRoom`, « Créer un salon ») ; `create.png` | Utiliser `channels.create` | UI |
| Champ sans libellé, `placeholder` « Nom du canal » | Partiel | `AdminActions.tsx:327-346` ; GPUI affiche un libellé « Nom » au-dessus (`create.png`) | — (acceptable) | UI |

### 2.4 Gérer les permissions

| Comportement Tauri | État GPUI | Preuve | À faire | Moteur disponible ? |
| --- | --- | --- | --- | --- |
| Liste des comptes locaux + administrateurs du serveur, administrateurs d'abord puis alphabétique | OK | `AdminActions.tsx:34-125` ; `admin.rs:312-362` (`list-users` + `admins_serveur`) ; `admin_menu.rs:1386-1416` ; `permissions.png` | — | Oui |
| Pastille « ADMIN » sur chaque administrateur | **Absent** | `AdminActions.tsx:579-592` ; `admin_menu.rs:1031-1049` : la pastille n'est rendue que dans le mode admission ; `permissions.png` n'en montre aucune, y compris sur la ligne « Rétrograder » | Peindre la pastille aussi en mode permissions | UI (le champ `admin` est dans le payload) |
| Bouton « Promouvoir » / « Rétrograder » | OK | `AdminActions.tsx:598-623` ; `admin_menu.rs:1086-1104` | — | Oui |
| L'administrateur peut agir sur son propre compte | Divergent | `AdminActions.tsx` ne filtre pas soi-même ; GPUI exclut toute action sur soi : `admin_menu.rs:1059` | Décider et documenter (l'interdiction évite de se retirer ses droits) | UI |
| Promotion : `make-user-admin` + `force-join-room` du salon admin + niveau 100 partout où l'on est admin | OK | `AdminActions.tsx:166-208` ; `admin.rs:427-469` | — | Oui |
| Rétrogradation : `force-demote` du robot dans chaque salon non-MP + `force-leave-room` du salon admin | Partiel (mécanisme différent) | `AdminActions.tsx:209-223` ; `admin.rs:470-498` : niveau 0 par événement d'état + `force-leave-room` | Vérifier sur un vrai serveur que le drapeau d'administration tombe bien (aucune preuve réelle à ce jour) | Oui : `changer_niveau` et `commande_admin("!admin users force-demote …")` |
| Comptes désactivés visibles dans la liste | Divergent | `AdminActions.tsx:106-117` ne filtre pas ; GPUI masque `inactive` (`admin_menu.rs:1392`) | Décider (masquer est cohérent avec les admissions) | UI |
| — | **Ajout** : champ de recherche dans la modale | `admin_menu.rs:1198-1205` (`members.search`) | — | UI |
| États chargement / vide / erreur | OK | `AdminActions.tsx:546-550`, `627-631` ; `admin_menu.rs:1417-1431` | — | Oui |
| — | **Ajout** : confirmation avant promotion/rétrogradation | `dialogs.rs:1360-1400` ; `AdminActions.tsx:599` agit directement | — (garde-fou) | UI |
| Pied de la modale : « Annuler » | Partiel | `AdminActions.tsx:635-650` (`auth.cancel`) ; `admin_menu.rs:1433-1438` (`chat.close`, « Fermer ») | Utiliser `auth.cancel` pour cette modale | UI |

### 2.5 Espaces, salons et MP

| Comportement Tauri | État GPUI | Preuve | À faire | Moteur disponible ? |
| --- | --- | --- | --- | --- |
| Modale : titre, description, recherche, filtres avec compteurs, groupes, lignes, pied « Fermer » | OK | `GestionSalonsServeur.tsx:112-151` ; `admin_menu.rs:1211-1246`, `1302-1323`, `1433-1438` ; `rooms.png` | — | Oui |
| Nom du serveur en sous-titre sous le titre | Absent | `GestionSalonsServeur.tsx:114` ; `admin_menu.rs:1439-1445` (titre seul) | Ajouter le nom d'hôte | Oui (URL du homeserver déjà connue) |
| Description **avant** la recherche | Partiel | `GestionSalonsServeur.tsx:116-117` ; GPUI rend la recherche puis la description (`admin_menu.rs:1198-1205` puis `1212-1217`), visible sur `rooms.png` | Inverser | UI |
| Barre de défilement dans la liste | **Cassé** | `admin_menu.rs:1303-1323` : `list(...)` sans `with_scrollbar` ni `Scrollbar` ; `rooms.png` annonce « Salons · 6 » et n'affiche que 2 lignes sans barre ; `large/rooms.png` idem ; `small.png` (3ᵉ carte coupée au ras du pied) | Ajouter la barre (overlay 8 px) et vérifier au trackpad | UI |
| En-tête de groupe avec icône | Partiel | `GestionSalonsServeur.tsx:128` (`icone(type)`) ; `admin_menu.rs:1306-1314` (texte + compteur seulement) | Ajouter l'icône | UI |
| Sous-titre « Vocal » / « Texte » pour un salon | Partiel | `GestionSalonsServeur.tsx:132` ; `admin_menu.rs:1487-1492` affiche le libellé du groupe (« Salons ») | Utiliser `channels.typeVoice` / `channels.typeText` | UI |
| Noms des salons non rejoints lus dans la hiérarchie des Espaces | Absent | `GestionSalonsServeur.tsx:57-67` (`hierarchieEspace` par lots de 4) ; `admin_menu.rs:109-167` ne lit que `self.rooms` ; un salon absent du cache affiche « Nom indisponible » (`admin_menu.rs:148`) | Interroger `Query::SpaceHierarchy` par Espace et mettre en cache par identifiant | Oui : `hierarchie_espace`, `Query::SpaceHierarchy` |
| Confirmation de suppression **dans la ligne** concernée | **Cassé** (détachée) | `GestionSalonsServeur.tsx:139-143` (bloc dans la ligne) ; `admin_menu.rs:1331-1383` (bloc unique en bas de la modale) ; `room-confirm.png` : le bandeau est sous la liste, séparé de la ligne « Annonces » par deux autres salons | Rendre la confirmation dans la ligne, ou l'ancrer à la ligne sélectionnée | UI |
| « Gérer » pour un Espace rejoint | OK | `GestionSalonsServeur.tsx:135` ; `admin_menu.rs:1502-1513` ; `mod.rs:2482-2486` | — | Oui |
| Suppression : `force-leave-room` de chaque membre puis blocage du salon | OK | `GestionSalonsServeur.tsx:86-101` ; `admin.rs:168-232` | — | Oui (`commande_admin`, `requete_admin`) |
| MP non supprimables, salon d'administration exclu | OK | `GestionSalonsServeur.tsx:136`, `:44` ; `admin_menu.rs:113-116`, `1514` ; `direct-messages.png` (aucun bouton Supprimer) | — | Oui |
| Distinction « aucun résultat pour cette recherche » / « aucun salon » | Partiel | `GestionSalonsServeur.tsx:147` ; `admin_menu.rs:1324-1330` affiche toujours `noMatchingRooms` | Distinguer selon la recherche | UI |
| Classification espaces / salons / MP / bibliothèques / autres | OK | `utils/salonsServeur.ts:37-56` ; `admin_menu.rs:109-167` + test unitaire `:1814-1836` | — | Oui |
| Échecs partiels de retrait des membres signalés | OK (mieux) | `GestionSalonsServeur.tsx:95` (avalé) ; `admin.rs:202-211` + `admin_menu.rs:370-377` (`gpui.adminPartialLeave`) | — | Oui |

### 2.6 Admissions

| Comportement Tauri | État GPUI | Preuve | À faire | Moteur disponible ? |
| --- | --- | --- | --- | --- |
| Carte « Inscriptions en attente », compteur, bouton d'actualisation, chargement, état vide | OK | `PendingUsers.tsx:206-268` ; `admin_menu.rs:719-791` ; `panel.png` | — | Oui |
| Pastilles « Suspendu » / « Token » | OK | `PendingUsers.tsx:298-326` ; `admin_menu.rs:1031-1049` ; `panel.png` | — | Oui |
| Boutons ✔ / ✗ avec infobulle | Partiel | `PendingUsers.tsx:342`, `:361` (`title`) ; `admin_menu.rs:1060-1084` : glyphes sans `tooltip` | Ajouter les infobulles (clés existantes) | UI |
| Approuver = réactiver + `force-join-room` du périmètre d'admission | OK | `PendingUsers.tsx:98-181` ; `admin.rs:381-421`, `247-310` | — | Oui |
| Rejeter = `!admin users deactivate` | OK (+ confirmation GPUI) | `PendingUsers.tsx:183-194` ; `admin.rs:422-426` ; `dialogs.rs` (`FormKind::AdminAccount`) | — | Oui |
| Phrase de périmètre « La validation ajoute les comptes à « … » et à ses salons communs. » | Absent | `PendingUsers.tsx:203` (`spaces.approvalScope`) ; rien dans `render_admin_panel` | Afficher le nom de l'Espace au-dessus de la carte | Oui (scope déjà calculé) |
| Découverte en direct : avis d'inscription du serveur, re-vérification toutes les 2 min, `list-users` horaire, pastille globale | Absent | `usePendingUsersStore.ts:26-40`, `212-235` (écoute des avis + intervalles) ; GPUI ne lit qu'à l'ouverture (`admin_menu.rs:239-241`) et au bouton (`388-395`) | S'abonner aux messages du salon d'administration et rafraîchir la carte + la pastille | Partiel : le flux de messages existe, l'abonnement est à écrire |
| Sans Espace actif alors que des Espaces existent : tous les comptes isolés sont listés + erreur de périmètre | Partiel | `usePendingUsersStore.ts:100-102` (liste vide ⇒ tous isolés) ; `admin.rs:286-289` (erreur) ⇒ GPUI n'affiche que les suspendus, et l'erreur de périmètre apparaît dans la carte au lieu d'un texte de portée | Afficher l'erreur de périmètre en tête de carte, sans perdre la liste | Oui |
| Échecs partiels d'admission signalés | OK | `PendingUsers.tsx:110-118` ; `admin.rs:411-419` et `admin_menu.rs:1563-1568` | — | Oui |

### 2.7 Statistiques

| Comportement Tauri | État GPUI | Preuve | À faire | Moteur disponible ? |
| --- | --- | --- | --- | --- |
| « Utilisateurs connectés » (N/A sous moteur Rust : le clic n'ouvre rien dans ce mode) | OK | `AdminStats.tsx:43-50`, `:134` ; `admin_menu.rs:800-809` (« N/A », sans action) | — | Non : la présence n'est pas synchronisée (même limite que Tauri) |
| « Enregistrés » = `local_user_count`, cliquable → liste | Partiel | `AdminStats.tsx:61-92`, `200-277` ; `admin.rs:116-120` ; `admin_menu.rs:810-816`, `1209` | Titre de la modale avec « (n) » ; trancher la source (Tauri = membres des salons, GPUI = `list-users`) | Oui |
| Salons vocaux / texte (calcul local) + total Matrix (API) | OK | `AdminStats.tsx:34-35`, `141-143` ; `admin_menu.rs:817-852` | — | Oui |
| Version, uptime, mémoire (deux commandes au robot) | OK | `AdminStats.tsx:94-128`, `147-152` ; `admin.rs:114-158` ; `admin_menu.rs:853-905` | — | Oui (`commande_admin`, `requete_admin`) |
| Rafraîchissement périodique | Partiel | `AdminStats.tsx:123` (60 s pour uptime/RAM) et `useAdminStore.ts` (15 s pour les compteurs) ; GPUI : 60 s pour stats + santé (`admin_menu.rs:243-264`) | Passer les compteurs à 15 s | Oui |
| Erreur partielle de statistiques signalée | OK (mieux) | `admin.rs:121-131` ; `admin_menu.rs:886-905` (`gpui.adminStatsPartial`) | — | Oui |
| États « … » / « N/A » pendant le chargement | OK | `AdminStats.tsx:22-26` ; `admin_menu.rs:795-799` | — | Oui |

### 2.8 Erreurs et cas dégradés

| Comportement Tauri | État GPUI | Preuve | À faire | Moteur disponible ? |
| --- | --- | --- | --- | --- |
| Erreur de chargement des comptes visible et récupérable | OK | `admin_menu.rs:756-764` ; `accounts-error.png` ; `recovered.png` | Ne pas afficher « Aucune inscription en attente » **sous** l'erreur (`admin_menu.rs:765-777`) | Oui |
| Réponses périmées ignorées après changement d'Espace | OK (mieux) | `admin_menu.rs:186-202`, `335-344` ; `check-gpui-admin` (`late-error`) ; `usePendingUsersStore.ts:61` | — | UI |
| Endpoint de suspension absent (`M_UNRECOGNIZED` / 404) traité sans bloquer l'admission | OK | `adminService.ts:118-148` ; `admin.rs:338-355`, `397-410` | — | Oui |
| Compte inexistant ou désactivé exclu des admissions | OK | `adminService.ts:135-139` ; `admin.rs:347-350` ; `pending()` testé | — | Oui |

### 2.9 Hors panneau, même droit

| Comportement Tauri | État GPUI | Preuve | À faire | Moteur disponible ? |
| --- | --- | --- | --- | --- |
| Menu du membre : « Suspendre » **ou** « Réactiver » selon l'état | Partiel | `UserContextMenu.tsx:175-190`, `585-605` (bascule) ; `member_menu.rs:454-461` puis `:165` : envoie toujours `AdminAccount("suspend")`, le libellé « Réactiver » (`dialogs.rs:48`) n'est jamais atteint | Lire l'état de suspension à l'ouverture du menu et proposer `resume` | Oui (`requete_admin` sur le chemin MSC4323) |
| Salon d'administration accessible depuis la liste, y compris hors de son Espace et en mode réduit | OK | `check-gpui-remainder` admin (`channel-row-!preview-admin…`, `compact-icon-…`) ; `admin-outside-space-compact.png` | — | Oui |

### 2.10 Harnais et couverture

| Comportement Tauri / attendu | État GPUI | Preuve | À faire | Moteur disponible ? |
| --- | --- | --- | --- | --- |
| Drapeau `--admin-only` dans le vérificateur de chat | Absent | `verify-gpui-chat-appearance.sh:3` ; exécution → code 2 | Ajouter le drapeau, ou renvoyer explicitement vers `verify-gpui-admin.sh` | — |
| Vérificateur dédié au lot | OK | `verify-gpui-admin.sh:12-13` | — | — |
| Parcours 8 et 1512 comptes, dialogues, recherche, périmètre, révocation | OK | `check-gpui-admin.py` (exécuté) | Ajouter : barre de défilement, pastille ADMIN, infobulles, création dans l'Espace | — |
| Parcours non-admin | OK | `check-gpui-remainder.py:36-47` ; sonde du jour | — | — |
| Le menu « … » est traçable par le harnais | Absent | `admin_menu.rs:976-992` n'appelle pas `record_bounds` | L'ajouter après décision sur ce contrôle | — |
| Parcours anglais du panneau | Absent | aucune capture `-en` pour l'administration | Ajouter un scénario `parity-admin-*-en` | — |

## 3. Écarts majeurs (ordre d'impact)

1. **Créer un salon depuis le panneau ne le rattache pas à l'Espace actif.** Tauri
   crée dans l'Espace, lie le salon et invite ses membres ; GPUI crée un salon
   détaché (`admin_menu.rs:444`). C'est le seul écart qui change la structure
   du serveur, pas seulement l'écran.
2. **Aucune alerte d'inscription hors panneau.** Tauri entretient un compteur
   global (avis du serveur + `list-users` horaire + re-vérification 2 min) et le
   peint sur le bouton ; GPUI ne découvre les comptes qu'à l'ouverture. Un
   administrateur ne voit donc rien tant qu'il n'ouvre pas le panneau.
3. **Les listes longues n'ont pas de barre de défilement.** Gestion des salons
   et permissions : 2 lignes visibles sur 6, 8 sur 1512, sans barre
   (`admin_menu.rs:1303`, `:1407`). La molette fonctionne, mais rien ne
   l'annonce ; en 950×650 la troisième carte est coupée au ras du pied.
4. **Pas de pastille « ADMIN » dans les permissions.** La ligne qui propose
   « Rétrograder » ne dit pas pourquoi.
5. **Confirmation de suppression détachée de la ligne.** Le bandeau unique en
   bas de la modale se lit loin du salon cliqué (`room-confirm.png`).
6. **Les salons non rejoints n'ont pas de nom.** Faute de requête de
   hiérarchie, ils affichent « Nom indisponible » là où Tauri lit le vrai nom.
7. **Le menu « … » orphelin** en bas du panneau ressemble à un artefact de
   chargement ; il n'existe pas dans Tauri et n'est pas testé.
8. **Infobulles absentes** sur les contrôles icône du panneau (actualiser,
   fermer, ouvrir le salon admin, ✔/✗ des admissions) alors que Tauri pose des
   `title` et que la convention du port l'exige.
9. **Pas de texte de périmètre d'admission** : on ne sait pas dans quel Espace
   les comptes seront admis.
10. **Suspendre sans Réactiver** dans le menu du membre ; **rétrogradation** par
    niveau d'état au lieu de `force-demote` (résultat à confirmer sur un vrai
    serveur) ; **tokens d'inscription** réduits à l'exécution brute de
    `!admin token list` (Tauri mobile analyse la réponse, compte les tokens et
    affiche les bandeaux « inscription limitée / ouverte »).

## 4. Plan de lots

### Lot 1 — Finitions visibles du panneau (UI seule, aucun risque serveur)

Contenu : pastille ADMIN (2.4), texte de périmètre (2.6), description avant
recherche (2.5), icône des en-têtes de groupe, sous-titre Vocal/Texte,
distinction « aucun résultat » / « aucun salon », infobulles des contrôles
icône et des ✔/✗, pied « Annuler » des permissions, cadence des compteurs
(15 s comme `useAdminStore`), décision sur le menu « … » (le nommer ou le
retirer) avec `record_bounds`.

Fichiers : `sion-gpui/src/ui/admin_menu.rs`, `sion-gpui/src/ui/components.rs`,
`sion-gpui/assets/locales/{fr,en}.json`.

Critères : captures `panel`, `permissions`, `rooms` montrant la pastille, la
phrase de périmètre et les infobulles ; `check-gpui-admin.py` étendu pour
asserter la pastille et la phrase ; traductions vertes.

### Lot 2 — Défilement des listes

Contenu : barre verticale sur la liste des salons (`admin_menu.rs:1303`) et sur
les listes de comptes (`:782`, `:1407`), via le conteneur `relative()` +
`Scrollbar` du port (jamais conditionnée à `max_offset()`).

Critères : captures 1440×900 et 950×650 avec 10 salons et 1512 comptes ; barre
visible, molette opérante, aucune carte sous le pied ; assertion de géométrie
dans le script (largeur de barre, contenu contenu dans la modale).

### Lot 3 — Création de salon conforme à Tauri

Contenu : rattacher la création du panneau à l'Espace actif
(`creer_salon_dans(…, Some(espace))` + liaison + invitations), ou acter par
écrit le salon hors Espace. Si la parité est retenue, retirer le
`o.room.clear()` et adapter `check-gpui-admin.py:47`.

Critères : l'action simulée porte l'identifiant de l'Espace ; sur fixture,
le salon apparaît dans l'arbre de l'Espace ; refus explicite quand des Espaces
existent sans Espace actif.

### Lot 4 — Admissions vivantes

Contenu : abonnement aux messages du salon d'administration pour déclencher
`list-users` (regroupé), re-vérification des suspensions toutes les 2 min,
compteur global et pastille sur `header-admin`/`rail-admin`, erreur de périmètre
visible sans masquer la liste.

Critères : un avis d'inscription simulé incrémente la pastille **sans** ouvrir
le panneau ; deux changements d'Espace successifs ne mélangent pas les
compteurs ; aucune requête ne fuit après révocation.

### Lot 5 — Gestion des salons : noms et confirmation

Contenu : charger `Query::SpaceHierarchy` par Espace (cache indexé par Espace,
comme les autres surfaces), remplir les noms et les parents des salons non
rejoints ; rendre la confirmation de suppression dans la ligne.

Critères : capture avec un salon inconnu nommé ; confirmation visible sous la
ligne cliquée, y compris après défilement.

### Lot 6 — Hors panneau et surfaces mobiles

Contenu : « Suspendre / Réactiver » dans le menu du membre ; rétrogradation par
`force-demote` (ou justification du niveau 0) ; écran « Tokens d'inscription »
(extraction, compteur, bandeaux, erreur) si l'on veut la parité avec le panneau
mobile Tauri.

Critères : bascule vérifiée sur fixture ; tokens analysés depuis une réponse
type du robot ; aucune commande réelle envoyée en test.

### Lot 7 — Harnais

Contenu : drapeau `--admin-only` (ou renvoi documenté), scénario anglais,
assertions manquantes (barre, pastille, infobulles, création dans l'Espace),
`record_bounds` des nouveaux contrôles.

Critères : `verify-gpui-admin.sh` vert de bout en bout, captures FR **et** EN.

## 5. Ce que cette vérification ne prouve pas

- Rien n'a été exécuté contre un vrai serveur : les actions (promotion,
  rétrogradation, suspension, suppression, admission) ne sont validées que par
  des fixtures et des écritures simulées.
- Les droits réels du bot Continuwuity (réponses de `force-demote`,
  `list-users` sur un gros serveur, endpoint MSC4323 présent ou non) ne sont pas
  exercés.
- Les captures viennent d'un Xvfb + Lavapipe : ni GPU réel, ni Wayland, ni
  Windows, ni thème clair.
- La pastille de compteur et la découverte en direct des admissions ne sont pas
  testables sur les fixtures actuelles (elles demandent le lot 4) ; une preuve
  d'infobulle exige une capture avec le pointeur posé sur le contrôle.

## 6. Captures regardées

`sion-gpui/artifacts/admin-nov9/authorized/` : `panel.png`, `permissions.png`,
`create.png`, `rooms.png`, `search.png`, `room-confirm.png`,
`direct-messages.png`, `small.png`, `accounts-error.png`, `recovered.png`.
`sion-gpui/artifacts/admin-nov9/large/` : `panel.png`, `permissions.png`,
`rooms.png`, `small.png`, `accounts-error.png`.
`sion-gpui/artifacts/remainder-nov9/` : `admin-outside-space-compact.png`,
`admin-member-no-tools.png`.
Sonde : `sion-gpui/artifacts/parite-admin-probe/parity-admin-member.png`,
`membre-compte.png`.

## 7. État du port — 15 novembre 2026

Les lots 1 à 6 sont livrés ; le lot 7 l'est à moitié (drapeau et assertions, pas de
scénario anglais). Aucune action n'a été envoyée à un serveur : tout passe par les
fixtures de `--preview`.

**Finitions du panneau (lot 1).** Pastille `ADMIN` sur les lignes de compte
administrateur (`admin-admin-badge-{index}`, `admin_menu.rs:1716`), texte de
périmètre (`admin_scope_text`, `admin_menu.rs:1191`),
description avant la recherche, icône des en-têtes de groupe, sous-titre
Vocal/Texte, distinction « aucun résultat » / « aucun salon », infobulles des
contrôles icône et des ✔/✗, pied « Annuler » des permissions, menu « … » nommé
(`admin-more`, `admin_menu.rs:1652`, une entrée « Exécuter une commande
d'administration ») et instrumenté.

**Défilement (lot 2).** `admin-rooms-scrollbar` et `admin-accounts-scrollbar`
(`admin_menu.rs:2074`, `:2137`) sont posés sur les deux listes via
`scrollbar_over`, jamais conditionnés à `max_offset()` ; le script vérifie la
largeur de barre (8 px) et son appartenance à la modale.

**Création dans l'Espace (lot 3).** `CheckForm` porte l'identifiant de l'Espace
actif : `check-gpui-admin.py` asserte `form.room == "!preview-space:sion.test"`
avant et après création, et la capture `create-needs-space.png` montre le refus
quand des Espaces existent sans Espace actif.

**Admissions vivantes (lot 4).** `watch_admissions` (`admin_menu.rs:689`) découvre
les inscriptions à la connexion, revérifie les suspensions toutes les 2 min et
refait une découverte complète horaire ; `admin_badge` (`admin_menu.rs:654`) peint
le compteur sur `header-admin`, `rail-admin` et `account-admin` sans ouvrir le
panneau. Un avis simulé (`notice`) incrémente la pastille de 2 à 3 et laisse le
panneau fermé (`assert not state()["open"]`), et la révocation coupe le suivi.

**Gestion des salons (lot 5).** `Query::SpaceHierarchy` est mis en cache par
Espace (`Request::Hierarchy`), remplit le nom et les parents des salons non
rejoints (`classify_rooms`, `admin_menu.rs:144`), et la confirmation de
suppression est rendue **dans la ligne** (`admin-room-confirmation`, hauteur de
ligne portée à 190 px). La fixture nomme un salon inconnu (`!unknown:sion.test`) :
le script asserte le nom résolu, la capture `rooms.png` montre la liste réelle
(« Annonces », « Développement ») sans ligne homonyme trompeuse.

**Hors panneau (lot 6).** « Suspendre / Réactiver » dans le menu du membre
(`member_menu.rs:457-470`, formulaire `AdminAccount("suspend"|"resume")`), avec
relecture de l'état avant d'afficher le libellé ; la rétrogradation passe par
`force-demote` du robot dans chaque salon administré (`backend.rs:1854-1918`) ; la
carte « Tokens d'inscription » extrait les jetons de la réponse du robot
(`extract_tokens`, deux motifs, sans doublon).

*Preuves.* `bash build-scripts/verify-gpui-admin.sh` (build, puis les trois
contrôles, puis tests et traductions) :

```
OK administration: 5 accounts, 5 rendered rows, live badge, tokens, hierarchy, scrolling, dialogs and revocation
OK parity-admin-authorized : sion-gpui/artifacts/admin-nov9/authorized/parity-admin-authorized.png
OK administration: 1512 accounts, 9 rendered rows, live badge, tokens, hierarchy, scrolling, dialogs and revocation
OK parity-admin-large : sion-gpui/artifacts/admin-nov9/large/parity-admin-large.png
OK admin : deux boutons, ouverture du salon, autre espace et mode réduit
OK non-admin : outils d'administration absents
test result: ok. 224 passed; 0 failed; 3 ignored
OK 1039 clés GPUI référencées dans les catalogues FR/EN
```

`report.json` de la fixture : `search`, `room_confirmation`,
`stale_scope_result_ignored`, `revocation`, `live_badge`, `notice_badge`,
`tokens`, `hierarchy_name`, `inline_confirmation`, `scrollbars` tous à `true`.

Captures regardées (régénérées par ce passage) :

- `authorized/panel.png` — pastille « 3 » sur « INSCRIPTIONS EN ATTENTE » et sur le
  bouton serveur du rail ; trois comptes en attente ; cartes Tokens (2) et
  Utilisateurs (1512) ; bas de panneau coupé par le défilement, pas par un
  chevauchement.
- `authorized/rooms.png` — « Tous · 11 », « Espaces · 2 », « Salons · 7 »,
  « Messages privés · 1 », « Bibliothèques sons et mèmes · 1 » ; deux Espaces puis
  les salons avec sous-titre « Texte · La communauté » et identifiant.
- `authorized/room-confirm.png` — confirmation rouge dans la ligne du salon
  cliquée, après défilement.
- `authorized/create.png`, `authorized/create-needs-space.png`,
  `authorized/permissions.png`, `authorized/search.png`, `authorized/small.png`
  (950×650, barres présentes), `authorized/accounts-error.png`,
  `authorized/recovered.png`, `large/*` (1512 comptes, 9 lignes peintes).

*Restes.* Aucun scénario anglais pour l'administration : le lot 7 n'est clos qu'en
français, et les critères « captures FR **et** EN » ne sont donc pas satisfaits.
Rien n'est prouvé contre un vrai serveur (droits réels du robot, `force-demote`,
endpoint MSC4323, `list-users` sur un gros serveur), ni sur GPU réel ou Wayland.

## 3. Liste des salons — anatomie et filtre fédéré (15 novembre 2026, soir)

Cette passe rouvre la fenêtre « Espaces, salons et MP » sur deux demandes
précises de l'utilisateur : des lignes homogènes et un filtre qui sépare les
salles créées sur un autre serveur.

### 3.1 Anatomie de ligne

| Comportement | État | Preuve |
| --- | --- | --- |
| Chaque ligne occupe toute la largeur de la liste | OK | `admin_room_row` : `w_full()` sur la ligne et sur son fond ; `check-gpui-admin.py` compare `admin-server-room-*` à `admin-rooms-list` (±1 px) |
| Hauteur identique pour toutes les lignes (64 px) | OK | `.h(px(64.))` ; le harnais exige 64 ±0,5 px sur chaque ligne visible |
| Logo 36 px à gauche, `avatar_url` mxc converti par `Backend::media_url()` | OK | `admin_room_logo` ; `admin.rs::admin_rooms` renseigne `avatar_url` depuis le salon déjà synchronisé, la hiérarchie fournit le sien (`avatar_url`), repli sur l'icône de type |
| Texte `flex_1 min_w_0` avec ellipse (nom, type · Espace, identifiant) | OK | `admin_room_row` ; ellipse sur les trois lignes de texte |
| Colonne d'actions de largeur fixe : « Gérer et explorer l'Espace » puis « Supprimer » au même x | OK | deux emplacements fixes (208 px + 96 px) ; le harnais mesure `admin-delete-*` à x unique (±1 px) et contenu dans sa ligne |
| Bouton destructeur rouge (texte + fond 9 %) | OK | `admin_danger_button` — `Button` peint son libellé avec son propre thème, `.text_color` sur la racine ne teintait rien |
| Confirmation ancrée à la ligne, sous elle | OK | ligne `RoomRow::Confirm` distincte (la ligne de salon garde 64 px) ; le harnais vérifie qu'elle commence sous la ligne et reste dans sa largeur |

### 3.2 Filtre « Autres serveurs »

**Ajout volontaire sur demande de l'utilisateur** : le client Tauri ne sépare
pas les salles fédérées, il les montre dans leur groupe de type
(`GestionSalonsServeur.tsx`). GPUI ajoute un septième filtre et un groupe
« Autres serveurs », rendu **en dernier sous « Tous »**.

- Critère d'origine : le **créateur** du salon, lu dans `m.room.create`
  (`sender` pour les salles ≥ version 12, champ `creator` pour les anciennes),
  comparé au domaine du compte. L'identifiant seul n'est pas fiable : une salle
  v12 n'a plus de domaine (`!78kro…`).
- Repli : domaine de l'identifiant s'il existe, sinon **local** marqué
  « Origine inconnue » — jamais fédéré sans preuve.
- Source de données : `admin.rs::admin_rooms` enrichit chaque entrée avec
  `creator` (état local déjà synchronisé, lectures bornées à 8 en parallèle,
  aucune requête réseau par ligne) ; `room_entries` conserve aussi `avatar_url`.
  Le serveur (`/_continuwuity/admin/rooms/list`) ne renvoie que des
  identifiants — vérifié dans la source Continuwuity (`list.rs` :
  `Response::new(rooms)` avec `Vec<OwnedRoomId>`) et dans `room_entries`.
- Fonction pure testée : `room_origin` (v12 sans domaine + créateur local,
  créateur distant, ancien identifiant avec domaine, inconnu, créateur local
  prioritaire sur un identifiant étranger).
- Sous-titre d'une salle fédérée : « Origine : {{server}} » ; sa confirmation de
  suppression précise qu'elle n'est retirée que de **ce** serveur
  (`gpui.ui.admin_confirm_delete_federated`, FR et EN).

### 3.3 Harnais

`check-gpui-admin.py` couvre désormais : largeur et hauteur de toutes les
lignes, x unique des « Supprimer » et leur containment, logos réellement peints
(pixel non uniforme dans le rectangle du logo, images servies par un serveur
local), compteurs du filtre fédéré, salles fédérées hors des groupes locaux,
groupe fédéré dernier sous « Tous », confirmation propre à une salle fédérée.
Un scénario `parity-admin-en` a été ajouté (catalogues anglais, captures
`en-rooms.png`, `en-federated.png`, `en-federated-confirm.png`).


## 4. Correctifs du 15 novembre (retours utilisateur)

### 4.1 La molette ne traverse plus une fenêtre d'administration

Cause : ni le panneau (`render_admin_panel`) ni le fond des fenêtres modales
(`admin_shell`) n'étaient **occludés**. GPUI remet l'événement de molette au
premier conteneur défilant sous le curseur, y compris derrière une surface
peinte mais non interactive : la molette dans « Créer un salon », « Gérer les
permissions », « Espaces, salons et MP » ou le panneau faisait défiler le fil
derrière.

Correctif : `.id(...)` + `.occlude()` sur la racine du panneau
(`admin-panel-root`) et sur le fond modal (`admin-dialog-backdrop`).
`HitboxBehavior::BlockMouse` retire de la liste de hit-test tout ce qui est
derrière ; `should_handle_scroll` ne voit donc plus le fil. Les éléments du
panneau et de la fenêtre restent devant et gardent leur propre défilement.

Preuves : `check-gpui-admin.py` relève `chat_top` (`ListState`) et
`admin_scroll` (`ScrollHandle`) dans `preview-interactions.json` ; molette dans
le panneau → `admin_scroll` négatif et `chat_top` inchangé ; molette dans
chaque fenêtre (création, permissions, salles FR et EN) → les deux offsets
inchangés. Captures : `panel-scroll.png`, `create.png`,
`permissions-flammemob.png`, `en-rooms.png`.

Défaut générique signalé, non corrigé ici : `components.rs::with_scrollbar`
affiche une barre même quand le contenu tient (travail en cours sur le helper
générique) ; le formulaire de création s'en passe donc complètement.

### 4.2 Créer un canal : sujet, icône, pas de barre inutile

- Le formulaire de création ne pose plus de zone défilante (`with_scrollbar`
  ni `overflow_y_scroll`) : son contenu tient, aucune barre n'est peinte.
- Champ **Sujet** ajouté (`channels.editTopic`, multiligne) : il part dans
  `fields.topic` et le backend le pose après la création
  (`core.changer_sujet`), comme le champ `topic` de `createRoom` côté Tauri.
- Bouton **Choisir une image** : le fichier est lu par le backend
  (`rfd::AsyncFileDialog`), renvoyé par `Event::AdminRoomAvatar`, prévisualisé
  30 px et joint aux champs (`avatar` en base64, `avatar_mime`). Après la
  création, `Mutation::CreateRoom`/`SpaceCreateRoom` appelle
  `apply_new_room_details` → `core.changer_avatar_salon`, **sans** éditeur de
  recadrage (les salons n'en ont pas dans Tauri). Plafond 8 Mio, formats
  PNG/JPEG/WebP/GIF ; un fichier illisible laisse le formulaire ouvert avec
  `gpui.ui.image_unreadable`.
- Vérifié dans Tauri : `AdminActions.tsx` (modale de création) ne propose que
  nom, texte/vocal, public/privé, chiffré ; le sujet et l'icône existent dans
  `createRoom`/`changerAvatarSalon`. Le port ajoute donc ces deux champs sans
  changer les autres.

Preuves : `check-gpui-admin.py` vérifie l'absence de
`scroll-thumb-admin-form-fields`, `form_avatar == "logo-preview.png"`,
`admin-avatar-preview`, puis `fields.topic == "Annonces et vie du serveur"`,
`fields.avatar_mime == "image/png"` et `fields.avatar` non vide dans
`preview-admin-action.json`. Capture : `create.png`.

### 4.3 « Gérer les permissions » : le compte manquant

**Cause** : `commande_admin` (cœur `sion-matrix/src/gestion.rs`) lisait *le
dernier message du robot arrivé dans les deux secondes précédant l'envoi*, sans
corrélation avec la commande. Le panneau d'administration lance plusieurs
commandes dans le même salon : `!admin server uptime`, puis
`!admin server memory-usage` (santé), `!admin users list-users` (comptes) et
`!admin token list`. Avec la fenêtre de 2 s, `list-users` pouvait lire la
réponse d'`uptime` (aucun identifiant) ou `memory-usage` celle d'`uptime` :
la liste des comptes devenait vide ou partielle **selon l'ordre d'arrivée**,
d'où `flammemob` absent par intermittence (il n'est pas administrateur, donc
seule `list-users` le fournit).

**Correctif (à la cause)** :
1. Les commandes d'administration sont sérialisées (`COMMANDES_ADMIN`, mutex
   tokio) : une seule commande en vol par processus, le robot n'ayant aucun
   identifiant de corrélation dans ses réponses.
2. La réponse est lue **après une ancre** : dernier `event_id` du fil avant
   l'envoi (`reponse_robot`), plus aucune fenêtre temporelle. Une réponse
   antérieure à l'ancre ne peut plus être prise pour la nôtre ; une enveloppe
   HTML vide (`<p></p>`) est ignorée.
3. Défense en profondeur côté GPUI (`admin.rs::account_ids`) : la liste part
   aussi des **membres locaux des salons rejoints** (comme `loadPermUsers` de
   Tauri) et des administrateurs connus. Une réponse vide, tronquée ou volée
   ne fait plus disparaître un membre local.

Tests purs : `gestion.rs` (`la_reponse_du_robot_est_lue_apres_l_ancre_et_jamais_avant`
couvre trois ordres d'arrivée, une réponse vide et une réponse antérieure
récente ; `une_ancre_absente_replie_sur_l_horodatage_d_envoi`), et
`sion-gpui/src/admin.rs` (`a_wrong_or_empty_bot_reply_never_drops_a_local_member` :
réponse `uptime`, réponse vide, union sans doublon, robots et comptes distants
exclus). La fixture `check-gpui-admin.py` contient `@flammemob:sion.test`
(non administrateur), affiche `admin-account-5`, fait trois rafraîchissements
complets (réponses retenues puis relâchées) et retrouve la ligne à chaque fois,
puis la recherche « flammemob » ne laisse que cette ligne.

### 4.4 Tokens d'inscription : créer, copier, supprimer, expliquer

Commandes retenues (source Continuwuity **v26.9.1**, `src/admin/token/mod.rs`,
groupe clap `TokenExpires` : `#[group(required = true, multiple = false)]`) :

| Besoin | Commande | Remarque |
| --- | --- | --- |
| Lister | `!admin token list` | déjà présent |
| Créer (N utilisations) | `!admin token issue --max-uses <N>` | N entier 1–100 000 validé avant l'envoi |
| Créer (usage unique) | `!admin token issue --once` | raccourci officiel de `--max-uses 1` |
| Créer (durée) | `!admin token issue --max-age <30m\|12h\|7d>` | durée validée avant l'envoi |
| Créer (jamais) | `!admin token issue --immortal` | avertissement « restera valable jusqu'à sa suppression » |
| Supprimer | `!admin token revoke <token>` | confirmation dans la carte |

**Exclusivité** : le groupe clap est `required` et `multiple = false` — deux
options dans la même commande sont refusées par le serveur, et `commands.rs`
exige exactement un mode (`immortal`, sinon `max_uses`, sinon `once`, sinon
`max_age`). Le formulaire ne peut donc pas laisser saisir deux limites : un
choix segmenté **« Expire après »** propose `N utilisations` (champ nombre,
`1` par défaut), `Usage unique` (aucun champ → `--once`), `Une durée` (champ
texte `30m` / `12h` / `7d`, aide sur les unités) et `Jamais` (aucun champ,
avertissement court). Seul le champ du mode choisi est peint ; la phrase
« Le serveur n'accepte qu'une seule limite par token. » est toujours visible,
et un **résumé avant « Créer »** dit ce qui sera créé : « Le token sera
valable pour N inscription(s). », « … pendant 30 min, sans limite
d'utilisations. », « … pour une seule inscription. » ou « … n'expirera jamais,
sans limite d'utilisations. ». Un champ invalide ne produit aucun résumé et
bloque l'envoi avec le message dédié.

`token_issue_command(mode, uses, expiry)` ne lit **que** le champ du mode :
plus de priorité implicite de la durée sur les utilisations (l'ancien
formulaire envoyait `--max-age 30m` seul devant « Nombre d'utilisations = 1 »,
d'où un token illimité en usages). La réponse « New registration token
issued: `<token>`. … » est analysée par `extract_issued_token` et le token est
ajouté à la liste puis copié (`cx.write_to_clipboard`).

Explication toujours visible dans la carte (FR/EN) : tant qu'au moins un token
est actif, l'inscription sans token est impossible ; sans token actif,
l'inscription dépend de la configuration du serveur. Les bannières
`limitedBanner`/`openBanner` restent, l'explication les précède.

**Ligne d'un token** : la vérité du serveur est conservée, mais découpée en
unités insécables rendues en `nowrap` dans un conteneur qui ne passe à la
ligne qu'entre elles — `créé par @…`, `Utilisations : 0 · sans limite`,
`0/1 · usage unique`, `Expire le 16/11 à 16:38` (date RFC3339 convertie en
heure locale, format FR `JJ/MM à HH:MM`, EN `Mon D at H:MM AM/PM`) ou `N'expire
pas`. Un plafond avec usages connus donne `Utilisations : 2/5` ; un jeton
statique sans compteur garde `Maximum N utilisations`. Les clés
`admin-token-*` sont dans la purge des surfaces volatiles, donc un champ
démonté ou une ligne disparue ne laisse pas de rectangle fantôme.

Toutes les actions passent par `commande_admin` dans le salon d'administration
(`Mutation::AdminCommand`), comme le reste du panneau. En aperçu, un hook
(`admin_token_command`) écrit `preview-admin-token-action.json` et simule la
réponse (`previewToken42`).

Preuves : `check-gpui-admin.py` — `admin-token-explanation` non vide ; création
dans les quatre modes avec commande exacte (`--max-uses 3`, `--once`,
`--max-age 30m`, `--immortal`) ; un seul champ peint par mode (clés
`admin-token-uses` / `admin-token-expiry` absentes ou présentes) ; résumés FR
exacts ; token listé et copié ; `admin-token-notice` ; copie du premier token ;
confirmation de suppression rendue puis `!admin token revoke <token>` ;
suppression effective ; trois jetons réels (usage unique, sans limite,
expiration datée) dont chaque unité de détail tient sur une ligne et reste
dans sa ligne de carte ; captures `token-form-uses`, `token-form-once`,
`token-form-duration`, `token-form-immortal`, `token-created`, `token-lines`,
`token-lines-top`, `en-token-form`, `en-panel` regardées. Tests purs :
`registration_token_commands_match_the_server_syntax` (quatre modes,
exclusivité des champs, durées et utilisations invalides, analyse de la
réponse y compris HTML), `token_form_summary_says_exactly_what_will_be_created`,
`duration_labels_cover_simple_units_only`,
`registration_token_detail_is_split_into_unbreakable_units`.
