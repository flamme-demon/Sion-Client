# Patch Sion sur `gpui-pre-wgpu` 0.3.15

Moteur de rendu wgpu de gpui-pre (Linux ; remplace blade).

## `0001-reutiliser-et-borner-les-envois-atlas.patch` — `src/wgpu_atlas.rs`

- `PlatformAtlas::update` : une image de mêmes dimensions réutilise sa tuile
  (vidéo, partage d'écran, aperçus). L'envoi part au prochain `before_frame`,
  avant que la scène n'échantillonne la tuile.
- Un seul envoi en attente par tuile : les pixels les plus récents remplacent
  les précédents. Une fenêtre qui ne dessine plus (masquée sous Wayland) ne
  cumule donc pas les frames décodées pendant ce temps
  (`docs/incident-gpu-gpui-2026-11-09.md`).
- Retirer une tuile annule son envoi en attente (l'amont ne le fait que quand la
  texture entière est libérée).
- `upload_diagnostics` (debug) : envois et octets en attente, tuiles et textures
  vivantes, pour `build-scripts/check-gpui-atlas-stall.py`.

Statut amont : absent ; à vérifier à chaque mise à jour de gpui-pre.

## `0002-vulkan-avant-gl.patch` — initialisation Linux

À la création de la première fenêtre, essayer Vulkan matériel sans initialiser
EGL. Si la surface, l’adaptateur ou le périphérique ne conviennent pas, recréer
une instance **et sa surface** avec la sélection Vulkan + GL d’origine. Cela
laisse notamment passer OpenGL matériel avant Vulkan logiciel. En présence
de `ZED_DEVICE_ID`, garder directement la sélection d’origine. Les fenêtres
suivantes réutilisent le contexte retenu. La reprise après perte de périphérique
et le rendu sans fenêtre ne changent pas.

Test isolé du repli sans pilote Vulkan puis sans aucun pilote, sur un Xvfb
équipé d’OpenGL logiciel, depuis la racine :

```sh
python3 build-scripts/run-gpui-headless.py -- python3 build-scripts/check-gpui-backends.py
```

La sonde vérifie le rendu de la connexion, la présence de `Native(Gl)` après
un seul repli dans le journal du profil isolé, puis la sortie 1 sans panique si
GL manque aussi. Ajouter `--binary sion-gpui/target-release/release/sion-gpui`
pour le client release. Tester aussi sur matériel : sous Linux, sans sélection
explicite du GPU, vérifier `Rendu : Native(Vulkan)` sans repli dans
`[sion_gpui::gpu]` et l’absence d’initialisation GL par wgpu. Voir les propositions
amont zed-industries/zed#65755 et #63313. Retirer le patch lorsque la version
de gpui-pre utilisée intègre un comportement équivalent vérifié sur les deux
chemins.

## `0003-occupation-de-l-atlas.patch` — `src/wgpu_atlas.rs`

`upload_diagnostics` (debug) compte aussi les octets des textures d'atlas
vivantes et la part couverte par des tuiles. Le relevé `[resources]` de Sion
les publie toutes les 30 s (`ui.atlas_texture_bytes`, `ui.atlas_tile_bytes`) :
c'est la part de la VRAM que tiennent les images et le texte. Champs ajoutés
par `../gpui-pre/0004-occupation-de-l-atlas.patch`.

Statut amont : outil Sion.

## `0004-validation-vulkan-sur-demande.patch` — `src/wgpu_context.rs`

En debug, `InstanceFlags::default()` charge la couche de validation Khronos.
Elle tient un historique qui grossit à chaque image rendue, dans le tas glibc :
2 Mo par minute de vidéo en ligne dans un aperçu isolé, et environ 600 Mo après
36 h d'appel dans une session réelle, plus 43 Mo dès le démarrage. Sans elle,
le tas reste stable. Le patch retire `VALIDATION` des drapeaux par défaut et
applique `with_env()` : `WGPU_VALIDATION=1` la recharge pour déboguer un rendu.
Le build release n'est pas concerné, car wgpu n'y active pas la validation.

Statut amont : choix Sion.

## `0005-moins-de-memoire-video.patch` — `src/wgpu_context.rs`, `src/wgpu_atlas.rs`

- Blocs de mémoire vidéo de 4 à 8 Mo. `MemoryHints::MemoryUsage` part de 8 Mo et
  double à chaque nouveau bloc jusqu'à 64 : 32,8 Mo réservés pour 20,6 utilisés
  dans une fenêtre ordinaire. Une ressource plus grande garde son propre bloc, à
  sa taille.
- Première texture d'atlas de chaque sorte en 512 × 512 (1024 × 1024 ensuite), et
  texture à la taille exacte pour une image trop grande pour en côtoyer une
  autre (fond animé, vidéo).

Mesuré le 2026-12-24 sur une carte AMD (RADV), fenêtre de 1440 × 900 : 4 à 12 Mo
de moins selon l'écran, charge de la carte 0,82 → 0,55 % avec un fond animé, et
rendu identique au pixel près sur sept écrans. Les deux réglages vont ensemble :
pris seuls, ils ne libèrent aucun bloc.

Statut amont : choix Sion.
