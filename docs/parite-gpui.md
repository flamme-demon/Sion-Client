# Parité GPUI avec Sion Tauri 2.0.2 — reste à faire

État au 10 novembre 2026, après reprise des accès admin, fonds, actifs et médias :
**la fidélité demandée n'est pas atteinte**.

Release de test disponible pour le code applicatif `d6198e5` : accès admin,
fonds/actifs, correctif d'accumulation GPU, mèmes intégrés et lecteur du chat
compilés ; module optimisé et archive déplacée/démarrage sur profil vide
vérifiés en rendu isolé. Le profil dev optimisé est construit : première passe
17 min 41, petite reconstruction mesurée à 7,59 s ; 75 tests et les deux
parcours graphiques du lecteur réussis. Fluidité réelle à confirmer.
Le point de reprise et les preuves se trouvent dans [suivi-gpui.md](suivi-gpui.md).

Suite en dev : panneau admin 280 px et dialogues repris sur Tauri, avec
recherches/listes virtualisées, création, permissions, confirmation de blocage
d'un salon, chargements indépendants et annulation des lectures périmées.
79 tests réussis, 2 ignorés ; deux parcours graphiques privés réussis, dont
1 512 comptes pour 9 lignes rendues. Captures : `artifacts/admin-nov9`.
Cela ne valide ni les mutations du serveur réel ni la parité complète du client.

Suite du chat en dev : images compactes 300×200 maximum, proportions/petits
originaux, légendes sous le média et menu avec icônes/séparateurs/suppression
colorée. Cinq formats, deux tailles de fenêtre, clic droit sur la bonne image
et visionneuse vérifiés sur profils fictifs. Albums de plusieurs événements
désormais regroupés selon les règles Tauri, en mosaïques avec légende et
actions/réactions par image ; galerie boutons/flèches, zoom et annulation
raccordés. Trois tailles de fenêtre, transformations du fil et chargement
HTTP réel d'originaux passent les contrôles privés. Le décodage conserve la
taille des petites images au lieu de les agrandir inutilement. Arrivée
différée, historique, Markdown et vidéo intégrée passent leurs régressions.
Sélection multiple et signalement restent ouverts, comme la comparaison sur
le vrai thème et les médias usuels.
Le contrôle complet du chat passe en fin de lot : 13 scénarios graphiques
privés, 83 tests Rust réussis et 2 ignorés ; 777 clés FR/EN contrôlées.

Suite des épinglés en dev le 9 novembre : dates FR/EN, vignettes serveur,
auteur coloré et extraits lisibles bornés, calculés une fois à l'affichage.
Listes verticales/horizontales virtualisées et molette horizontale ; aperçu
annulable d'un ancien message sans paginer tout l'historique. Même rendu
Markdown/médias que le chat, hauteur naturelle ou défilement, galerie, vidéo,
citation et édition de son propre ancien message. Les cinq parcours privés
passent, dont 512 épinglés pour 11 lignes créées, les erreurs/reprises et
les réponses périmées. La suite commune passe : **18 scénarios graphiques,
87 tests Rust réussis, 2 ignorés, 784 clés FR/EN contrôlées**.
Restent les affiches de vidéos sans miniature serveur et la comparaison
sur le profil réel ; pas de nouvelle release pour ce lot.

Suite de la composition le 10 novembre, `c652f2f` : pièces jointes
persistées par salon/utilisateur, aperçu image/affiche vidéo, retrait,
légende et reprise partielle, collage d’images et d’originaux KDE/GNOME,
dépôt natif. Contrôle commun : 20 parcours graphiques, 92 tests Rust réussis
et 2 ignorés ; 171 tests Matrix réussis. Limites actuelles de 20 fichiers et
512 Mio par fichier, abaissées à la limite serveur. Windows et Wayland
restent à essayer sur leurs sessions réelles ; grand panneau de dépôt et
import de vidéos externes repris dans le lot suivant.

