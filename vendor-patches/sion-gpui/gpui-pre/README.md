# Patchs Sion sur `gpui-pre` 0.3.15

`gpui-pre` (instantané de zed publié chaque semaine sur crates.io, Apache-2.0)
remplace `gpui` 0.2.2 depuis le passage à GPUI Kit 0.12. La copie
`sion-gpui/vendor/gpui-pre` est générée par `build-scripts/vendor-patches.py` :
archive crates.io vérifiée (sha256 de `vendor.toml`) + ces patchs.

| Patch | Sujet | Statut amont |
|---|---|---|
| `0001-reutiliser-les-textures-video.patch` | `PlatformAtlas::update` (défaut : non pris en charge), `Window::reuse_image`, compteurs `AtlasUploadDiagnostics` / `Window::image_upload_diagnostics` (debug) | Absent en amont |
| `0002-trace-des-frames.patch` | `SION_GPUI_FRAME_TRACE=<fichier>` : une ligne par dessin (`D`), présentation (`P`) et mouvement de souris (`E`), builds debug seulement | Outil Sion (`probe-gpui-meeting-drag.py`) |
| `0003-depot-de-fichiers-apres-le-clavier.patch` | Un dépôt de fichier venu d'une autre application (`FileDropEvent`) compte comme saisie pointeur. Sans lui, après une frappe au clavier, aucune hitbox n'était « survolée » pendant le glisser (la source garde le pointeur, aucun `MouseMove` n'arrive) et le dépôt sur le chat était ignoré sans message | Bug amont, à proposer à zed ; vérifié par `check-gpui-composer.py` (dépôt panneau Paramètres ouvert après Ctrl+,) |
| `0004-occupation-de-l-atlas.patch` | `AtlasUploadDiagnostics` : octets des textures d'atlas et part couverte par des tuiles vivantes (debug), publiés dans le relevé `[resources]` (`ui`) | Outil Sion, avec `../gpui-pre-wgpu/0003` |
| `0005-presenter-sans-redessiner.patch` | `Window::present_reused_images` : après `reuse_image`, présente à nouveau la scène sans redessiner la vue. Le fond animé remplace ses pixels 12 fois par seconde : l'interface n'est plus reconstruite à chaque image (fil principal 8,4 → 2,1 % d'un cœur sur le même aperçu) | Outil Sion, avec `0001` ; sans lui, `background_tick` (`ui/backgrounds.rs`) redessine comme avant |

`reuse_image(previous, next)` remplace les pixels d'une image d'une seule frame
de mêmes dimensions sans réallouer sa tuile ; en cas de succès `next` prend
l'identité de `previous` (ne pas libérer l'ancienne clé). Premier affichage,
redimensionnement ou moteur sans prise en charge : retour `false`, l'appelant
garde le remplacement habituel. Le moteur wgpu l'implémente
(`../gpui-pre-wgpu/`) ; DirectX (Windows) garde le parcours par défaut, comme
avec gpui 0.2.2.

Retirés à la migration, car corrigés ou devenus inutiles en amont : texte
tronqué qui perdait ses styles, littéraux `f32` de taffy, série Wayland du
presse-papiers (`SerialTracker::selection_serial`), marqueurs de plantage blade
(blade n'existe plus), `ExternalPaths::new` / `Window::dispatch_file_drop`
(`ExternalPaths` est public et `Window::dispatch_event` aussi).
