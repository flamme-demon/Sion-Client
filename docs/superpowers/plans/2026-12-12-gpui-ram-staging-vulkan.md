# Sion GPUI — Corriger la croissance de RAM du registre Vulkan

> **Pour l’exécution :** utiliser `superpowers:subagent-driven-development` ou `superpowers:executing-plans`. Cocher les étapes sur preuves, pas au seul vu de la compilation.

**Objectif :** éliminer la croissance CPU du registre de noms de débogage déclenchée par les buffers temporaires de wgpu, sans retirer le rendu Vulkan ni sa validation.

**Architecture :** garder le cycle actuel de création, d’envoi et de destruction des buffers. Ne changer que la transmission du libellé des `StagingBuffer` internes au HAL, ou privilégier un correctif amont confirmé équivalent.

**Périmètre :** GPUI uniquement ; pas de changement dans Tauri, le pilote système ni le profil utilisateur. Ne pas mélanger ce correctif avec l’optimisation du démarrage : `2026-12-12-gpui-ram-demarrage.md`.

## Diagnostic — bug confirmé

- Sur bêta.5 debug, la trace du 11 décembre 2026 montre un `mmap` de **10,25 Mio** à 15 h 06 min 24 s, puis **20,5 Mio** à 15 h 23 min 39 s, avec la même pile et libération du premier bloc. Chemin : `Queue::write_buffer` → `StagingBuffer::new` → `Device::create_buffer` → `vkSetDebugUtilsObjectNameEXT` → `libVkLayer_khronos_validation.so`. Trace locale : `~/.cache/sion-native.14v5zz70/mmap.log:3602` et `:7301`.
- Dans la version installée de la couche (1.4.363.1), `layers/error_message/logging.cpp:497` insère une entrée par identifiant de buffer dans `debug_utils_object_name_map`. Les identifiants enveloppés sont uniques ; le chemin `DestroyBuffer` ne retire pas le nom de ce registre. Le même texte `(wgpu internal) Staging` est donc enregistré plusieurs fois, même si les buffers sont détruits. Le redimensionnement libère l’ancienne table mais conserve les entrées.
- À 20 h 51, le compteur glibc `mmapped_bytes` a pris **164 Mio** sur un saut RSS de **171 Mio**, sans hausse de la VRAM. C’est la même signature de doublement ; cette dernière allocation n’a pas été tracée directement. Le test court avec un fond vidéo seul ne reproduisait pas la hausse : il ne suffit pas comme test de non-régression.

## Étapes et critères d’acceptation

- [x] **Reproduire sur la version témoin.** Ajouter une sonde GPU isolée qui effectue des `Queue::write_buffer` répétés sur un buffer destination réutilisé. Soumettre les copies par lots et attendre régulièrement leur achèvement pour borner les transferts en vol. Utiliser Radeon/RADV avec `VK_LAYER_KHRONOS_validation` réellement mappée. Après chauffe, augmenter la charge jusqu’à observer un palier ou capturer la pile de l’allocation fautive. Conserver le nombre d’écritures, la trace et les relevés ; si le témoin ne reproduit pas, le test n’est pas discriminant.
- [x] **Vérifier l’amont, puis appliquer le changement minimal.** Examiner la couche Vulkan et wgpu avant d’introduire un patch. Pour `wgpu-core 30.0.2`, le point ciblé est `src/resource.rs:1263`, `StagingBuffer::new(device, size)` : ne plus transmettre le label de ce buffer interne, sans modifier `MAP_WRITE | COPY_SRC`, `TRANSIENT` ni la libération. Préserver les noms des autres objets, la validation et les diagnostics d’erreur. Ne pas utiliser `DISCARD_HAL_LABELS` globalement ni passer un nom vide en guise de suppression. Si un patch local reste nécessaire, l’enregistrer dans `vendor-patches/sion-gpui/wgpu-core/` avec l’entrée correspondante dans `vendor-patches/vendor.toml` et `[patch.crates-io]` de `sion-gpui/Cargo.toml` ; ne pas éditer un `vendor/` généré comme livraison.
- [x] **Faire passer la même sonde après correction.** Même pilote, couche active, données, cadence et nombre d’écritures ; répéter au moins jusqu’à la charge ayant déclenché le palier témoin. Le nommage des buffers de staging et les paliers correspondants doivent disparaître, la RAM native doit se stabiliser après chauffe, et la lecture du buffer destination doit rendre les mêmes données. Un petit écart de RSS ou la disparition du seul pic historique ne valide pas cette étape.
- [x] **Vérifier le client GPUI.** Exécuter `python3 build-scripts/vendor-patches.py check` si un patch est livré, `bash build-scripts/run-gpui.sh --check` et `bash build-scripts/run-gpui.sh --test`. En aperçu isolé, vérifier le rendu du texte et du fond vidéo, l’ouverture/fermeture du lecteur et d’un partage simulé, sans nouvelle erreur de validation.

## Résultats — Linux, Radeon RX 7900 XTX (RADV)

**Le palier est reproduit sur le témoin et absent avec le patch.** Test isolé
`sion-gpui/src/glibc_heap/staging.rs`, couche 1.4.363.1 chargée, 32 lots de
chauffe puis 1 024 lots de 256 écritures. Chaque lot attend la fin de la file.
Le test vérifie les 256 valeurs finales avant le seuil de mémoire (8 Mio).

| Indicateur | Témoin | Corrigé |
|---|---:|---:|
| `mmapped_bytes`, 32 768 → 262 144 écritures | 3 977 216 → 22 786 048 o | 1 290 240 → 1 290 240 o |
| Variation de `in_use_bytes + mmapped_bytes` entre ces deux relevés | +28,79 Mio | +0,033 Mio |
| Blocs de 10,25 et 20,5 Mio dans les traces de contrôle | présents | absents |
| Verdict après chauffe | échec : +32,28 Mio au maximum | succès, lecture conforme |

Le maximum après chauffe et la différence entre les deux relevés n’ont pas
le même point de départ. Le témoin échoue sur la mémoire, pas sur les données.
Le correctif se limite au HAL Vulkan du `StagingBuffer` interne ; voir
[patch et commande de reproduction](../../../vendor-patches/sion-gpui/wgpu-core/README.md).

Sur le debug reconstruit, aperçu vidéo natif isolé sous Wayland : **2 505 images
à 300 s**, RSS 280,25 → 280,42 Mio et mémoire anonyme 89,96 → 90,01 Mio
entre 30 et 300 s. Les cinq relevés glibc après lancement restent à 2,76 Mio
pour `mmapped_bytes` ; `in_use_bytes` passe de 23,26 à 25,15 Mio. VRAM du
client : 74 468 → 74 660 Kio. Essai XWayland : 520 images à 60 s. Pas de
nouvelle erreur de validation Vulkan. Le contrôle visuel couvre aussi emoji,
connexion, fond animé sans focus, lecteur et partage simulé avec PiP. Contrôles
des dépendances et `--check` réussis ; `--test` : 883 réussis, 0 échec,
9 ignorés. La sonde GPU, ignorée par défaut, passe séparément sur RADV.

- [ ] **Après relance volontaire du client corrigé**, suivre une session réelle
  de plusieurs heures dans les journaux `[resources]`. Comparer les mêmes phases
  (fenêtre visible, vocal, partage puis repos) et distinguer les éventuelles
  variations d’autres allocations. Le processus resté ouvert utilisait encore
  le binaire témoin ; ses chiffres ne valident pas la correction.
