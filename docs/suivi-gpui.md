# Suivi du portage GPUI

Mis à jour le 7 novembre 2026. Branche : `feat/gpui-interface`.

## Objectif demandé

Retrouver **le même design et la même modularité que le client Tauri** dans
une interface Rust GPUI, en conservant les moteurs Matrix, voix et médias.
Les modifications 2.0.3/Android présentes avant le chantier restent séparées
des commits GPUI. La production installée n'est pas remplacée.

Ce fichier est mis à jour à chaque étape importante, avec un point dans la
conversation. Une fonction écrite est distinguée d'une fonction compilée,
testée automatiquement ou essayée sur le compte réel.

## Où j'en suis

**Retour utilisateur après relance : la parité avec Tauri n'est pas atteinte.
Une part importante du portage de l'interface reste à faire.**

Mise à jour du 7 novembre : écran principal et bibliothèques repris,
comparaisons disponibles et gestes de modularité vérifiés. Voir le dernier
point de reprise en bas de ce fichier.

Le reste à faire et les critères de validation sont détaillés dans
[parite-gpui.md](parite-gpui.md). Priorité actuelle : composants visuels,
navigation et écran principal, puis conversation et bibliothèques.
Les tests précédents valident le démarrage et certains gestes du prototype.
Leur réussite ne prouve pas la fidélité demandée.

Le binaire optimisé et l'archive du prototype sont disponibles pour les essais.
La compilation optimisée a terminé en 36 min 02 s sous la limite d'un cœur.
L'archive a été extraite dans un autre dossier : empreinte vérifiée,
bibliothèques ASR chargées depuis le paquet, aucune dépendance WebView
et fenêtre de connexion ouverte puis fermée normalement avec un profil vide.
Les captures de l'interface complète utilisent des profils fictifs.

Lancement à la prochaine relance de l'application :

```sh
./sion-gpui/target-release/release/sion-gpui
```

Archive : `dist/gpui/sion-gpui-linux-x86_64.tar.gz` et son fichier `.sha256`.
La version installée en production reste inchangée.

| Étape | État | Résultat / vérification restante |
| --- | --- | --- |
| 1. Inventaire Tauri | À approfondir | Sources consultées ; nouvel inventaire des écarts et parcours dans parite-gpui.md. |
| 2. Fondations | Compilé et testé | Couleurs Dark/Light/AMOLED, accents Material, Outfit/Roboto, modèle de disposition et migration des anciennes préférences GPUI. |
| 3. Modularité | Gestes validés sur profils fictifs | Quatre bords, ordre, fermeture isolée, repli, taille, navigation et persistance. Menu des salons à gauche/droite raccordé. |
| 4. Design des vues | Parité non atteinte, travail important restant | Composants et écrans encore simplifiés ; reprendre navigation, chat, bibliothèques, vocal et réglages selon la référence. |
| 5. Personnalisation | Compilé, premiers essais validés | Thèmes JSON, accents libres, fonds par module, voile/flou/ancrage, partage intégré/flottant. Sélecteurs natifs à essayer sur le profil réel. |
| 6. Vérifications | Automatisations réussies ; essais réels restants | 24 tests natifs, 25 vues fictives, gestes de disposition et de partage. Vocal réel avec Picsou non validé. |
| 7. Livraison | Prototype empaqueté ; livraison fidèle restante | Archive techniquement vérifiée. Une release de parité attend la reprise des vues et leur comparaison avec Tauri. |

## Ce qui était à reprendre dans le prototype

La première interface GPUI utilisait une palette différente, une navigation
fixe à gauche, un menu seulement affiché/masqué, une largeur commune aux
panneaux et des hauteurs fixes. Elle n'avait ni les mêmes bulles de messages
ni les réglages de fonds par module.

Références : `src/index.css`, `src/themes/{builtin,accent}.ts`, `src/fonts.css`,
`src/stores/useLayoutStore.ts`, `Sidebar.tsx`, `RailServeurs.tsx`,
`MainArea.tsx`, `PanneauLateral.tsx`, `PanelBackground.tsx`,
`apercuPlacementModule.ts` et les composants/CSS du chat et des bibliothèques.

