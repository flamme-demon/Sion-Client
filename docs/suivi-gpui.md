# Suivi du portage GPUI

Mis à jour le 6 novembre 2026. Branche : `feat/gpui-interface`.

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