Suite vidéo par URL, le 10 novembre : fenêtre dédiée 500 px, qualité et
extrait, progression/annulation, taille réelle et compression si nécessaire,
ajout au brouillon avec affiche native. **22 parcours graphiques passés par
groupes, 103 tests GPUI réussis/3 ignorés, 28 tests du moteur de processus
réussis/1 ignoré, 819 clés FR/EN contrôlées.** Profil fictif sous Xvfb/Lavapipe ;
compression réelle d’une vidéo synthétique, téléchargements simulés. Sites,
authentification et GPU réel restent à essayer. Arrêt demandé à la fin de ce
lot ; prochain travail : panneau de dépôt visuel, puis sondages.

Le client actuel est un prototype natif fonctionnel. Le portage des thèmes,
des polices et des règles de placement ne suffit pas à reproduire l'interface.
Le bilan précédent présentait trop largement l'avancement des vues.

Les 16 comparaisons réelles fournies le soir du 7 novembre sont détaillées
dans [audit-captures-gpui-2026-11-07.md](audit-captures-gpui-2026-11-07.md).
Elles deviennent les cas de référence du prochain lot ; les succès des
anciennes fixtures ne doivent pas être présentés comme leur validation.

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

**Priorité du 9 novembre : stabilité GPU après incident nocturne.** Une
accumulation réelle de staging dans notre extension GPUI est reproduite puis
corrigée : 64 images/225 Mio en attente auparavant, une image/3,52 Mio après
2 000 mises à jour sans dessin. Trois séquences, derniers pixels et libération
vérifiés sur rendu logiciel privé. Essai nocturne AMD réel encore à confirmer.
Voir [le rapport](incident-gpu-gpui-2026-11-09.md). Le reste de la migration
ci-dessous reste à poursuivre ; ce lot ne le remplace pas.

### Compléments et réouvertures signalés le 8 novembre

Les lots ci-dessous ne couvrent pas encore exhaustivement les parcours Tauri.
Ces retours sont ouverts même lorsque des fixtures partielles réussissaient.
Une entrée backend ou un test de rendu ne valide pas à lui seul le parcours
accessible à l'utilisateur. Reprendre les références Tauri avant de cocher.