## Changements intégrés dans cette reprise

- `sion-gpui/src/layout.rs` : trois états du menu, seuils de repli,
  tailles indépendantes, placement stable et rectangle du partage flottant.
- `config.rs` : préférences et migration, favoris persistants.
- `ui/theme.rs`, `assets/themes.json`, `assets/fonts` : couleurs existantes,
  accents calculés en Rust, polices intégrées avec licences, thèmes JSON.
- `ui/desktop.rs` : disposition, menus, poignées, aperçu sous le pointeur.
  Le survol ne modifie pas les préférences ; Échap annule le déplacement.
- `ui/chat.rs`, `navigation.rs`, `panels.rs` : rendu des vues, bulles,
  cartes et contrôles compacts ; recherches/filtres séparés sons et mèmes.
- `ui/appearance.rs`, `backgrounds.rs`, `ui/backgrounds.rs` : réglages et
  fonds image/GIF/vidéo, opacité, voile/flou et neuf ancrages. Les fonds
  animés restent silencieux, à 12 images/s, se suspendent avec la fenêtre
  inactive et sont libérés lorsque le module n'est plus affiché.
- `ui/shares.rs` : partage intégré ou flottant, déplacement, taille,
  réintégration et conservation des fenêtres détachées.
- Scripts : contrôle des gestes, nouvelles vues d'aperçu, tests matériels
  successifs et licences des polices ajoutées au paquet.

## Journal de cette reprise

1. Inventaire des écarts et intégration des fondations ; comparaison des
   accents Rust aux résultats du code Tauri sur trois couleurs et deux modes.
2. Premier raccordement de la disposition et de la personnalisation.
3. Première série de 13 vues et gestes de base validés. Les captures ont
   révélé des écarts d'espacement, de taille et d'arrondis ; corrections.
4. Nouvelle série de **25 vues** ouverte puis fermée sans panique : les
   quatre positions de navigation, cinq modules simultanés, rail/masqué,
   clair/AMOLED, fonds, partage, membres, réglages et autres écrans.
5. Gestes étendus validés avec lecture des préférences enregistrées :
   repli, annulation, quatre bords, taille, favoris, navigation, ordre,
   fermeture d'un module et réduction de fenêtre. Partage flottant :
   déplacement, redimensionnement et réintégration validés.
6. **24 tests natifs réussis, 2 ignorés**. Nouveaux cas : migration des
   préférences, géométrie, accents et boucle/pause/libération d'un fond
   vidéo FFmpeg réel. Les tests audio partagent un état global : exécution
   successive avec `--test-threads=1`.
7. Compilation optimisée et packaging terminés ; archive extraite,
   bibliothèques et fenêtre de connexion vérifiées. Taille : environ
   69,7 Mio compressés / 182,6 Mio extraits, modèles et FFmpeg exclus.

## Vérifications reproductibles

```sh
bash build-scripts/run-gpui.sh --test -- --test-threads=1
python3 build-scripts/check-gpui-ui.py
python3 build-scripts/check-gpui-layout.py
python3 build-scripts/check-gpui-package.py
```

Les scripts graphiques capturent uniquement leurs propres fenêtres de test.
Les résultats sont dans `sion-gpui/artifacts/parity` et `artifacts/layout`
(ignorés par Git). La série de 25 vues utilise aussi les scénarios `nav-left`,
`nav-right`, `nav-top`, `nav-bottom`, `layout-many`, `rail`, `hidden`, `light`,
`amoled`, `background`, `share`, `share-floating`, `members` et `poll`.
Le dernier contrôle du paquet a réussi. Les résultats détaillés sont dans
`sion-gpui/artifacts/release/package.json`. Les captures complètes ne
constituent pas encore une comparaison visuelle sur le compte réel.

## À faire ensuite

1. Reprendre les lots de `parite-gpui.md`, en commençant par les composants
   visuels, la navigation et l'écran principal. Comparer chaque lot à Tauri
   avant de le déclarer terminé.
2. Avec Picsou, dans le Chihuahuatistant : émission/réception, sourdine,
   périphériques, reconnexion, écran/son, caméra et bibliothèques entre
   GPUI et le client de production.
