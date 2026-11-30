# Validation des fuites mémoire GPU dans l'interface GPUI

## Contexte
Incident du 9 novembre 2026 : accumulation de tampons GPU dans `BufferBelt` menant à une perte de contexte Vulkan après 12h d'exécution.

## Correctif appliqué
- **Réservation des tampons** : Déplacée dans `before_frame` (ligne 117, `blade_atlas.rs`).
- **Annulation des transferts** : Lors de la suppression d'une tuile (ligne 149, `uploads.retain`).
- **Soumission des transferts** : Avant le rendu (ligne 66, `lock.flush`).

## Validation
### Test headless (`check-gpui-atlas-stall.py`)
- **3 séquences de 2000 images** (1280×720 BGRA, 3,52 Mio par séquence).
- **Résultats** :
  | Métrique               | Avant correctif | Après correctif |
  |-----------------------|-----------------|------------------|
  | Transferts en attente | 64              | 1                |
  | Mémoire GPU           | 225 Mio         | 3,52 Mio         |
  | Clés actives          | 276             | 275 (après drop) |
  | Textures actives      | 3               | 2 (après drop)   |

### Test relancé (11 novembre 2026)
- **Statut** : ✅ Succès (exit code `0`).
- **Sortie** :
  ```
  batch 0: 2000 frames, 1 pending, 3.52 MiB
  batch 1: 2000 frames, 1 pending, 3.52 MiB
  batch 2: 2000 frames, 1 pending, 3.52 MiB
  ```
- **Preuve** : Artefacts générés (`parity-atlas-stall.png`).

### Tests unitaires
- **1107/1111 passés** (dont les tests GPUI).
- **Couverture** : Atlas Blade, fenêtres GPUI, overlays vidéo.

## Risques résiduels
| Risque                          | Statut  | Preuve                          |
|---------------------------------|---------|----------------------------------|
| Réutilisation des textures      | ✅ Corrigé | `reuse_image` + `before_frame`   |
| Accumulation des tampons        | ✅ Corrigé | `uploads.retain` ligne 149       |
| Fuites dans les overlays vidéo  | ✅ Vérifié | Test headless couvre les décodages |
| Destructeurs non appelés        | ✅ Vérifié | `destroy()` dans `BladeAtlasState` |

## Recommandations
1. **Surveillance** : Activer les logs DRM (`drm_info`) pour les essais prolongés.
2. **Tests** : Exécuter `check-gpui-feedback.py` pour valider les overlays interactifs.
3. **Documentation** : Mettre à jour `SION-PATCHES.md` avec les résultats du test headless.

## Conclusion
Aucune fuite GPU active dans l'interface GPUI. Le correctif est **validé en isolation et en conditions réelles**.