| Parcours à traiter | Constat actuel / référence | Résultat attendu |
| --- | --- | --- |
| Salon d'administration | Repris le 9 novembre : état observé dès la connexion ; salon admin conservé hors de l’espace, même classé MP avec le robot. Accès et changement d’espace/réduit testés sur fixture. | Accès au vrai salon admin selon les droits, après connexion et changement d'espace ; messages et sélection fonctionnels. Vérifier les cas admin/non-admin. |
| Bouton dédié de gestion du serveur | Accès conditionnels en-tête/rail/Compte et panneau latéral 280 px repris le 9 novembre. Trois actions, admissions, cartes de statistiques et dialogues Sion ; groupes espaces/salons/MP/bibliothèques, recherche et listes virtualisées. Gestes admin/non-admin et réponses périmées réussis sur profils fictifs. | Vérifier droits et actions sur le serveur réel, métadonnées des salons inconnus et détails visuels sur le vrai thème. Gestion d'espace distincte ; l'égalité de toutes les autres vues avec Tauri reste ouverte. |
| Carte « Fonds des panneaux » — réouverte | Sept fonds actifs repris et testés le 9 novembre, avec grilles 3×3 de taille explicite et lignes non compressibles. Contenance de la carte et accès aux commandes vérifiés à 1440×900 et 950×650 ; comparaison sur le vrai profil encore nécessaire. | Carte contenant l'ensemble des commandes pour sept fonds configurés, flou/voile, opacité et position ; aucune ligne comprimée ni débordement, mêmes dimensions/rythme que Tauri, fenêtre étroite incluse. |
| Modèles déjà téléchargés / Supprimer | États communs Canal/Avancé/Modèles le 9 novembre ; aucun téléchargement tant que la vérification est inconnue. Chemins ASR/audio.cpp personnalisés pris en compte. Les actifs détectés ont un vrai Supprimer ; confirmation du chemin extérieur/partagé. Gestes simulés et suppressions réelles sur fichiers temporaires passent. Essai réel des actifs de l’utilisateur encore nécessaire. | Distinguer vérification, absent, installé, téléchargement et erreur ; état installé fiable pour chemins GPUI, Tauri et personnalisés. Bouton Supprimer cohérent pour les éléments installés, périmètre de suppression explicite pour les actifs partagés ; aucun retéléchargement induit par un état de chargement. Tester ASR, TTS, moteur et modèle de résumé dans chaque vue. |
| Lecteur vidéo du chat | Raccordé et vérifié en développement le 9 novembre : vignette/hauteur réservées, lecture dans le message, pause, temps, volume/sourdine, déplacement/aperçu, plein écran et mini 320×280. Deux parcours isolés passent, moteur intégré et externe, avec redimensionnement, clavier, dernière image/relecture, erreurs, annulation et réponses périmées. Référence `v2.0.2` relue sans modifier le React 2.0.3 utilisateur. Inclus dans la release `d6198e5` reconstruite et empaquetée l'après-midi. | Confirmer son synchronisé en appel et plein écran sur Wayland réel ; comparer les médias habituels et le style final à Tauri. Le paquet optimisé démarre sur profil vide ; ses gestes ne sont pas testés sur le compte réel. |
| Décodage intégré des mèmes | Raccordé le 9 novembre : images/PCM du module vers cadre partagé, cadence originale et agrandissement borné ; quatre cas graphiques privés passent sans processus FFmpeg/ffprobe, ainsi que le repli externe. Tauri compile avec le cadre partagé. | Confirmer le son en appel et les overlays Wayland/Windows réels ; garder la limite de trois, annulation et clics traversants. Le décodage des mèmes GPUI n'impose plus le processus externe quand le module compatible est présent. |
| Vidéo externe via yt-dlp dans le chat | Bouton vidéo dédié, fenêtre 500 px reprise sur `ExternalVideoImport`, analyse des formats/tailles, choix de résolution et extrait au-delà de cinq minutes ; téléchargement/encodage annulables, vraie taille comparée au plafond, ajout au brouillon et affiche native. Deux parcours FR/EN hors ligne et compression synthétique réelle réussis. | Essayer les sites réels, authentification, matériel du GPU réel et Windows/Wayland. Installation GitHub de la fenêtre non essayée ; moteur d’installation déjà couvert localement. Téléchargement source limité à 2 Go ; plafond d’envoi 512 Mio ou serveur si inférieur. Aucun plafond 10/20 s de board. |
| Copier/coller et dépôt de documents/images | File persistée par salon/compte, aperçu borné, retrait, légende et reprise partielle raccordés. Collage de captures et de fichiers KDE/GNOME, priorité aux originaux face aux miniatures proposées, dépôt externe par événements natifs et conservation du texte vérifiés sous X11 privé. Métadonnées vidéo/affiche intégrées. Windows CF_HDROP conserve les chemins dans des métadonnées séparées ; Wayland compile. | Vérifier Wayland et Windows sur leurs sessions réelles, l’envoi chiffré réel et les dialogues du bureau. Grand panneau visuel de dépôt Tauri encore absent ; contour de dépôt présent. File limitée à 20 et fichier à 512 Mio (ou limite serveur inférieure). |
| Performance vidéo des fonds et du lecteur | Module FFmpeg intégré via ABI isolée du moteur vocal, sans processus de lecture séparé sur Linux GNU. Réutilisation des textures Blade raccordée. Pixels/PCM/positions/rotations/boucles vérifiés ; animation sans focus et première comparaison CPU/PSS isolées réussies. Détails et limites dans `video-gpui.md`. | Confirmer en release sur GPU réel et en appel ; garder le fond visible sans focus, suspendre ce qui est réellement masqué. Décodage matériel et zéro copie restent absents. Le parcours complet du lecteur de chat reste dans le lot distinct ci-dessus. |