3. Essayer les sélecteurs natifs de thèmes/fonds et les autres parcours réels
   listés dans `docs/migration-gpui.md` : QR, notifications, administration,
   imports par URL, ASR/TTS/résumé et récupération depuis un autre appareil.

## Base précédente et mesures

Commits `9ab210c`, `4696d00`, `6d45754` : client expérimental et première
archive. Matrix chiffré entre deux comptes sur serveur jetable, conversion
audio réelle, 21 tests TTS/résumé et 6 tests ASR avaient été vérifiés.
Les deux tests ignorés dans la commande actuelle (Matrix jetable et
conversion d'extrait) ne sont pas relancés pour les changements de design.

Le vocal à plusieurs a été reporté parce que Picsou était en réunion.
La session GPUI connectée a été relevée à **269 Mio PSS**, contre **592 Mio
PSS** dans la capture Tauri 2.0.2 précédente. Cela ne garantit pas une
activité identique et ne valide pas la comparaison en vocal/partage.

À chaque reprise : lire ce fichier et `git status` avant de travailler ;
conserver les modifications utilisateur 2.0.3/Android hors des commits GPUI.

Dernier retour utilisateur : « on est très loin ». Le bilan précédent était
trop optimiste sur le portage des vues. Le prototype reste utilisable pour
développer et tester ; la reproduction fidèle de Sion reste le travail actif.

## Reprise après demande de fidélité visuelle

Lot actif : écran principal, navigation et chat. Une référence reproductible
utilisant les vrais composants React existe dans `build-scripts/gpui-reference` ;
les captures sont produites par `capture-gpui-reference.mjs`, sur un profil
fictif dont le réseau externe est bloqué. Les mesures de géométrie sont
conservées avec les images. Le client natif n'utilise pas ce rendu web.

Changements en cours : icônes SVG originales de Sion, commandes natives aux
dimensions explicites, carte du compte avec profil/avatars réels, liste des
salons et navigation réorganisées, en-tête et saisie du chat repris.
## Point de reprise — 6 novembre, 23 h 39

Branche `feat/gpui-interface`, base `68d5342`. Le travail ci-dessous est
encore non commité. Le binaire optimisé livré précédemment reste inchangé :
il ne contient pas les nouvelles corrections visuelles.

### Écrit et vérifié par comparaison

- La référence locale monte les vrais composants React, avec un compte
  fictif et des requêtes externes bloquées. Elle capture sept dispositions
  et conserve leurs dimensions dans `artifacts/reference`.
- Les icônes originales, les polices statiques avec l'espacement du CSS,
  la navigation, les salons, le compte, l'en-tête, les actions de messages
  et la saisie ont été repris. Le profil Matrix réel alimente maintenant
  le nom et l'avatar du compte.
- Les captures GPUI `parity-shell` et `parity-rail` sont produites. Sur
  l'écran principal à 1440 × 900, les rectangles principaux correspondent
  à la référence, à l'inset des bordures près. Les bulles et la saisie
  sont proches ; le code reste visuellement différent.
- Le chargement de l'historique se déclenche au défilement ; un événement
  explicite termine son indicateur, y compris sans nouveaux messages.

### Écrit, contrôle encore à faire

- Le scénario masqué a révélé une panique GPUI « hover style already set ».
  Le double gestionnaire de survol est retiré ; il faut recompiler et
  relancer la série des sept dispositions.
- Une police monospace Noto avec sa licence et son dérivé natif sont
  ajoutés pour corriger les blocs de code. Capture après compilation
  encore nécessaire.
- Les préférences et commandes de volume/activation séparés pour les
  deux boards, ainsi que les deux états de curseurs, sont ajoutés.
  Le nouveau rendu et le raccordement audio restent à terminer ; ne pas
  présenter cette partie comme testée.

### Prochaine étape concrète

1. Reproduire les cartes, la recherche, les catégories et le pied de la
   soundboard, puis ses variantes verticale et horizontale. Les captures
   de référence `soundboard` et `soundboard-bottom` existent avec un vocal
   fictif. Monter le même état dans l'aperçu GPUI.
2. Terminer les volumes/activations et leur application aux lectures.
3. Reprendre les vignettes de mèmes et l'onglet Voix ; leur présentation
   est encore celle du prototype.
4. Recompiler en développement, comparer les captures et rejouer les
   gestes de déplacement/redimensionnement. Exécuter les tests natifs
   successivement avant de commiter ce lot.
5. Continuer ensuite les appels/caméras/partage et les réglages selon
   `parite-gpui.md`. La parité complète reste à atteindre.

Les compilations restent limitées à un job et un cœur. Toujours utiliser
`run-gpui.sh` ou charger `gpui-environment.sh`, sinon WebRTC se recompile.
Ne pas relancer la longue compilation optimisée à chaque retouche.

## Point de reprise — 7 novembre, 0 h 05

Ce point remplace les tâches « contrôle encore à faire » du point précédent.

- **Compilé** : nouveau rendu natif des sons/mèmes, catégories hiérarchiques,
  recherche et ajout intégré, cartes verticales/horizontales, vignettes réelles,
  onglets Sons/Voix et première galerie de voix. Les imports/édition/suppression
  restent raccordés aux commandes existantes. Les droits d’ajout viennent du
  salon Matrix de la bibliothèque.
- **Raccordé et testé unitairement** : volumes/activations sons/mèmes distincts,
  côté lecture locale et réception, conservation des choix ; le volume du
  lecteur multimédia ne modifie plus celui des bibliothèques. La génération
  depuis une voix enregistrée réutilise son extrait Matrix et sa transcription.
  Ce parcours reste à essayer avec un modèle réel ; les tests ne le valident pas.
- **Comparé** : onze vues natives ouvertes/fermées sans panique. Les sept
  dispositions `shell`, `rail`, `hidden`, `nav-left`, `nav-top`, `nav-right`,
  `sidebar-right` passent le contrôle de rectangles. Le plantage du menu
  masqué et l’écart des paragraphes simples sont corrigés. Les deux boards
  sont aussi capturés en positions droite et basse. Les couleurs des vignettes
  fictives sont corrigées pour le format BGRA attendu par GPUI.
- **Tests natifs** : 25 réussis, 0 échec, 2 ignorés (Matrix jetable et conversion
  d’extrait). Les trois scénarios de gestes ont ensuite réussi : repli complet/rail/masqué,
  annulation du déplacement, quatre bords, redimensionnement, favori par
  menu contextuel et persistance, ordre des modules, fermeture isolée,
  fenêtre étroite, déplacement/taille/réintégration du partage flottant.
  Un passage intermédiaire avait perdu X11 ; l’accès a été revérifié, les
  scénarios rejoués avec succès et le test protège désormais le journal
  contre une boucle au démarrage. Le journal complet intermédiaire est
  conservé compressé.

Comparaison reproductible :

```sh
node build-scripts/capture-gpui-reference.mjs shell rail hidden nav-left nav-top nav-right sidebar-right soundboard soundboard-bottom memeboard memeboard-bottom
python3 build-scripts/check-gpui-ui.py parity-shell parity-rail parity-hidden parity-nav-left parity-nav-top parity-nav-right parity-sidebar-right parity-soundboard parity-soundboard-bottom parity-memeboard parity-memeboard-bottom --destination sion-gpui/artifacts/matched
python3 build-scripts/compare-gpui-layouts.py
```

Les résultats incluent `geometry-comparison.json` et `comparison.html`
(superposition réglable). Ces artefacts sont ignorés par Git ; les scripts
et fixtures permettant de les reproduire font partie du code.

**À reprendre ensuite** : les vues caméras/partage et appel, puis finir le
parcours Voix, les non-lus/menus de compte et de salon, les médias du chat
et les réglages selon
`parite-gpui.md`. La coloration de certains éléments Rust dans les blocs de
code, les aperçus animés et les panneaux très bas restent à affiner.

Le binaire à jour est `src-tauri/target/debug/sion-gpui` ; lancement avec
`bash build-scripts/run-gpui.sh`. **La release et son archive n’ont pas été
reconstruites** : les relancer n’affichera pas ces changements.
