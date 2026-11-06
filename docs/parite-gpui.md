# Parité GPUI avec Sion Tauri 2.0.2 — reste à faire

État au 6 novembre 2026, après le retour utilisateur sur la release GPUI
du commit `4355ab9` : **la fidélité demandée n'est pas atteinte**.

Le client actuel est un prototype natif fonctionnel. Le portage des thèmes,
des polices et des règles de placement ne suffit pas à reproduire l'interface.
Le bilan précédent présentait trop largement l'avancement des vues.

## Référence et méthode

La référence est le client Tauri **2.0.2**, tag `v2.0.2`, avec ses composants
et comportements. Les répertoires React de disposition, navigation et chat
consultés correspondent à cette version, à l'exception des modifications
utilisateur en cours sur `NativeVideoPlayer` et son test, laissées séparées.

Chaque lot doit être comparé à la référence dans un état équivalent : même
taille de fenêtre, même thème, même salon et mêmes modules ouverts. Les
captures fictives existantes servent au contrôle de démarrage et de rendu ;
elles ne constituent pas un test de parité visuelle avec Tauri.

## Lots à terminer, dans l'ordre

| Lot | État constaté dans GPUI | Travail restant / critère de validation |
| --- | --- | --- |
| 1. Composants visuels et écran principal | Couleurs et polices reprises, mais boutons, onglets, icônes, espacements et proportions encore génériques. | Reconstituer les composants Sion et la géométrie de l'écran principal à partir de la référence ; comparaison côte à côte. |
| 2. Navigation, salons et compte | Barre d'espaces avec initiales, liste de salons simplifiée, compte dérivé de l'identifiant. | Logos et avatars réels, non-lus, invitations, états et commandes contextuelles ; retrouver l'organisation des salons/MP et le panneau de compte. |
| 3. Conversation et médias | Bulles, réponses, réactions et édition présentes ; saisie et menus différents. Pièces jointes présentées en cartes et lecture séparée. | Reproduire l'en-tête, la saisie et les actions ; sélection multiple et menus contextuels ; albums d'images, galerie et lecteurs intégrés selon les parcours Tauri. |
| 4. Soundboard, memeboard et voix générées | Grille commune texte/emoji ; favoris et recherches présents. Onglet Voix remplacé par une commande de formulaire ; volume commun sons/mèmes. | Vignettes et aperçus des mèmes, vraies cartes et navigation de catégories, onglet Voix intégré, commandes de volume/activation indépendantes et parcours de raccourcis de bibliothèque. |
| 5. Vocal, caméras et partage | Moteurs réutilisés ; affichage commun « Partage et caméras », limité à quatre flux dans le rendu. Carte flottante et fenêtres détachées présentes. | Reproduire les vues et commandes de l'appel, la bande caméra distincte et la présentation du partage ; essais réels émission/réception, caméra, écran/son et reconnexion. |
| 6. Membres, épinglés, transcription et réglages | Données et commandes partiellement raccordées, présentation simplifiée et nombreux formulaires génériques. | Reprendre les sections, cartes, aperçus, contrôles, états et modales correspondants dans Tauri, notamment les réglages audio et la présentation des réunions/transcriptions. |
| 7. Équivalence de la modularité | Quatre bords, repli, ordre et tailles fonctionnels sur les cas testés. L'aperçu montre une zone de dépôt. | Vérifier les mêmes résultats de mise en page, l'aperçu de la disposition future, le défilement des cartes et tous les états étroits ; conserver l'état des modules pendant les déplacements. |
| 8. Validation finale | Démarrage et gestes testés sur fixtures ; archive exécutable. | Comparaison des vues Tauri/GPUI puis parcours sur compte réel, tests vocaux avec Picsou et mesures à activité comparable. Fabriquer la release finale après ces validations. |

## Ce qui peut être conservé

- Les moteurs Rust Matrix, audio/LiveKit, inférence et médias déjà réutilisés.
- Le chargement des thèmes/polices et le calcul des accents.
- Les règles de disposition, la migration des préférences, les favoris,
  les fonds par module et la géométrie du partage flottant, en corrigeant
  leurs écarts de comportement au cours des comparaisons.
- Les tests et scripts de démarrage/gestes existants comme contrôles de
  régression ; leur réussite ne valide pas le design demandé.

## Repères de code pour reprendre

- Navigation : `src/components/layout/Sidebar.tsx`, `RailServeurs.tsx`,
  `src/components/sidebar/NavigationEspaces.tsx`, `UserControls.tsx`,
  `AccountPopover.tsx` ; GPUI : `ui/desktop.rs` et `ui/navigation.rs`.
- Chat : `src/components/chat/Message.tsx`, `MessageList.tsx`, `ChatInput.tsx`,
  `BarreSelectionMessages.tsx` ; GPUI : `ui/chat.rs` et `ui/dialogs.rs`.
- Bibliothèques : `SoundboardPanel.tsx`, `MemeboardPanel.tsx`, `VoicePanel.tsx`
  et leurs composants de cartes ; GPUI : `ui/panels.rs`.
- Appel : `VideoMeeting.tsx`, `CameraStrip.tsx`, `CameraFloating.tsx` ;
  GPUI : `ui/shares.rs`, `ui/popout.rs` et `voice.rs`.
- Réglages : `SettingsPanel.tsx`, `NativeAudioSettings.tsx` ; GPUI :
  `ui/settings.rs`, `ui/appearance.rs` et les formulaires de `ui/dialogs.rs`.

Prochain lot : **composants visuels, navigation et écran principal**.
Présenter une comparaison de ce lot avant de le déclarer conforme.