Priorité de reprise issue de ces retours : accès admin, carte des fonds et
états des modèles ; puis composition/envoi de pièces jointes, lecteur et
import vidéo externe. Les autres lots (sélection/signalement, menus, sondages, épinglés,
transcription, vocal réel, profils et découpe visuelle) restent ouverts.

Composition et import vidéo par URL désormais raccordés. Prochain lot :
panneau visuel du dépôt (`DropZone.tsx`), puis sondages (`PollCreateModal` et
`PollMessage`) avec 2–12 réponses, emoji, choix multiples, échéance et résultats.
Le comptage actuel GPUI utilise à tort l’identifiant de réponse pour un
dictionnaire indexé par utilisateur ; reprendre aussi la rétractation et les
réponses multiples. L’utilisateur a demandé un arrêt après la clôture du lot
vidéo et une mise à jour du suivi. Les validations réelles et autres écarts
ci-dessous restent ouverts.

### Tableau des lots

| Lot | État constaté dans GPUI | Travail restant / critère de validation |
| --- | --- | --- |
| 1. Composants visuels et écran principal | Cadre, contrôles, SVG et polices repris ; sept dispositions comparées, géométrie validée sur fixtures. | Finir les états et menus secondaires et comparer les thèmes/tailles réels ; ces contrôles ne prouvent pas une égalité pixel par pixel. |
| 2. Navigation, salons et compte | Organisation des salons et espaces reproduite ; avatars/logos et profil réel raccordés. Occupants vocaux Matrix rétablis avec liste dépliable et double-clic pour rejoindre ; carte de survol du rail rétablie. | Non-lus, invitations détaillées, menus de salon et de compte ; commande d’administration conditionnée par les droits. |
| 3. Conversation et médias | En-tête, saisie, bulles et historique automatique. Blocs Markdown séparés pour éviter la superposition. Lecteur vidéo intégré ; images compactes, légendes sous le média et menu avec icônes/action destructrice colorée. Mosaïques et galerie reprises : chaque événement, réaction et action reste distinct ; ancrage d'historique et annulations contrôlés. Petites images non agrandies au décodage. Aperçu annulable d'un ancien message, Markdown/médias/citation/édition raccordés. | Raffiner Markdown et coloration du code, réponses et états ; sélection multiple et signalement ; import vidéo externe en cours. Comparaison finale sur le vrai thème et les médias usuels. |
| 4. Soundboard, memeboard et voix générées | Cartes, catégories, vignettes et variantes horizontales reprises ; volumes/activations indépendants et persistants. Éditeurs compacts mème/son et imports réels raccordés à la préparation commune Tauri. Overlay natif partagé avec Tauri, contrôlé localement sous Wayland/X11. | Reproduire le découpeur visuel à poignées, finir le parcours Voix, aperçus animés et raccourcis par média ; vérifier les panneaux très bas, téléchargements et déclenchements vocaux réels. |
| 5. Vocal, caméras et partage | Moteurs réutilisés ; détection locale RMS pour son propre anneau, sons Sion standards et raccourcis micro/sourdine/maintien configurables raccordés. Affichage commun « Partage et caméras », limité à quatre flux. Carte flottante et fenêtres détachées présentes. | Mesurer la réactivité et écouter les sons en appel réel ; vérifier le portail global. Reproduire les vues et commandes de l'appel, la bande caméra et la présentation du partage ; émission/réception, caméra, écran/son et reconnexion. |
| 6. Membres, épinglés, transcription et réglages | Réglages latéraux 280 px à cinq onglets, cartes et interrupteurs Sion ; éditeurs compacts dédiés. Membres recherchables par groupes, avatars 36 px et rendu virtualisé. Épinglés : dates/extraits/vignettes, listes verticales et horizontales virtualisées, accès aux anciens événements. | Finir les contrôles avancés audio et les sons personnalisés ; comparer les vues horizontales/étroites, actualisation de présence, menus de compte et autres formulaires génériques ; réunions/transcriptions. Affiches des vidéos épinglées sans miniature serveur. |
| 7. Équivalence de la modularité | Repli, quatre bords, tailles, ordre, fermeture isolée, favoris et partage flottant vérifiés par gestes sur le nouveau rendu. | Vérifier les mêmes résultats de mise en page, l'aperçu de la disposition future, le défilement des cartes et tous les états étroits ; conserver l'état des modules pendant les déplacements. |
| 8. Validation finale | Sept dispositions passent le contrôle de rectangles ; 69 tests GPUI et 27 tests du moteur partagé réussis, trois ignorés au total. Les 169 tests Matrix passaient au lot précédent. Gestes d’édition/import, survol et raccourcis vérifiés sur fixtures ; six essais locaux d’overlay Wayland/X11 réussis. | Confirmer la fluidité de la release dans le vrai espace Matrix Manjaro, puis terminer les parcours et le vocal avec Picsou. Vérifier le point de reprise pour l’état de la release. |

