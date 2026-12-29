# Correctifs Sion sur les dépendances

Sion ne forke pas ses dépendances. Quand une bibliothèque doit être corrigée,
on garde sa version publiée sur crates.io et on ajoute un patch ici.

- `vendor.toml` liste chaque dépendance corrigée : dossier généré (`path`),
  crate, version, SHA-256 de l'archive crates.io, dossier de patchs et
  fichiers de publication retirés (`Cargo.lock`, `.cargo_vcs_info.json`…).
- `<consommateur>/<crate>/NNNN-sujet.patch` : un sujet par patch, appliqué
  dans l'ordre avec `git apply -p1`. L'en-tête dit ce que fait le patch,
  pourquoi, et s'il existe en amont.
- `<consommateur>/<crate>/README.md` : notes détaillées reprises des anciens
  `SION_PATCH.md`.

Les dossiers `vendor/` sont générés et ne se modifient jamais à la main :

```bash
python3 build-scripts/vendor-patches.py check      # dossiers = crates.io + patchs (CI)
python3 build-scripts/vendor-patches.py outdated   # versions plus récentes publiées
python3 build-scripts/vendor-patches.py update     # dernière version + patchs réappliqués
python3 build-scripts/vendor-patches.py apply      # régénère après un changement de patch
python3 build-scripts/vendor-patches.py diff sion-gpui/vendor/gpui-pre > nouveau.patch
```

`update` ne change rien tant qu'un patch bloque : les sources de la nouvelle
version, avec les morceaux applicables et les `.rej`, sont posées dans
`target/vendor-port/`. On porte alors le patch, ou on le supprime si l'amont a
corrigé le problème, puis on relance `update`, `cargo update -p <crate>`, la
compilation et les tests.

Les patchs regroupés en `0001-correctifs-sion.patch` viennent de copies
modifiées en un seul commit. Ils se découpent par sujet au fil des mises à
jour, en s'appuyant sur le `README.md` du dossier.
