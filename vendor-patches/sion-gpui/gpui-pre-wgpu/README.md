# Patch Sion sur `gpui-pre-wgpu` 0.3.15

Moteur de rendu wgpu de gpui-pre (Linux ; remplace blade). Un seul patch,
`0001-reutiliser-et-borner-les-envois-atlas.patch`, dans `src/wgpu_atlas.rs` :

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