### État des menus au 8 novembre

Le panneau latéral reprend les cinq onglets et les sections de Tauri. Le
parcours de gestes passe sur un profil fictif ; il ne valide pas encore
une parité complète ni les appareils audio réels. Détail actuel :

| Parcours | Écart concret restant | Référence / contrôle attendu |
| --- | --- | --- |
| Général | Thèmes personnalisés mémorisés, accents, fonds compacts, langue, salon par défaut et connexion vocale automatique présents. Disposition déplacée dans sa page native. | Le profil GPUI reste un JSON propre au client : ne pas le présenter comme compatible avec l’archive de profil Tauri. Comparer les fonds animés et petits états réels. |
| Canal | Sections Texte/Vocal/Événements/Actions et réglages personnels présents ; l’administration du salon reste distincte. GIF activables. Quatre modèles de transcription avec téléchargements ASR/résumé et langues Whisper. Aperçus de liens rendus dans le chat. | Les métadonnées de liens passent ici par l’API Matrix ; vérifier le support du homeserver réel. Tauri utilise un récupérateur direct/oEmbed différent ; son téléchargement ASR au premier usage reste à reprendre. |
| Audio | Périphériques, seuil/indicateur, test haut-parleur, mélange RNNoise, qualité, alerte micro coupé et arrivée micro coupé raccordés. Le vumètre possède sa capture hors appel et la libère à la fermeture. | Tests de persistance/logique et gestes simulés réussis ; écouter/tester micro, périphérique choisi, qualité/republication et fermeture en appel réel. |
| Sons | Dix lignes dans Canal, source fichier/URL audio directe, préécoute locale et remise à zéro. Fichier converti en PCM mono 48 kHz, limité aux cinq premières secondes. | Reprendre le véritable éditeur de découpe/gain de Tauri, dont le gain après choix d’un fichier, et l’import YouTube/yt-dlp. Vérifier le son réel et l’export des fichiers du profil. |
| Édition son/mème | Grille emoji couleur, catégorie libre ou existante, gain conservé et bouton Tester local présents ; cinq scénarios de gestes réussis avec les sélecteurs. | Comparaison finale des états et des médias réels ; aucune mutation ni lecture audio réelle lors des fixtures. |
| Ajout d’un média | Vrai bouton Ajouter raccordé à la modale dédiée. Préparation partagée Tauri/GPUI : mème 10 s / 3 Mio / 480 px, GIF transparent ou MP4, vignette ; son Opus 20 s / 1 Mio. Emoji/catégorie/gain relus à l'envoi, cible stable et même clip réutilisé pour Tester/Envoyer. Deux parcours graphiques passent sans envoi réel. | Découpeur visuel à poignées et navigation dans la source encore absents ; bornes saisissables et lecteur natif pour l'aperçu. Vérifier URL/yt-dlp et publication sur le serveur réel. |
| Raccourcis | Carte à deux commandes micro/sourdine comme Tauri ; capture vérifiée. Extensions maintien/raccourcis globaux dans Compte → Disposition. Activation globale par défaut migrée ; identifiants du portail liés à la combinaison. Le maintien se ferme aussi au relâchement d'un modificateur requis, vérifié par gestes. | Tester conflits et portail du bureau réel ; poursuivre les raccourcis par média. |
| Avancé | Cartes dans l’ordre Tauri et logo ; chemins FFmpeg/yt-dlp éditables, choix/remise à zéro, versions locales/distantes, installeur yt-dlp privé et vérification du candidat. Diagnostic détaillé 1 h, journaux bornés et ZIP avec choix des rapports ; purge limitée aux médias de lecture avec confirmation. Actifs IA de Tauri réutilisés en lecture. Gestes et cas d’échec d’installation/purge testés. | Canal/installateur de mise à jour GPUI non publié ; configuration Windows WER absente. Essayer séparément les téléchargements GitHub réels et l’export choisi par dialogue ; tests réseau/exports de la vue simulés, installateur et archives couverts localement. Comparaison finale avec Tauri encore nécessaire. |
| Compte | Panneau ancré au profil ; nom/avatar, bannière 3:1, sécurité, appareils, ignorés et suppression. Options retirées d'Avancé. Défilement, nom/bannière simulés, retours et annulation vérifiés. | Recadrage de l'avatar et formulaires intégrés au panneau encore différents de Tauri ; mutations et permissions à confirmer sur le compte réel. |

Comparer ces parcours sur profils fictifs équivalents avant de qualifier
un onglet de terminé. Les nouvelles captures de gestes se trouvent dans
`sion-gpui/artifacts/settings-nov8`, les sélecteurs dans `artifacts/emoji`.
Les anciennes captures `artifacts/settings-final` restent celles de `0bbc909`.

Retours du 8 novembre : les cartes de fonds contiennent leurs réglages actifs,
les libellés des onglets tiennent dans leur cadre et les boutons Télécharger
gardent une largeur lisible. Le rail conserve le logo du salon au-dessus des
avatars et le même ordre qu'en classique ; AFK/casque en rouge, sans micro
redondant. L'animation vocale reste dans une boîte 16×16 et ne déplace pas
les membres ; le fond animé continue lorsque la fenêtre visible perd le focus.
Ces régressions passent sur affichage privé avec rendu logiciel ; il reste
à comparer les conditions réelles de l'utilisateur. Bilan du lot : 61 tests
GPUI et 22 tests IA réussis, 3 ignorés au total, 716 clés FR/EN vérifiées.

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
  et leurs composants de cartes ; GPUI : `ui/boards.rs`.
- Appel : `VideoMeeting.tsx`, `CameraStrip.tsx`, `CameraFloating.tsx` ;
  GPUI : `ui/shares.rs`, `ui/popout.rs` et `voice.rs`.
- Réglages : `SettingsPanel.tsx`, `NativeAudioSettings.tsx` ; GPUI :
  `ui/settings.rs`, `ui/appearance.rs` et les formulaires de `ui/dialogs.rs`.

Point au 6 novembre, 23 h 39 : les composants de l'écran principal ont été
repris et les premières comparaisons existent. Le cadre et les messages
se rapprochent de la référence ; la série de dispositions reste à finir,
ainsi que le rendu du code. Les captures de référence des bibliothèques
sont prêtes ; leur nouveau rendu natif est le prochain travail.
Le détail pour reprendre se trouve dans [suivi-gpui.md](suivi-gpui.md).
La parité complète n'est pas validée et la release précédente reste inchangée.

## Relevé du 7 novembre, 0 h 05

Le lot écran principal/bibliothèques existe désormais en développement.
Le comparateur `sion-gpui/artifacts/matched/comparison.html` permet la vue
côte à côte ou superposée. Il utilise les composants React du client Tauri
rendus dans Chromium isolé, pas une capture de la session de production.
Les références et les profils natifs emploient les mêmes données fictives.
Les contrôles de rectangles acceptent 2 px pour les cadres, 4 px pour les
bulles (arrondis des métriques de texte). Ils ne valident pas les couleurs
ni les interactions. Les trois scénarios de gestes ont réussi sur le nouveau rendu ; le détail est dans
`suivi-gpui.md`.

Relevé du 7 novembre au matin : chargement des images visibles et cache LRU
borné corrigent la boucle de décodage/scintillement reproduite. Les boards
verticaux rendent seulement les rangées visibles et les états vocaux
identiques sont filtrés. Le scénario isolé à 1 600 mèmes revient à 2 % CPU
au repos ; la fluidité réelle après relance reste à confirmer. Les boards
horizontaux et les panneaux très bas demandent encore du travail.

Suite du matin : liste verticale des membres limitée aux lignes visibles,
détails partagés et triés à réception, initialisation d’un historique même
avec un cache vide, requêtes identiques dédupliquées. Le cœur Matrix partagé
réutilise les profils jusqu’à modification des membres et réduit les lectures
du magasin pour les accusés. Les cartes à titres longs et les cadres des
pièces jointes ont des tailles bornées. Le parcours réel Manjaro reste à
confirmer après relance ; les mesures isolées ne remplacent pas cet essai.

Suite des retours : l’overlay manquant a été identifié comme celui des
**mèmes par-dessus les autres fenêtres**. Il est encore à raccorder au moteur
natif existant `src-tauri/src/meme_pop.rs`. Les réactions du chat utilisent
des glyphes couleur intégrés ; les pièces jointes sont bornées, la visionneuse
s’ajuste à la fenêtre et propose un zoom défilant. La publication de la liste
des salons ne matérialise plus les profils de tous les membres des grands
salons ; les mises à jour d’un fil masqué ne redessinent plus l’écran principal.

Point de livraison du 7 novembre, 12 h 54 : le lot `c22985b` est compilé en
release optimisée et empaqueté. L’archive extraite a ouvert puis fermé une
fenêtre de connexion avec un profil vide ; ses bibliothèques sont résolues
depuis le paquet, sans dépendance WebView. Fermer l’ancienne instance GPUI et
lancer `bash build-scripts/run-gpui.sh --release` pour mesurer la fluidité
dans l’espace Matrix Manjaro. L’overlay des mèmes reste absent ; son plan de
reprise figure dans `suivi-gpui.md`.

Suite du 7 novembre après l’essai release : le lecteur natif des mèmes est
extrait vers `meme_overlay.rs`, partagé par les deux clients et raccordé
aux déclenchements GPUI locaux/reçus. Six contrôles de vidéo, GIF et
annulation passent sous X11 et Wayland natif ; clics traversants X11 et
captures inspectés. La lecture reçue en véritable salon, le son entre
participants et le comportement au-dessus d’un jeu restent à confirmer.
L’ancienne mention « overlay absent » ci-dessus est historique ; consulter
le dernier point de reprise pour la compilation/livraison de ce nouveau lot.

## Suite du 7 novembre — membres, Paramètres et langues

Le bouton Paramètres est conservé pendant un appel, après Sourdine. Les
bandes Membres de 100 px rendent leurs cartes de 34 px et leur recherche
d’en-tête, avec virtualisation horizontale. Trois scénarios passent, dont
1 500 personnes. Le menu des participants cible maintenant le compte
cliqué et intercepte le clic droit avant le message masqué. Le volume
individuel et sa coupure sont persistants ; l’essai audio réel reste à faire.

L’interface native reprend le choix **Système / Français / English** et
les catalogues Tauri embarqués. Le choix est enregistré, prioritaire sur
le système, avec repli français ; le changement rafraîchit les textes et
les champs. 600 clés sont vérifiées dans les deux langues. Les messages,
les noms et les catégories des utilisateurs restent leurs données. Les
diagnostics des moteurs externes conservent leur texte d’origine.

49 tests natifs réussissent, deux restent volontairement ignorés. Les
essais graphiques de sélection de langue, édition, menu vocal, droits,
raccourcis et bandeaux Membres passent. Les réglages anglais et trois vues
anglaises supplémentaires ont été inspectés/capturés dans des profils
isolés. Voir le suivi et l’audit pour les limites ; la parité complète
des 16 captures et une nouvelle release optimisée ne sont pas déclarées.
