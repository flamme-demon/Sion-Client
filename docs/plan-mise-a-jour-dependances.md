# Plan de mise à jour des dépendances — Sion (GPUI, cœur partagé, Tauri)

**Date** : 24 novembre 2026
**Périmètre** : `sion-gpui/`, `src-tauri/` (workspace : `sion-client`, `sion-matrix`, `native-audio`, `camera-effects`), `crates/{sion-asr,sion-inference,sion-video}`, les crates vendorisés et les scripts de build.
**Nature** : audit **en lecture seule**. Aucun `Cargo.toml`, `Cargo.lock`, source ou crate vendorisé n'a été modifié ; le seul fichier écrit est ce document.
**Audit précédent** : `docs/audit-dependances-2026-10-13.md` et `docs/mise-a-jour-dependances-2026-10-13.md` (état au 13/10). Ce plan reprend l'inventaire à zéro et va plus loin sur les correctifs vendorisés et les avis RUSTSEC.

---

## 1. En une page

### 1.1 Les dix retards qui comptent

| # | Composant | Aujourd'hui → amont | Pourquoi c'est important | Coût |
|---|---|---|---|---|
| 1 | **libwebrtc + webrtc-sys + livekit** | 0.3.52 / 0.3.49 / 0.9.5 → **0.4.2 / 0.3.55 / 0.12.0** | Trois classes de fuites (transceiver/encodeur VAAPI, tampons VA par image, pistes à la fermeture de salle), un **abort** VAAPI sur l'en-tête SPS (`bitstream_put_ui`), et surtout : l'artefact précompilé de `libwebrtc 0.3.52` est **antérieur au rafraîchissement des ancres TLS** de LiveKit 0.9.7, qui retire les racines cross-signant les intermédiaires eMudhra compromis le 20/10. | **Élevé** — 31 fichiers de patch à reporter sur 53 fichiers de delta amont (webrtc-sys 42, libwebrtc 11) |
| 2 | **zip** (GPUI) | 0.6.6 → **9.8.2** | 6 avis RUSTSEC : évasion par lien symbolique à l'extraction, SUID/SGID préservés, abort sur entrée malformée, `ZipStreamReader` qui écrit sous un autre nom que l'en-tête local. Dépendance **directe** de `sion-gpui`. | Faible (2 sites dans `diagnostic.rs`) |
| 3 | **rustls** | 0.23.45 → **0.23.46** | 4 avis : données applicatives envoyées au serveur externe après un refus ECH, downgrade d'échange de clés, décompression Brotli à 1 Gio avant authentification, `Debug` qui expose les secrets de session. Dépendance directe des **deux** manifestes. | Très faible (`cargo update`) |
| 4 | **rustls-webpki / webpki-roots** | 0.103.15 → **0.103.16** ; 1.0.9 → **1.0.10** | Vérification de certificat qui accepte des intermédiaires non fiables ; magasins racine qui font encore confiance aux intermédiaires **emSign/eMudhra**. Même famille de problème que le point 1. | Très faible |
| 5 | **vodozemac** (E2EE Matrix) | 0.11.1 → **0.11.2** | 3 avis : zéroïsation dégradée des secrets (×2), panique sur clé Ed25519 Base64 malformée. Transitif de `matrix-sdk-crypto`, mais corrigeable par `cargo update` (l'exigence est `^0.11.0`). | Très faible |
| 6 | **tokio** | 1.53.2 → **1.54.1** | RUSTSEC-2026-0386 : `AsyncFd::new` viole la sûreté des E/S (corrigé en 1.53.3). Dépendance directe des deux manifestes. | Très faible |
| 7 | **url / cookie / rustix / ctutils** | 2.5.8→2.5.9 ; 0.18.2→0.18.3 ; 1.1.5→1.1.6 ; 0.4.3→0.4.4 | Débordement de pile dans `Url::origin()` sur des `blob:` imbriqués ; nonce de cookie qui se répète après `fork()` ; `xattr` qui marque des octets non écrits comme initialisés ; génération de masque non constante. | Très faible (locks) |
| 8 | **gpui-component** | 0.5.1 → **0.11.0** | **Faux retard** : à partir de 0.6.0, le projet a changé de socle (`gpui-pre`, un instantané hebdomadaire de zed publié sous un autre nom) et le sous-système texte a été réécrit. Ce n'est pas une montée de version, c'est une migration d'interface. | **Très élevé**, à décider comme un projet |
| 9 | **tauri / runtime-wry / wry** | 2.12.3 / 2.12.1 / 0.57.0 → **2.12.7 / 2.12.5 / 0.57.3** | Correctifs Linux (crash de redimensionnement sans décorations, deadlock d'événement, panique IPC sur URI vide) et surtout : **2.12.5 rend notre patch `undecorated_resizing` inutile** (`webview.toplevel()` remplace `parent()?.parent()?`). | Moyen (rebaser 1 patch wry, supprimer 1 patch) |
| 10 | **libsqlite3-sys / ruma-identifiers-validation** | 0.38.2 ; 0.12.1 | CVE SQLite 2026-119375 et deux paniques de validation d'identifiants Matrix. **Aucun correctif accessible** : `matrix-sdk-sqlite 0.19.1` épingle `rusqlite 0.40.2`, et `matrix-sdk 0.19.1` épingle `ruma 0.17`. À suivre côté amont. | Nul aujourd'hui, bloqué |

Trois montées utiles mais non urgentes complètent la liste : `ffmpeg-next` 9.0.0 → 9.1.0, `tract-onnx` 0.23.8 → 0.23.10, `transcribe-cpp` 0.4.0/0.4.1 → 0.4.2.

### 1.2 Patchs vendorisés : ce qui peut disparaître

Sur 9 crates vendorisés et une quarantaine de correctifs Sion, **trois correctifs disparaissent** avec les bonnes montées (et une dépendance figée, `zip`, disparaît avec son lot) ; tout le reste doit être reporté.

| Patch | Crate | Disparaît quand | Vérifié |
|---|---|---|---|
| `release_frame_param_bufs` (fuite VAAPI, rétroportage du 24/11) | `webrtc-sys` | `webrtc-sys` ≥ **0.3.55** | Oui : présent 4× dans l'amont 0.3.55 |
| Identifiants de périphérique audio par index (`sion-adm-index:`) | `webrtc-sys` | `webrtc-sys` ≥ **0.3.55** | Oui : l'amont 0.3.55 synthétise `index:<n>` |
| Recherche du `GtkWindow` ancêtre (`resizable_window`) | `tauri-runtime-wry` | `tauri-runtime-wry` ≥ **2.12.5** | Oui : `webview.toplevel()?` en amont |
| `zip` 0.6.6 (pas un patch, une dépendance figée) | — | montée à zip 9 | — |

**Ne disparaissent pas** : l'arrêt du transceiver dans `unpublish_track` (LiveKit 0.12.0 ne l'a toujours pas ; PR #1692 **ouverte** et #1381 **ouverte**), le gain de lecture `set_volume`, les normalisations SDP Opus/Vidéo, `parse_stats` (l'amont 0.4.2 fait toujours `.unwrap()`), le contexte GLib privé, le recalage ADM, le portage NVIDIA Windows, l'extension `sion-audio`, la politique de route ICE, la pression mémoire WebKit, le correctif notify-rust, le correctif `xattr`, la transparence softbuffer, et les 12 correctifs GPUI / 2 correctifs gpui-component.

### 1.3 Ordre des lots

```
Lot 1  Sécurité, locks seulement ................ 1 demi-journée, risque quasi nul
Lot 2  zip 0.6.6 → 9 (GPUI) ..................... 1 demi-journée
Lot 3  Tauri 2.12.7 + runtime-wry 2.12.5 + wry 0.57.3  1-2 jours
Lot 4  LiveKit 0.12 + libwebrtc 0.4.2 + webrtc-sys 0.3.55   1-2 semaines
Lot 5  Petites montées 0.x / 1.x ................ 2-3 jours
Lot 6  gpui-component / gpui-pre ................ projet séparé, à décider
```

Le lot 4 est le seul qui touche le cœur temps réel ; il doit être fait **après** le lot 1 (pour que la base soit saine) et **avant** le lot 6 (parce qu'une migration gpui-pre change la façon de tester l'interface).

---

## 2. Méthode, et confiance dans les chiffres

### 2.1 `cargo outdated` : installé, mais inutilisable ici

`/usr/bin/cargo-outdated` version **0.19.0** existe. Les deux invocations demandées échouent, pour deux raisons distinctes qui tiennent au fonctionnement de l'outil (il recopie le manifeste dans un répertoire temporaire **en retirant les dépendances `path` et les `[patch.crates-io]`**) :

```
$ cargo outdated --manifest-path sion-gpui/Cargo.toml -R --format json
error: failed to parse manifest at `.../cargo-outdatedMqka25/Cargo.toml`
  feature `local-inference` includes `dep:sion-asr`,
  but `sion-asr` is not listed as a dependency

$ cargo outdated --manifest-path src-tauri/Cargo.toml -R --format json
error: failed to select a version for `webrtc-sys`.
  versions that meet the requirements `=0.3.49` are: 0.3.49
  package `sion-client` depends on `webrtc-sys` with feature `sion-audio`
  but `webrtc-sys` does not have that feature
```

Le second message est instructif : sans notre `[patch.crates-io]`, la feature `sion-audio` n'existe pas sur la crate du registre. **Aucun contournement propre n'existe** sans modifier un manifeste, ce qui est hors périmètre.

**Intégrité des verrous** : `cargo outdated` crée bien un répertoire temporaire (dans `$TMPDIR`, supprimé ensuite) mais **n'a pas touché aux `Cargo.lock`**. Empreintes SHA-256 relevées avant et vérifiées après les deux exécutions :

```
1839e7f50e5f02fe58e9daf41e6be3ee7744c721560c5c09796f4ff6539b2558  sion-gpui/Cargo.lock
243bc54a59675854df44864594ea9048084a0cbbb04f4d1b99d9ded4a888a231  src-tauri/Cargo.lock
6f08fe8509611d240442ca63345d9c566d7307d61067cdb33b608d40f1ab26fa  crates/sion-video/Cargo.lock
```

`git diff --stat` des verrous est identique avant/après (arbre déjà sale au départ : `sion-gpui/Cargo.lock` +267 lignes, `src-tauri/Cargo.lock` 3 lignes, `crates/sion-video/Cargo.lock` +1 — ce sont les modifications de l'utilisateur, pas les miennes).

### 2.2 Substitution appliquée

Pour chaque dépendance **directe**, la version verrouillée a été lue dans `Cargo.lock` (en sélectionnant celle qui satisfait l'exigence du manifeste, pas la première de la liste), et la dernière version a été obtenue par l'**index sparse** `index.crates.io` (fichiers statiques, sans quota) puis l'API `crates.io` pour les dates. Les 1 115 crates des trois verrous ont été couvertes ; les seuls échecs sont les crates internes (`sion-*`, 404 attendus).

### 2.3 `cargo audit` : absent

`cargo-audit` n'est **pas installé** (`which cargo-audit` → rien). Pour ne pas rendre un audit sécurité vide, un contrôle équivalent a été fait hors ligne : téléchargement de `RustSec/advisory-db` (`main`, 1 573 avis) dans le répertoire de travail temporaire, puis croisement des `Cargo.lock` avec les plages `patched`/`unaffected` de chaque avis. Résultat : **41 avis distincts applicables** — 22 vulnérabilités, 3 « unsound », 16 « unmaintained ». Ce contrôle maison ne remplace pas `cargo audit` (il ne gère pas les avis `informational = "notice"` ni les features désactivées) ; installer `cargo-audit` et l'ajouter à la CI reste la bonne pratique.

---

## 3. Photographie des dépendances directes

Légende « saut » : `patch` = compatible, `mineur` = compatible si ≥1.0, `0.x mineur (cassant)` = rupture, `MAJEUR` = rupture. La colonne « famille » indique qui compile la crate : GPUI seul, Tauri seul, ou les deux (cœur partagé — c'est là que tout changement doit être vérifié deux fois).

| Crate | Famille | Actuel | Dernière | Saut | Usage |
|---|---|---|---|---|---|
| gpui | GPUI | 0.2.2 | 0.2.2 | — | interface |
| gpui-component | GPUI | 0.5.1 | 0.11.0 | 0.x cassant | widgets |
| gpui-component-assets | GPUI | 0.5.1 | 0.5.1 | — | icônes |
| markdown | GPUI | 1.0.0 | 1.0.0 | — | rendu markdown |
| rustybuzz | GPUI | 0.20.1 | 0.20.1 | — | shaping |
| svgtypes | GPUI | 0.15.3 | 0.16.2 | 0.x cassant | SVG |
| material-colors | GPUI | 0.5.0 | 0.5.0 | — | palette |
| libloading | GPUI | 0.8.9 | 0.9.1 | 0.x cassant | chargeur `sion-video` |
| chrono | GPUI | 0.4.45 | 0.4.45 | — | horodatage (avis « unmaintained ») |
| directories | GPUI | 6.0.0 | 6.0.0 | — | chemins |
| keyring | GPUI | 3.6.3 | 4.2.0 | MAJEUR | coffre (GPUI seulement) |
| zip | GPUI | **0.6.6** | **9.8.2** | MAJEUR (0.x) | export diagnostic |
| ffmpeg-next | GPUI | 9.0.0 | 9.1.0 | mineur | `sion-video` (épinglé `=9.0.0`) |
| glib | GPUI | 0.21.5 | 0.22.11 | 0.x cassant | boucle GLib du portail écran — **ne pas monter** (§5.1) |
| livekit | GPUI+Tauri | **0.9.5** | **0.12.0** | 0.x cassant | voix |
| webrtc-sys | GPUI+Tauri | **0.3.49** | **0.3.55** | patch | voix native (vendorisé) |
| libwebrtc | GPUI+Tauri | **0.3.52** | **0.4.2** | 0.x cassant | voix native (vendorisé) |
| reqwest | GPUI+Tauri | 0.13.5 | 0.13.5 | — | HTTP |
| rustls | GPUI+Tauri | **0.23.45** | **0.23.46** | patch | TLS |
| tokio | GPUI+Tauri | **1.53.2** | **1.54.1** | mineur | runtime |
| ab_glyph | GPUI+Tauri | 0.2.32 | 0.2.32 | — | glyphes |
| tiny-skia | GPUI+Tauri | 0.12.0 | 0.12.0 | — | raster 2D |
| image | GPUI+Tauri | 0.25.10 | 0.25.10 | — | décodage |
| arboard | GPUI+Tauri | 3.7.0 | 3.7.0 | — | presse-papiers |
| rfd | GPUI+Tauri | 0.17.2 | 0.18.0 | 0.x cassant | dialogue fichier |
| scraper | GPUI+Tauri | 0.27.0 | 0.29.0 | 0.x cassant | HTML |
| cpal | GPUI+Tauri | 0.18.2 | 0.18.2 | — | audio |
| qrcode | GPUI+Tauri | 0.14.1 | 0.15.0 | 0.x cassant | QR — **garder 0.14** (matrix-sdk) |
| ashpd | GPUI+Tauri | 0.13.13 | 0.14.3 | 0.x cassant | portails XDG — **ne pas monter** (zbus 6) |
| zbus | GPUI+Tauri | 5.19.0 | 6.5.0 | MAJEUR | D-Bus — **ne pas monter** |
| wayland-client | GPUI+Tauri | 0.31.15 | 0.31.15 | — | Wayland |
| wayland-protocols-wlr | GPUI+Tauri | 0.3.12 | 0.3.12 | — | layer-shell |
| wl-clipboard-rs | GPUI+Tauri | 0.9.5 | 0.9.5 | — | presse-papiers Wayland |
| x11rb | GPUI+Tauri | 0.14.0 | 0.14.0 | — | X11 |
| rustix | GPUI+Tauri | **1.1.5** | **1.1.6** | patch | syscalls |
| windows | GPUI+Tauri | 0.62.2 | 0.62.2 | — | Win32 |
| tungstenite | partagé | 0.30.0 | 0.30.0 | — | WebSocket local |
| tract-onnx | partagé (camera-effects) | 0.23.8 | 0.23.10 | patch | ONNX (épinglé `=0.23.8`) |
| transcribe-cpp | partagé (sion-asr) | 0.4.1 | 0.4.2 | patch | ASR (0.4.0 côté Tauri : **incohérent**) |
| earshot | partagé (sion-asr) | 1.2.2 | 1.2.2 | — | VAD |
| nnnoiseless | partagé (native-audio) | 0.5.2 | 0.5.2 | — | RNNoise |
| tauri | Tauri | 2.12.3 | **2.12.7** | patch | coquille |
| tauri-plugin-log | Tauri | 2.10.1 | 2.10.2 | patch | logs |
| tauri-plugin-notification | Tauri | 2.6.0 | 2.8.1 | mineur | notifications |
| tauri-plugin-updater | Tauri | 2.13.3 | 2.14.1 | mineur | MAJ |
| tauri-plugin-global-shortcut | Tauri | 2.4.1 | 2.4.1 | — | raccourcis |
| tauri-plugin-window-state | Tauri | 2.5.0 | 2.5.0 | — | géométrie |
| winit | Tauri | 0.30.13 | 0.30.13 | — | overlay curseurs |
| softbuffer | Tauri | 0.4.8 | 0.4.8 | — | blit overlay (vendorisé) |
| gtk | Tauri | 0.18.2 | 0.19.0 | 0.x cassant | GTK — **ne pas monter** (wry) |
| webkit2gtk | Tauri | 2.0.2 | 3.0.0 | MAJEUR | WebKit — **ne pas monter** (wry) |
| jpeg-rusturbo | Tauri | 0.9.2 | 0.9.2 | — | JPEG partage |
| dirs | Tauri | 7.0.0 | 7.0.0 | — | chemins |
| winreg | Tauri | 0.56.0 | 0.56.0 | — | registre Windows |
| rustls-platform-verifier | Tauri | 0.7.1 | 0.7.1 | — | TLS Android |
| jni | Tauri | 0.21.1 | 0.22.4 | 0.x cassant | JNI (alias `jni22` déjà présent) |
| matrix-sdk | Matrix | **0.19.1** | **0.19.1** | — | client |
| matrix-sdk-crypto | Matrix | **0.19.1** | **0.19.1** | — | E2EE |
| ruma | Matrix | 0.17.0 | 0.18.0 | 0.x cassant | types — **pinned par matrix-sdk** |
| vodozemac | Matrix | **0.11.1** | **0.11.2** | patch | olm — corrigeable |
| thiserror | Matrix | 2.0.21 | 2.0.21 | — | erreurs |
| getrandom | Matrix | 0.4.3 | 0.4.3 | — | aléa |

**Bilan** : 29 dépendances directes en retard sur 62 suivies. Sur ces 29, **huit sont des faux retards** à ne pas suivre (épinglés par un voisin, §3.2) ; les 21 autres sont de vraies montées, réparties entre les lots 1 à 6.

### 3.1 Déjà à jour — ne rien faire

`gpui` (0.2.2 est la dernière publication crates.io), `gpui-component-assets`, `markdown`, `rustybuzz`, `material-colors`, `chrono`, `directories`, `ab_glyph`, `tiny-skia`, `image`, `arboard`, `cpal`, `reqwest`, `wayland-*`, `wl-clipboard-rs`, `x11rb`, `windows`, `winit`, `softbuffer`, `jpeg-rusturbo`, `dirs`, `winreg`, `rustls-platform-verifier`, `tungstenite`, `earshot`, `nnnoiseless`, `matrix-sdk`, `matrix-sdk-crypto`, `thiserror`, `getrandom`, `tauri-plugin-global-shortcut`, `tauri-plugin-window-state`.

### 3.2 Les montées à ne pas faire (faux retards)

| Crate | Pourquoi s'abstenir |
|---|---|
| **glib 0.21 → 0.22** | `libwebrtc` (feature `glib-main-loop`) exige `glib 0.21.3` **dans toutes ses versions, y compris 0.4.2**. Monter la dépendance directe créerait deux glib et casserait le passage de `MainContext` au portail. |
| **zbus 5 → 6** | `ashpd 0.14` exige zbus 6 **et glib 0.22** ; `rfd`, `notify-rust 4.18`, `tauri-plugin-*` tirent zbus 5. Monter zbus dupliquerait toute la pile D-Bus. |
| **ashpd 0.13 → 0.14** | Même raison (zbus 6 + glib 0.22). |
| **gtk 0.18 → 0.19 / webkit2gtk 2 → 3** | `wry 0.57` (et donc `tauri-runtime-wry`) épingle GTK 0.18 / webkit2gtk 2.x. Montée impossible sans changer de wry. |
| **qrcode 0.14 → 0.15** | `matrix-sdk-qrcode 0.19.1` dépend de `qrcode 0.14.1`. Monter notre dépendance directe ferait cohabiter deux qrcode pour la même fonction (vérification d'appareil). |
| **ruma 0.17 → 0.18** | `matrix-sdk 0.19.1` et `matrix-sdk-crypto 0.19.1` exigent `ruma 0.17`. C'est l'amont qui décide. |
| **jni 0.21 → 0.22** | Déjà traité : `jni22` est un alias séparé pour `rustls-platform-verifier`. Monter `jni` casserait `libwebrtc`/Tauri qui restent en 0.21. |
| **chrono / rustybuzz** | « unmaintained » RUSTSEC, mais aucune vulnérabilité et aucune alternative compatible avec gpui 0.2.2 (`rustybuzz` est épinglé par le rendu de texte). À traiter lors de la migration gpui, pas avant. |

---

## 4. Sécurité : ce que dit RustSec sur nos verrous

### 4.1 Vulnérabilités corrigeables sans changer d'API

| Crate | Verrouillé | Avis | Corrigé en | Où |
|---|---|---|---|---|
| zip | 0.6.6 | RUSTSEC-2026-0367/0368/0369/0429/0545/0548 | ≥ 9.0.5 | sion-gpui |
| rustls | 0.23.45 | RUSTSEC-2026-0346/0347/0348/0349 | 0.23.46 | les deux |
| rustls-webpki | 0.103.15 | RUSTSEC-2026-0382 | 0.103.16 | les deux |
| webpki-roots / webpki-root-certs | 1.0.9 | RUSTSEC-2026-0381/0383 | 1.0.10 | les deux |
| vodozemac | 0.11.1 | RUSTSEC-2026-0445/0451/0510 | 0.11.2 | les deux |
| tokio | 1.53.2 | RUSTSEC-2026-0386 (`AsyncFd`, unsound) | 1.53.3 / 1.54.1 | les deux |
| url | 2.5.8 | RUSTSEC-2026-0592 | 2.5.9 | les deux |
| cookie | 0.18.2 | RUSTSEC-2026-0594 | 0.18.3 | les deux |
| rustix | 1.1.5 | RUSTSEC-2026-0486 (unsound) | 1.1.6 | les deux |
| ctutils | 0.4.3 | RUSTSEC-2026-0385 | 0.4.4 | sion-gpui |
| zip | 9.0.2 | RUSTSEC-2026-0548 | ≥ 9.0.5 | src-tauri |

### 4.2 Bloquées par l'amont (rien à faire côté Sion)

| Crate | Avis | Pourquoi c'est bloqué | Contournement possible |
|---|---|---|---|
| libsqlite3-sys 0.38.2 | RUSTSEC-2026-0459 (CVE SQLite 2026-119375) | `matrix-sdk-sqlite 0.19.1` épingle `rusqlite 0.40.2`, qui épingle `libsqlite3-sys 0.38` | Aucun sans patcher matrix-sdk. Surveiller une 0.19.2 / 0.20. |
| ruma-identifiers-validation 0.12.1 | RUSTSEC-2026-0588 (panique sur Content URI), RUSTSEC-2026-0589 (panique sur key ID) | `matrix-sdk 0.19.1` exige `ruma 0.17` (0.18 corrige) | Aucun. Risque réel : une salle ou un serveur malveillant peut faire paniquer le processus de sync. À signaler en amont. |
| glib 0.18.5 (via gtk 0.18) | RUSTSEC-2024-0429 (unsound `VariantStrIter`) | GTK 0.18 est imposé par wry | Aucun ; non atteignable par du code Sion (itérations de variantes non utilisées). |

### 4.3 Avis non exploitables dans notre usage

- **zip (les six)** : `sion-gpui` **écrit** des archives (export de diagnostic) et n'en **extrait jamais** d'un tiers. Les avis portent sur `ZipArchive::extract` / `ZipStreamReader` sur une archive hostile. Le risque pratique est nul ; la montée reste utile pour la propreté et pour la 9.0.5 (RUSTSEC-2026-0548, corrigée seulement en 9.0.5+ — `src-tauri` est en 9.0.2, donc **là** il y a un vrai décalage de correctif).
- **cookie** : « nonce répété dans un processus qui fork » — Sion ne fork pas.
- **ctutils** : dépendance cryptographique transitive (aws-lc-rs) ; correction sans impact API.

### 4.4 Maintenance abandonnée (16 avis, aucun correctif)

`chrono`, `rustybuzz` (0.14.1 et 0.20.1), `ttf-parser` (0.20/0.21/0.25), `anymap2`, `async-std`, `derivative`, `instant`, `paste`, `pin-utils`, `proc-macro-error(2)`, `rustls-pemfile`, `unsafe-libyaml`, `zbus_names`, `zvariant`, `zvariant_derive`.

Aucun n'est une vulnérabilité. Trois méritent une décision à la marge :
- **rustybuzz / ttf-parser** : utilisés par notre rendu de texte (5 occurrences). Le remplacement (`swash`, `cosmic-text`) n'a de sens qu'avec la migration gpui.
- **zbus_names / zvariant** : marqués abandonnés **dans la branche 5.x**, mais zbus 6 est maintenu — nouvelle raison de ne pas se précipiter sur zbus 6 sans ashpd (cf. §3.2).
- **chrono** : 89 usages, majoritairement `Utc::now().timestamp_millis()` ; remplaçable par `std::time::SystemTime` sans dépendance. À faire lors d'un passage cosmétique, pas en lot de sécurité.

---

## 5. Les gros morceaux

### 5.1 LiveKit 0.9.5 → 0.12.0 (+ libwebrtc 0.3.52 → 0.4.2, webrtc-sys 0.3.49 → 0.3.55)

C'est le lot le plus lourd et le seul qui cumule sécurité, fuites et corrections de crashes.

#### Ce que corrige chaque version (notes de release vérifiées)

| Version | Correctifs qui nous concernent |
|---|---|
| **0.9.6** (20/10) | Fuite de destination des data streams (contenu envoyé à toute la salle au lieu des destinataires) — non utilisé par Sion ; **identifiants audio par index** (`PlatformAudio`) ; **préfixe `LK_` sur tous les symboles ffmpeg de `libwebrtc.a`** (fin du conflit qui nous a obligés à isoler `sion-video`) ; `zip` porté à 9.0.4 pour raison de sécurité |
| **0.9.7** (23/10) | **Fuite des tampons de paramètres VAAPI** (notre rétroportage) ; plus de double erreur NVIDIA/Jetson dans `SimulcastEncoderAdapter` ; **rafraîchissement des ancres TLS de `libwebrtc`** (retrait des intermédiaires eMudhra compromis le 20/10) |
| **0.10.0** (28/10) | `InputEvent`/`OutputEvent` `#[non_exhaustive]` ; découpage des options de data stream (*non utilisés par Sion*) ; **libération des pistes locales quand le serveur termine la salle** ; `RtpSender::track()` rend `None` au lieu de déréférencer |
| **0.10.1** (04/11) | Vidéo préencodée sans encodeur local ; métadonnées d'images conservées ; **politique de reconnexion alignée sur livekit-client** ; panique sur transcription à track SID invalide |
| **0.11.0** (13/11) | **Fuites de participants et de pistes à la fermeture de salle** (y compris pistes chiffrées, fermeture annulée, mises à jour concurrentes) ; bornage de `key_ring_size` ; sévérité réelle des logs libwebrtc ; `Reconnecting` émis avant les `ParticipantDisconnected` |
| **0.12.0** (18/11) | Rupture protocole/semconv (types générés) ; `RoomOptions::publish_tracks` ; `SignalClient::connect(InitialPublish)` ; **annulation et jointure des négociations de publication à la fermeture** (les tâches ne retiennent plus fabriques, threads média et encodeurs) ; correctif d'abort Windows sur exception C++ |

#### Ruptures d'API : ce qui nous touche réellement (vérifié dans le code)

| Changement | Impact Sion | Vérification |
|---|---|---|
| `InputEvent`/`OutputEvent` non exhaustifs (0.10) | **Nul** | Les `InputEvent` de `sion-gpui/src/ui/*.rs` sont ceux de **gpui**, pas de LiveKit. Aucun data stream LiveKit dans le code. |
| Options de data stream découpées (0.10) | **Nul** | Aucun `send_file` / `stream_text` / `send_bytes`. |
| `TransportError::ResponseTooLarge` (0.11) | **Nul** | Nous ne matchons pas `TransportError` de façon exhaustive. |
| Protocole/semconv 0.12 | **Faible** | Nous n'utilisons aucun type `proto` en littéral de structure ; `livekit::prelude::*` couvre `DisconnectReason`, `RoomEvent`, `TrackSource`, `TrackKind`, `VideoQuality`, tous présents. |
| `RoomOptions` gagne des champs (`publish_tracks`) | **Nul** | Aucune construction en littéral : `RoomOptions::default()` + affectations. |
| `TrackPublishOptions` gagne des champs | **Nul** | Les six constructions utilisent `..Default::default()` (`sion-gpui/src/voice.rs:6471`, `src-tauri/src/voice_engine.rs:2030/2408`, `screenshare_options.rs:22/37/83`). |
| `KeyProvider::set_shared_key` rend `bool` (0.12) | **Nul** | Appelé comme instruction ; valeur ignorée. `KeyProvider::new/set_key/ratchet_key/get_key/set_sif_trailer` inchangés. |
| `VideoEncoderBackend` | **Nul** | Toujours réexporté (`livekit::options`), `VideoCodec` inchangé. |
| `E2eeOptions`, `EncryptionType`, `PlatformAudio` (`PlayoutDeviceId(String)`) | **Nul** | Signatures identiques entre 0.9.5 et 0.12.0 (comparées fichier à fichier). |
| `enable_zero_playout_delay` avant création des pistes (0.12) | **À vérifier** | Si Sion l'appelle après `LocalVideoTrack::new`, l'ordre devra changer. Recherche : non appelé actuellement. |

**Conclusion** : la compilation devrait passer avec peu de retouches. Le vrai coût est **C++**, pas Rust : `webrtc-sys` change **42 fichiers** entre 0.3.49 et 0.3.55 (dont `audio_device_controller.cpp`, `peer_connection_factory.cpp`, `video_encoder_factory.cpp`, les encodeurs NVIDIA/Jetson) et `libwebrtc` en change 11 entre 0.3.52 et 0.4.2 ; nos patches touchent précisément ces fichiers.

#### Le patch transceiver reste nécessaire

Vérifié dans les sources de `livekit 0.12.0` : `unpublish_track` fait toujours

```rust
let sender = track.transceiver().unwrap().sender();
self.inner.rtc_engine.remove_track(sender)
...
track.set_transceiver(None);
```

sans jamais appeler `transceiver.stop()`. `LocalVideoTrack::transceiver()` est toujours `pub(crate)`. Deux PR amont traitent le sujet, **toutes deux ouvertes** :

- **#1692** « fix(livekit): stop the transceiver when a track is unpublished » — ouverte le 17/11, mise à jour le 23/11, 4 commits, non fusionnée. C'est **notre** correctif.
- **#1381** « fix: release RTP transceiver and FFI handle resources when unpublishing a track » — ouverte, couvre la même fuite côté FFI plus la table `local_publication_lookup`.

Tant que l'une des deux n'est pas fusionnée, le vendor `sion-gpui/vendor/livekit` reste. Le report sur 0.12.0 est mécanique (le corps de `unpublish_track` n'a pas changé).

#### Les patches webrtc-sys qui sautent

- **Fuite VAAPI par image** : `release_frame_param_bufs` est **présent dans 0.3.55** (vérifié : 4 occurrences, `MAX_FRAME_PARAM_BUFS`, `track_frame_param_buf()`). Notre rétroportage du 24/11 doit être **supprimé au rebase**, sinon doublon.
- **Identifiants de périphérique par index** : l'amont 0.3.55 fait `rust::String("index:" + std::to_string(index))` quand le GUID est vide — exactement notre besoin, avec un préfixe différent (`index:` vs `sion-adm-index:`). Après bascule, **vérifier qu'aucune sélection de périphérique persistée** n'utilise l'ancien préfixe (recherche `sion-adm-index` : aucune occurrence dans le code, donc risque limité aux valeurs stockées côté configuration).

#### Ce qui reste à porter sur 0.3.55 / 0.4.2 (vérifié absent de l'amont)

| Patch | Fichiers | Toujours absent en 0.3.55/0.4.2 |
|---|---|---|
| Extension `sion-audio` (APM, mixeur de sons, diagnostic) | `include/livekit/sion_audio.h`, `src/sion_audio.{rs,cpp}`, `src/peer_connection_factory.cpp`, `Cargo.toml` (feature) | Oui |
| Recalage ADM après `Terminate()` | `src/adm_proxy.{cpp,h}`, `ReinitPlatformAdmIfTerminated` | Oui (0 occurrence) |
| Portage NVIDIA Windows + NVDEC sous try/catch | `build.rs`, `src/nvidia/*`, `nvcuvid_windows.cpp` | Oui (aucun `LoadLibraryA` dans l'amont) |
| `CUDA_HOME` en `rerun-if-env-changed` | `build.rs` | Oui |
| Correctif SPS `bit_left == 32` + `packed_header_is_valid` + sonde `sion_vaapi_h264_probe` | `vaapi_h264_encoder_wrapper.{cpp,h}` | Oui (0 occurrence) |
| `UniqueVideoFormats` (dédoublonnage des codecs) | `video_{en,de}coder_factory.cpp`, `unique_video_formats.h`, test | Oui |
| Politique ICE « route par défaut » | `sion_network.{cpp,rs}`, `peer_connection_factory.cpp` | Oui |
| Gain de lecture par piste (`set_volume`) | `webrtc-sys/src/audio_track.{cpp,h,rs}`, `libwebrtc/src/{audio_track,native/audio_track}.rs` | Oui |
| `parse_stats` sans `unwrap()` + virgule décimale | `libwebrtc/src/native/{rtp_receiver,rtp_sender,peer_connection}.rs` | **Oui — l'amont 0.4.2 fait toujours `.unwrap()`** |
| Normalisation SDP Opus (`sprop-stereo`/`stereo`) | `libwebrtc/src/native/opus_sdp.rs`, `peer_connection.rs` | Oui (module absent) |
| Normalisation SDP vidéo (`x-google-start-bitrate`) | `libwebrtc/src/native/video_sdp.rs`, `session_description.rs` | Oui (module absent) |
| Contexte GLib privé du captureur | `libwebrtc/src/native/desktop_capturer.rs` | Oui (l'amont utilise `MainLoop::new(None, false)`, contexte global) |

**Conséquence pratique** : le lot LiveKit n'est pas « changer trois numéros ». C'est **un rebase de 31 fichiers sur 53 fichiers de delta amont** (webrtc-sys 42, libwebrtc 11), avec deux patches à retirer et seize à reporter. Prévoir une branche dédiée et une validation matérielle (AMD VAAPI, NVIDIA, Wayland, Windows).

#### Détail à ne pas oublier

- `webrtc-sys-build` doit passer de **0.3.19 à 0.3.21** (build-dependency de `src-tauri/Cargo.toml`).
- L'artefact `libwebrtc.a` précompilé change : `build-scripts/gpui-environment.sh` cherche `linux-x64-release-webrtc-89d790b`, hash propre à 0.3.49. Avec 0.4.2 le hash diffère → le script ne trouvera rien, refera un téléchargement (comportement correct), mais **il ne faut pas forcer `LK_CUSTOM_WEBRTC` vers l'ancien artefact** : l'ABI de `libwebrtc.a` n'est pas compatible entre 0.3.x et 0.4.x.
- Android : `libwebrtc.jar` est copié par `webrtc-sys/build.rs` ; le JAR doit venir du même artefact que le `.a`.
- Le préfixe `LK_` des symboles ffmpeg (0.9.6) ouvre une possibilité : relier `ffmpeg-next` **dans** le processus GPUI et supprimer la sonde `video-integration-probe`. **Ne pas le faire dans ce lot** : l'isolation `sion-video` protège aussi des crashes du décodeur. À noter comme simplification future.

### 5.2 Matrix : déjà à la dernière version

`matrix-sdk 0.19.1` et `matrix-sdk-crypto 0.19.1` sont **les dernières publications crates.io** (tag `matrix-sdk-0.19.1`, 18/09/2026). Le dépôt `matrix-org/matrix-rust-sdk` n'a pas de release plus récente. Il n'y a donc **rien à monter** : l'impression de retard vient probablement de `ruma` (0.17 chez nous, 0.18 publié) — mais c'est `matrix-sdk` qui l'épingle, pas nous.

Ce qui reste actionnable :

1. **vodozemac 0.11.1 → 0.11.2** : `matrix-sdk-crypto 0.19.1` exige `vodozemac ^0.11.0`, donc un simple `cargo update -p vodozemac` suffit. Corrige trois avis (zéroïsation, panique Base64).
2. **ruma-identifiers-validation** : bloqué (§4.2). C'est le seul point où « matrix n'est pas à jour » a un fond de vérité — mais la correction dépend d'une 0.20 de matrix-sdk. À ouvrir en amont si le risque de panique distante est jugé inacceptable.
3. **rusqlite/libsqlite3-sys** : bloqué par `matrix-sdk-sqlite`.

Aucune rupture d'API à prévoir : `sion-matrix` n'utilise que `Client`, `SyncService`, `Room`, `olm` machine, `CollectStrategy` (réexport de `matrix-sdk-crypto`). Les épingles `=0.19.1` peuvent rester ; elles protègent d'un 0.20 cassant.

### 5.3 gpui / gpui-component : le faux retard

**gpui** : `0.2.2` est la dernière version publiée sur crates.io, et `zed-industries/zed` déclare toujours `version = "0.2.2"` dans `crates/gpui/Cargo.toml`. Il n'y a **pas** de gpui plus récent à consommer. L'amont vit dans le dépôt zed, mais **rien n'est publié** : recommander un pin git reviendrait à suivre un dépôt qui casse son API en continu, sans version de référence. À éviter tant que zed ne publie pas.

**gpui-component** : 0.5.1 → 0.11.0 en apparence, mais :

| Version | Dépendance de base |
|---|---|
| 0.5.1 | `gpui ^0.2.2` (crates.io) |
| **0.6.0** | `gpui-pre ^0.3.1` + `gpui-base`, `gpui-kit-assets`, `gpui-pre-macros`, `gpui-pre-sum-tree` |
| 0.11.0 | `gpui-pre =0.3.14` (exact) |

`gpui-pre` est un **instantané de zed** (`description: "gpui-pre snapshot of zed@f126950"`), publié **toutes les semaines** (0.3.9 → 0.3.14 entre le 12/10 et le 23/11), avec une version épinglée en `=`. Sa `[lib] name = "gpui"` permet de renommer la dépendance, mais l'API est celle de zed main, pas celle de gpui 0.2.2.

Autrement dit : **0.6+ n'est pas une mise à jour de gpui-component, c'est un changement de framework**. Conséquences concrètes :

- nos 12 correctifs gpui (atlas, `reuse_image`, clipboard, séries Wayland, `ExternalPaths::new`, taffy, `SION_GPU_VALIDATION`, trace de frame) devraient être **re-portés** sur une base dont l'API a bougé ;
- nos 2 correctifs gpui-component (clic sur lien, modale) devraient être **réécrits** : `src/text/inline.rs` et `src/text/text_view.rs` **n'existent plus** en 0.11.0 (le sous-système texte est découpé en `mod.rs`, `style.rs`, `window_selection.rs`, `compat.rs`). Le bug de clic à travers une modale doit être **re-testé** avant de savoir s'il faut le re-corriger ;
- `gpui-component-assets` devrait suivre (0.11.0), tout comme les polices/icônes ;
- la CI `build-scripts/check-gpui-*.py` (une cinquantaine de scripts) devrait être revalidée, car beaucoup s'appuient sur les points d'entrée patchés.

**Recommandation** : ne pas traiter cela comme une montée de dépendance. Deux options assumées :
1. **Rester sur gpui 0.2.2 + gpui-component 0.5.1** en documentant que la ligne 0.5 est terminale (aucune 0.5.2 ne viendra) ; c'est l'option la moins risquée à court terme, et elle n'expose à aucune vulnérabilité connue.
2. **Projet de migration** vers `gpui-pre`, avec un lot dédié, une branche longue et une reprise de tous les patches. À décider sur des critères produit (nouvelles fonctionnalités de widgets), pas sur un critère « version ».

Dans les deux cas, **mettre à jour `sion-gpui/vendor/gpui/SION-PATCHES.md`** : il annonce « seulement trois fichiers amont diffèrent », alors que **douze** diffèrent (`interactive.rs`, `taffy.rs`, `platform.rs`, `window.rs`, `platform/blade/{blade_atlas,blade_context}.rs`, `platform/linux/{platform.rs,wayland/{client,clipboard,serial}.rs,x11/clipboard.rs}`, `platform/windows/clipboard.rs`).

### 5.4 Tauri 2.12.3 → 2.12.7, runtime-wry 2.12.1 → 2.12.5, wry 0.57.0 → 0.57.3 (facultatif)

Montée en `patch`/`mineur`, sans rupture d'API applicative connue. Intérêt :

- **2.12.4** : panique des gestionnaires IPC/asset sur URI à chemin vide.
- **2.12.5/2.12.6** : correctifs Linux du redimensionnement sans décorations (crash quand chaque événement tactile près du bord démarrait un nouveau glisser), deadlock d'émission d'événement depuis un thread non principal.
- **2.12.7** : alignement des dépendances internes.

Le point important est **`tauri-runtime-wry 2.12.5`** : `resizable_window` y utilise

```rust
let window = webview.toplevel()?.downcast::<gtk::Window>().ok()?;
```

c'est-à-dire exactement notre correctif (`ancestor(gtk::Window::static_type())`), avec en plus `ok()?` au lieu d'`unwrap()`. **Notre patch `undecorated_resizing.rs` devient inutile.** En revanche le second morceau du fork — la création du `GtkOverlay` dans `src/lib.rs` (12 lignes) pour la surface vidéo native — reste nécessaire.

Contraintes de version : `tauri 2.12.7` demande `tauri-runtime-wry ~2.12.5` (uniquement 2.12.5.x). Notre vendor **2.12.1 ne satisfait donc plus l'exigence** et doit être rebasé en **2.12.5** — sinon `[patch.crates-io]` est ignoré et Cargo échoue. En revanche `tauri-runtime-wry 2.12.5` demande `wry 0.57.0` (compatible `^0.57.0`) : **garder le vendor wry en 0.57.0 est acceptable** ; passer à 0.57.3 est optionnel et n'apporte que les correctifs de la ligne (aucun ne concerne notre patch pression mémoire, toujours absent).

### 5.5 Petites dépendances

| Crate | Montée | Effort | Commentaire |
|---|---|---|---|
| ffmpeg-next | 9.0.0 → 9.1.0 | faible | Ajouts (`Packet::extradata`, `set_quality`, `spherical`, `stereo3d`), `data()` passe à `&'a [u8]` (compatible appelant). Épinglé `=9.0.0` dans **deux** manifestes (`sion-gpui`, `sion-video`) : garder les deux alignés. Le changelog amont n'est pas tenu à jour, le diff des crates 9.0.0/9.1.0 a servi de source. |
| tract-onnx | 0.23.8 → 0.23.10 | faible | Deux patchs (0.23.9, 0.23.10) : gains mémoire et noyaux CPU, pas de rupture annoncée dans la ligne 0.23. Épinglé `=0.23.8` dans `camera-effects`. |
| transcribe-cpp | 0.4.0 (Tauri) / 0.4.1 (GPUI) → **0.4.2** | faible | **Incohérence à corriger** : les deux manifestes devraient pointer la même version. |
| scraper | 0.27 → 0.29 | moyen | Rupture 0.x (API `Html`/`Selector`). Deux sites d'usage (extraction de liens/aperçus). |
| rfd | 0.17 → 0.18 | moyen | Rupture 0.x ; utilisé par GPUI et `sion-inference`. À faire avec le lot Tauri (même écosystème GTK/portail). |
| libloading | 0.8 → 0.9 | faible | Utilisé par `video_loader.rs` (chargement de `sion-video`) et les tests. Rupture 0.x mineure (types d'erreur). |
| svgtypes | 0.15.3 → 0.16.2 | faible | Un seul usage. |
| keyring | 3.6.3 → 4.2.0 | moyen | GPUI seulement (Tauri utilise `keyring-core 1`, paquet différent). Rupture majeure : vérifier le backend `linux-native-sync-persistent` et la migration des entrées existantes. |
| tauri-plugin-notification | 2.6.0 → 2.8.1 | faible | Vérifier le type transmis à `onAction` (déjà signalé dans l'audit d'octobre). |
| tauri-plugin-updater | 2.13.3 → 2.14.1 | faible | Vérification de signature renforcée. |
| tauri-plugin-log | 2.10.1 → 2.10.2 | trivial | |

---

## 6. Crates vendorisés, patch par patch

Rappel : `src-tauri/vendor/{webrtc-sys,libwebrtc,notify-rust,tauri-runtime-wry,wry}`, `src-tauri/vendor-softbuffer`, `sion-gpui/vendor/{gpui,gpui-component,livekit,xattr}`. Les patches `webrtc-sys`/`libwebrtc` sont **partagés** GPUI + Tauri (même chemin dans les deux manifestes).

### 6.1 `livekit` 0.9.5 (GPUI uniquement)

| Patch | Fichier | En amont 0.12.0 ? | Verdict |
|---|---|---|---|
| Arrêt du transceiver dans `unpublish_track` | `src/room/participant/local_participant.rs` | **Non** (vérifié) | **Conservé**, à reporter. PR #1692 ouverte, #1381 ouverte. |

Note : `src-tauri/Cargo.toml` ne patche **pas** `livekit` — le client Tauri garde donc la fuite. Si Tauri doit rester compilable et utilisable, ajouter le vendor dans le lot 4 (même chemin, aucune divergence de code).

### 6.2 `libwebrtc` 0.3.52

| Patch | Fichiers | En amont 0.4.2 ? | Verdict |
|---|---|---|---|
| `RtcAudioTrack::set_volume` (gain du son de partage) | `src/audio_track.rs`, `src/native/audio_track.rs`, `src/lib.rs`, `src/native/mod.rs` | Non | Conservé |
| Contexte `MainContext` privé pour le portail Wayland | `src/native/desktop_capturer.rs` | Non (`MainLoop::new(None, false)` = contexte global) | Conservé ; le contournement applicatif `sion-gpui/src/portal_glib.rs` reste indispensable |
| Normalisation Opus (`stereo`/`sprop-stereo` par BUNDLE) | `src/native/opus_sdp.rs`, `src/native/peer_connection.rs` | Non (module absent) | Conservé |
| Normalisation vidéo (`x-google-start-bitrate`) | `src/native/video_sdp.rs`, `src/native/session_description.rs` | Non (module absent) | Conservé |
| `parse_stats` sans `unwrap()` + réparation virgule décimale | `src/native/{rtp_receiver,rtp_sender,peer_connection}.rs` | **Non** — l'amont 0.4.2 fait toujours `.unwrap()` | Conservé (panique en plein appel sinon) |

### 6.3 `webrtc-sys` 0.3.49

31 fichiers modifiés (dont 11 nouveaux). Détail par patch :

| Patch | En amont 0.3.55 ? | Verdict |
|---|---|---|
| Extension `sion-audio` (APM logiciel, mixeur sonboard, diagnostic, tests hors ligne) | Non | **Conservé** — c'est la pièce la plus lourde à reporter (`sion_audio.cpp` ~ gros fichier C++ + pont cxx) |
| `ReinitPlatformAdmIfTerminated` dans `adm_proxy` | Non | **Conservé** — sans lui, « -1 recording devices » après recréation de fabrique |
| Portage NVIDIA Windows (build.rs + `LoadLibraryA` + `nvcuvid_windows.cpp`) | Non | **Conservé** |
| `CUDA_HOME` en `rerun-if-env-changed` | Non | **Conservé** |
| Correctif SPS `bit_left == 32`, `packed_header_is_valid`, `sion_vaapi_h264_probe` | Non | **Conservé** — c'est le correctif de l'abort Mesa/radeonsi |
| `UniqueVideoFormats` (dédoublonnage codecs) | Non | **Conservé** — 1 045 avertissements en moins ; candidat à une PR amont |
| Politique ICE interface par défaut (`SionNetworkManager`) | Non | **Conservé** — dépend de l'API `BasicNetworkManager`, à revalider à chaque montée |
| `AudioSourceInterface::SetVolume` exposé | Non | **Conservé** (avec le patch libwebrtc correspondant) |
| Identifiants de périphérique par index | **Oui**, avec le préfixe `index:` | **Supprimable** après 0.3.55 — vérifier les valeurs persistées |
| Rétroportage `release_frame_param_bufs` (fuite VAAPI) | **Oui** | **Supprimable** après 0.3.55 |
| Journalisation du captureur d'écran (`allow_pipewire`/`allow_x11`) | Non | Conservé (diagnostic) ou supprimable si on accepte de perdre ces logs |

### 6.4 `gpui` 0.2.2

Douze fichiers modifiés (le `SION-PATCHES.md` n'en documente que trois — **à corriger**) :

| Fichier | Patch | Sort |
|---|---|---|
| `src/platform.rs` | `PlatformAtlas::update`, compteurs de backpressure | Conservé |
| `src/window.rs` | `reuse_image`, trace de frame (`SION_GPUI_FRAME_TRACE`) | Conservé |
| `src/platform/blade/blade_atlas.rs` | écrasement de tuile BGRA, transferts en attente annulés | Conservé |
| `src/platform/blade/blade_context.rs` | `SION_GPU_VALIDATION` (marqueurs de crash AMD) | Conservé |
| `src/platform/linux/platform.rs` | `SION_GPUI_TEST_OPEN_URL_LOG` (test de clic sur lien) | Conservé |
| `src/platform/linux/wayland/serial.rs` | `SerialTracker::latest()` (série pour `set_selection`) | Conservé |
| `src/platform/linux/wayland/client.rs` | série du presse-papiers | Conservé |
| `src/platform/linux/{wayland,x11}/clipboard.rs` | préservation de la liste de fichiers | Conservé |
| `src/platform/windows/clipboard.rs` | métadonnée `sion_local_files` | Conservé |
| `src/interactive.rs` | `ExternalPaths::new` | Conservé (utilisé par les tests) |
| `src/taffy.rs` | annotations `f32` (inférence rustc) | Conservé (sinon ne compile plus) |

Aucun n'est corrigé en amont (gpui 0.2.2 est la dernière version). **Pas de PR amont à ouvrir** : zed ne publie pas.

### 6.5 `gpui-component` 0.5.1

| Patch | Fichier | En amont 0.11.0 ? | Verdict |
|---|---|---|---|
| Lien ouvert seulement sur un vrai clic (MouseDown + MouseUp sur le même lien, hitbox consultée) | `src/text/inline.rs` | **Fichier supprimé** en 0.11.0 (sous-système texte réécrit) | À re-tester puis re-corriger si le bug subsiste |
| Début de sélection et clic à travers une modale | `src/text/text_view.rs` | **Fichier supprimé** | Idem |

Aucune trace d'un correctif amont équivalent dans les notes ; l'absence des fichiers rend la comparaison impossible sans migration.

### 6.6 `xattr` 0.2.3

`ENODATA` au lieu de `ENOATTR` sous Linux. 0.2.3 est la **dernière** de la ligne 0.2 (0.2.0 → 0.2.3), l'amont n'a jamais publié de correctif ; `xattr 1.6.1` coexiste dans le verrou pour d'autres consommateurs. **Conservé** tant que gpui 0.2.2 tire `xattr 0.2`.

### 6.7 `notify-rust` 4.18.2

`block_on_detached` sur un thread std pour éviter « Cannot start a runtime from within a runtime ». **Non corrigé en 4.19.0** : le code amont appelle toujours `zbus::block_on` directement (`src/xdg/mod.rs`, lignes 118/140/415/447). De plus 4.19.0 passe à **zbus 6**, ce qui dupliquerait la pile D-Bus. **Conservé**, rester en 4.18.2 jusqu'à ce que `rfd`/`ashpd` cessent de tirer zbus 5 et que l'amont change de stratégie.

### 6.8 `tauri-runtime-wry` 2.12.1

| Patch | Fichier | En amont 2.12.5 ? | Verdict |
|---|---|---|---|
| Recherche du `GtkWindow` ancêtre | `src/undecorated_resizing.rs` | **Oui** (`webview.toplevel()?`) | **Supprimable** |
| `GtkOverlay` créé avant `build_gtk` (surface vidéo native) | `src/lib.rs` (12 lignes) | Non (spécifique Sion) | Conservé, rebase trivial |

### 6.9 `wry` 0.57.0

`MemoryPressureSettings` sur le `WebKitWebContext` (limite = RAM bornée 3–16 Go, seuil de mise à mort explicite, `SION_WEBKIT_MEMORY_LIMIT_MB`). **Absent de 0.57.3** (aucune API de pression mémoire). **Conservé**, à rebaser sur 0.57.3.

### 6.10 `softbuffer` 0.4.8

`Argb8888` au lieu de `Xrgb8888` en backend Wayland (sinon rectangle noir opaque). 0.4.8 est la **dernière** version ; correctif non amonté. **Conservé**.

---

## 7. Plan par lots

### Lot 1 — Correctifs de sécurité compatibles (locks seulement)

**But** : éliminer 16 avis RUSTSEC sans toucher une ligne de code (21 avec le lot 2, `zip 0.6.6` compris).

**Fichiers** : `sion-gpui/Cargo.lock`, `src-tauri/Cargo.lock` uniquement.

**Commandes** (à exécuter par l'utilisateur, pas par cet audit) :

```sh
# dans sion-gpui/
cargo update -p tokio --precise 1.54.1
cargo update -p rustls --precise 0.23.46
cargo update -p rustls-webpki --precise 0.103.16
cargo update -p webpki-roots --precise 1.0.10
cargo update -p webpki-root-certs --precise 1.0.10
cargo update -p url --precise 2.5.9
cargo update -p cookie --precise 0.18.3
cargo update -p rustix --precise 1.1.6
cargo update -p vodozemac --precise 0.11.2
cargo update -p ctutils --precise 0.4.4
# dans src-tauri/ : les mêmes + zip
cargo update -p zip --precise 9.8.2
```

**Risque** : très faible. `tokio 1.54.1` intègre le correctif de sûreté publié en 1.53.3, `rustls 0.23.46` reste dans la même ligne. Le seul point d'attention est `webpki-roots 1.0.10` : vérifier que `reqwest` et `livekit` (feature `rustls-tls-webpki-roots`) acceptent la montée sans dupliquer.

**Critères d'acceptation** :
- `cargo check` des deux workspaces ;
- `cargo test -p sion-matrix` (E2EE : vodozemac est sur le chemin olm) ;
- connexion à un espace, envoi/réception d'un message chiffré, **vérification d'appareil par QR** (vodozemac + qrcode) ;
- appel vocal court (rustls/tokio) ;
- `cargo audit` (une fois installé) : plus aucun avis « vulnerability » sur ces crates.

**Impact Tauri** : oui, les deux verrous. Vérifier aussi `cargo check` dans `src-tauri/` (le Tauri embarque la même pile TLS).

---

### Lot 2 — `zip` 0.6.6 → 9.x (GPUI)

**But** : supprimer 6 avis, dont **aucun** n'est corrigé dans la ligne 0.6 (il faut 9.0.0, et 9.0.5 pour le dernier).

**Fichiers** : `sion-gpui/Cargo.toml` (ligne 58), `sion-gpui/src/diagnostic.rs` (2 sites : `ZipWriter::new` + `FileOptions`, et le test `ZipArchive::new`).

**Changements d'API** : `zip::write::FileOptions` devient `zip::write::SimpleFileOptions` ; les features passent de `deflate` à `deflate-flate2` (ou `deflate-flate2-zlib-rs` comme côté Tauri). `unix_permissions` et `large_file` existent toujours.

**Risque** : faible, mais l'archive produite doit rester lisible par l'outil de dépouillement.

**Critères d'acceptation** :
- test unitaire d'export (`diagnostic.rs`) ;
- `build-scripts/check-gpui-*` inchangés ;
- ouvrir l'archive produite avec `unzip -t` et vérifier les permissions 0600.

**Impact Tauri** : aucun (Tauri est déjà en zip 9).

---

### Lot 3 — Tauri 2.12.7 + `tauri-runtime-wry` 2.12.5 (wry 0.57.3 facultatif)

**But** : correctifs Linux, et suppression d'un patch vendorisé.

**Fichiers** :
- `src-tauri/Cargo.toml` (tauri, plugins notification/updater/log) ;
- `src-tauri/vendor/tauri-runtime-wry/` : rebase sur 2.12.5, **supprimer** le correctif `undecorated_resizing.rs`, **conserver** le `GtkOverlay` de `src/lib.rs`, mettre à jour `SION_PATCH.md` ;
- `src-tauri/vendor/wry/` : **rebase facultatif** sur 0.57.3 (0.57.0 satisfait déjà l'exigence de `tauri-runtime-wry 2.12.5`) ; si rebase, reporter `MemoryPressureSettings` dans `src/webkitgtk/web_context.rs` ;
- `package.json` / lock JS si les plugins ont une partie JS (notification, updater).

**Risque** : moyen. Le point délicat est le rebase de `tauri-runtime-wry` (le `GtkOverlay` est créé dans le fork, donc toute restructuration de `build_gtk` casse) ; le rebase de wry, s'il est fait, doit retrouver l'emplacement de `WebContextImpl::new` dans `web_context.rs`.

**Critères d'acceptation** :
- `cargo build` du workspace `src-tauri` ;
- lancement de l'app Tauri : redimensionnement d'une fenêtre sans décorations **par les quatre bords** (le patch supprimé doit être couvert par l'amont) ;
- partage d'écran natif (surface vidéo dans le `GtkOverlay`) ;
- notification système qui s'affiche (le correctif notify-rust reste en place) ;
- surcharge mémoire WebKit : `grep -c NotoColorEmoji /proc/<pid WebKitWebProcess>/maps` stable sur une heure ;
- mise à jour automatique (updater) sur une build signée.

**Impact Tauri** : c'est le lot Tauri. GPUI n'est pas touché, sauf si `rfd` est monté en même temps (le reporter au lot 5).

---

### Lot 4 — LiveKit 0.12.0 + libwebrtc 0.4.2 + webrtc-sys 0.3.55

**But** : la seule montée qui règle à la fois les fuites VAAPI/transceiver/pistes, l'abort SPS, et les ancres TLS compromises.

**Fichiers** :
- `sion-gpui/Cargo.toml` : `livekit = "0.12.0"`, `webrtc-sys = "=0.3.55"` ;
- `src-tauri/Cargo.toml` : mêmes versions + `webrtc-sys-build = "0.3.21"` + ajouter le `[patch.crates-io] livekit` (parité avec GPUI) ;
- `src-tauri/vendor/libwebrtc/` : rebase 0.3.52 → 0.4.2, reporter les 5 patches (§6.2) ;
- `src-tauri/vendor/webrtc-sys/` : rebase 0.3.49 → 0.3.55, **retirer** le rétroportage VAAPI et les identifiants `sion-adm-index:`, reporter les 10 autres (§6.3) ;
- `sion-gpui/vendor/livekit/` : rebase 0.9.5 → 0.12.0, reporter l'arrêt du transceiver ;
- `build-scripts/gpui-environment.sh` : le hash `89d790b` de l'artefact doit changer (ou la recherche doit être élargie) ;
- code applicatif à vérifier : `sion-gpui/src/{voice.rs,camera.rs,call_witness.rs,webrtc_log.rs,ui/navigation.rs}`, `src-tauri/src/{voice_engine.rs,voice_native.rs,camera_capture.rs,screenshare_options.rs,native_video_surface.rs,lecteur_video.rs,native_audio_tests.rs,android_natif.rs}`.

**Risque** : **élevé**. C'est un rebase de patchs C++ sur 53 fichiers de delta, avec des zones sensibles (APM, ADM, VAAPI, NVIDIA, réseau ICE).

**Découpage conseillé** (4 étapes vérifiables séparément) :
1. `webrtc-sys` 0.3.55 + `libwebrtc` 0.4.2 **sans** livekit (les deux manifestes), patches reportés, build Linux AMD + NVIDIA ;
2. `livekit` 0.12.0 GPUI (patch transceiver reporté), app GPUI seulement ;
3. `livekit` 0.12.0 Tauri (ajout du patch), app Tauri ;
4. nettoyage : suppression des deux patches devenus inutiles, mise à jour des `SION_PATCH.md`.

**Critères d'acceptation** (scénarios réels, pas seulement la compilation) :
- **vocal** : rejoindre un salon, parler 10 min, mute/unmute, changement de périphérique d'entrée/sortie, reconnexion après coupure réseau ;
- **partage d'écran** : 3 partages successifs H.264 VAAPI → compter les threads `VideoEncoderQueue` (doit rester à 1), la VRAM (pas de +342 Mo) et les contextes Mesa ; idem 3 partages VP9 logiciel ;
- **partage Wayland** : le sélecteur XDG s'ouvre, l'image arrive (le contexte GLib privé + `portal_glib.rs` sont sur ce chemin) ;
- **caméra** : publication caméra + partage simultanés, changements de résolution ;
- **partage reçu** : décodage VAAPI/NVDEC, pas d'abort sur la première image (le correctif SPS est en jeu) ;
- **E2EE** : appel chiffré, rotation de clé, `KeyProvider` (le patch `set_volume` ne doit pas gêner) ;
- **Android** : build avec le JAR `libwebrtc` correspondant, un appel ;
- **Windows/NVIDIA** : publication + partage reçu, pas de `SIGABRT` (NVDEC sous try/catch) ;
- **logs** : plus de `[Sion][livekit] arrêt du transceiver impossible` en boucle ;
- tests existants : `cargo test --lib voice_engine::opus_sdp_tests`, `cargo test --test opus_bundle`, `cargo test --lib sion_network`.

**Impact Tauri** : **oui, fort**. Les crates `webrtc-sys`/`libwebrtc` sont partagés par les deux manifestes ; `src-tauri/src/voice_engine.rs` doit être compilé et testé dans le même lot. Tant que Tauri existe, il faut le maintenir compilable : ne pas laisser `src-tauri` sur 0.3.49 pendant que GPUI passe à 0.3.55 (deux jeux de patches C++ divergents seraient ingérables).

---

### Lot 5 — Petites montées 0.x / 1.x

**Ordre interne, du moins risqué au plus risqué** :

1. `transcribe-cpp` 0.4.0/0.4.1 → **0.4.2** dans `sion-asr` **et** `src-tauri` (alignement).
2. `tract-onnx` `=0.23.8` → `=0.23.10` (`camera-effects`).
3. `ffmpeg-next` `=9.0.0` → `=9.1.0` (`sion-gpui` + `sion-video`, en même temps).
4. `libloading` 0.8 → 0.9 (`sion-gpui`, `sion-video` dev-dep).
5. `svgtypes` 0.15 → 0.16.
6. `tauri-plugin-log` 2.10.2, `tauri-plugin-notification` 2.8.1, `tauri-plugin-updater` 2.14.1.
7. `scraper` 0.27 → 0.29.
8. `rfd` 0.17 → 0.18 (GPUI + `sion-inference`), à faire avec le lot Tauri si possible (même pile GTK/portail).
9. `keyring` 3 → 4 (GPUI seulement) — **en dernier**, avec un test de migration des entrées existantes.

**Fichiers** : les manifestes concernés + `camera-effects/src`, `sion-video/src`, `sion-asr/src`, `video_loader.rs`, `diagnostic`/`preview` pour svgtypes.

**Risque** : faible à moyen. Les 0.x cassent sur des détails (types d'erreur, traits renommés).

**Critères d'acceptation** : build des deux workspaces + `sion-video` séparément ; lecture vidéo (ffmpeg-next) ; caméra et effets (tract) ; transcription micro (transcribe-cpp, comparer un même fichier avant/après) ; ouverture de dialogues fichier (rfd) ; extraction de métadonnées de lien (scraper).

**Impact Tauri** : partiel (transcribe-cpp, tract, plugins, rfd). `sion-video` reste un cdylib isolé, à recompiler et à replacer dans le dossier de l'app.

---

### Lot 6 — gpui-component / gpui-pre (projet, pas montée)

**Décision à prendre avant toute action.** Deux issues :

- **6a. Statu quo documenté** : rester en gpui 0.2.2 + gpui-component 0.5.1, corriger `SION-PATCHES.md` (12 fichiers, pas 3), assumer l'absence de correctifs amont sur cette ligne, et réévaluer dans six mois. Coût : nul. Risque : dette de widgets, aucun correctif de sécurité (il n'y en a pas aujourd'hui).
- **6b. Migration vers `gpui-pre`** : nouveau lot, branche longue. Fichiers : `sion-gpui/Cargo.toml` (`gpui = { package = "gpui-pre", version = "=0.3.14" }`, `gpui-component = "0.11.0"`), puis **tout** `sion-gpui/src/ui/**` (l'API de gpui a bougé), les 12 patches gpui à re-porter, les 2 patches gpui-component à réécrire, et les ~50 scripts `build-scripts/check-gpui-*.py` à revalider. Risque : très élevé ; le pin `=0.3.14` doit être mis à jour à chaque publication hebdomadaire, sinon on gèle un instantané.

**Recommandation** : 6a maintenant, 6b seulement si un besoin produit (nouveaux widgets, correctif amont indispensable) le justifie. Ne pas suivre `gpui-pre` « pour être à jour » : c'est un instantané de dépôt, pas une version stable.

**Fait (2 décembre 2026, branche `feat/gpui-kit-0.12`) : 6b**, à la demande de
garder les dépendances à jour avec de simples patchs. État :

- `gpui-pre =0.3.15`, `gpui-pre-platform` (wayland, x11, font-kit),
  `gpui-component =0.12.0` (GPUI Kit, `features = ["gpui-pre"]`),
  `gpui-kit-assets`. Le rendu Linux passe de blade à wgpu.
- Patchs (`vendor-patches/sion-gpui/`) : `gpui-pre` (réutilisation des textures
  vidéo, trace des frames), `gpui-pre-wgpu` (tuiles réutilisées, envois bornés
  et annulés au retrait), `gpui-pre-linux` (coller des fichiers, journal des
  liens en test). Plus aucun patch sur gpui-component ni xattr : leurs
  correctifs sont en amont.
- Rust épinglé à **1.100.1** (gpui-pre utilise `str::trim_prefix`).
- `check-gpui-atlas-stall.py` : 2 000 mises à jour, 1 envoi / 3,52 Mio en
  attente, comme avec blade.
- Mise à jour hebdomadaire : `python3 build-scripts/vendor-patches.py update
  sion-gpui/vendor/gpui-pre --version <x>` (idem `-wgpu`, `-linux`), puis
  relever les `=0.3.x` de `sion-gpui/Cargo.toml` ensemble.
- 3 décembre : les dossiers `vendor/` (et `src-tauri/vendor-softbuffer`) ne
  sont plus suivis par git. `vendor-patches.py ensure` les génère avant cargo
  dans tous les scripts de build (Linux, Windows, Android), la CI et les hooks
  `.githooks/` (checkout, pull, rebase, pre-push). Le tampon
  `.sion-vendor.json` de chaque dossier évite tout travail quand les patchs
  n'ont pas bougé et protège les retouches en cours (copiées dans
  `target/vendor-backup/` avant une régénération).

---

## 8. Impact Tauri, lot par lot

| Lot | Impact | Ce qu'il faut vérifier |
|---|---|---|
| 1 (locks) | Oui, verrous séparés mais mêmes crates | `cargo check` dans `src-tauri/` |
| 2 (zip) | Non | — |
| 3 (Tauri) | Oui, c'est le lot | Build + surface vidéo + notifications |
| 4 (LiveKit) | **Oui, fort** | `webrtc-sys`/`libwebrtc` partagés ; `voice_engine.rs` à recompiler et tester |
| 5 (petites) | Partiel | transcribe-cpp, tract, plugins, rfd |
| 6 (gpui) | Non | — |

Rappel : `sion-gpui` et `src-tauri` sont **deux workspaces distincts**, avec deux `Cargo.lock`. Rien n'empêche mécaniquement de les laisser diverger — et c'est le piège : deux versions de `webrtc-sys` signifient deux jeux de patches C++ et deux artefacts `libwebrtc.a`. Tant que Tauri existe, **aligner les deux manifestes dans le même lot**.

---

## 9. Ce qui n'a pas pu être vérifié

1. **`cargo outdated`** : échec sur les deux manifestes (manifeste recopié sans `path`/`patch`). Les versions viennent de l'index sparse et de l'API crates.io, pas de l'outil demandé.
2. **`cargo audit`** : non installé. Le contrôle RUSTSEC a été refait à la main sur `advisory-db` (1 573 avis) ; il ne gère pas les avis `informational = "notice"`, ni les features réellement activées par cible.
3. **Compilation** : aucun build n'a été lancé (consigne). Les conclusions « ça compile » sont des **analyses de signature**, pas des preuves. Le lot 4 en particulier ne peut pas être validé sans compiler.
4. **`gpui-component 0.11.0`** : le sous-système texte ayant été réécrit, impossible de dire sans migration si le bug de clic à travers une modale existe encore.
5. **Patches amont** : seule la PR livekit **#1692** (et **#1381**) a été vérifiée. Aucune PR n'a été trouvée pour `adm_proxy`, `packed_header_is_valid` ou `UniqueVideoFormats` — mais une recherche exhaustive dans les dépôts livekit/zed n'a pas été faite.
6. **`libwebrtc` 0.3.52 vs 0.4.2** : la compatibilité ABI de `libwebrtc.a` entre les lignes 0.3 et 0.4 n'a pas été testée ; elle est **supposée non compatible**, d'où la consigne de ne pas réutiliser l'ancien artefact via `LK_CUSTOM_WEBRTC`.
7. **Windows / Android** : aucun build croisé. Les patches NVIDIA Windows et le JAR Android sont analysés par lecture de code seulement.
8. **Changelog `ffmpeg-next`** : non tenu à jour en amont ; le diff 9.0.0/9.1.0 a été utilisé à la place.
9. **`tract-onnx` 0.23.9/0.23.10** : notes de release vides sur GitHub ; seule l'absence de rupture annoncée dans la ligne 0.23 a été vérifiée.
10. **Valeurs de périphérique persistées** : la bascule `sion-adm-index:` → `index:` n'a pas été testée sur une configuration existante (aucune occurrence du préfixe dans le code, mais la valeur peut vivre dans un fichier de config utilisateur).

---

## 10. Annexe : commandes et sources

### Reproduction de l'inventaire

```sh
# versions verrouillées
python3 - <<'EOF'
import tomllib
for lock in ("sion-gpui/Cargo.lock", "src-tauri/Cargo.lock"):
    d = tomllib.load(open(lock, "rb"))
    print(lock, len(d["package"]), "crates")
EOF

# dernière version publiée, sans quota
curl -s https://index.crates.io/li/ve/livekit | tail -1 | jq -r .vers
```

### Vérifications de patches (exemples)

```sh
# le correctif VAAPI est-il en amont ?
grep -c release_frame_param_bufs webrtc-sys-0.3.55/src/vaapi/vaapi_h264_encoder_wrapper.cpp   # -> 4

# notre correctif SPS y est-il ?
grep -c "bit_left == 32" webrtc-sys-0.3.55/src/vaapi/vaapi_h264_encoder_wrapper.cpp            # -> 0

# l'amont libwebrtc 0.4.2 a-t-il cessé d'unwrap les stats ?
grep -rn "serde_json::from_str" libwebrtc-0.4.2/src/native/*.rs                                 # -> 3 unwrap()

# le patch runtime-wry est-il couvert ?
grep -n "toplevel()" tauri-runtime-wry-2.12.5/src/undecorated_resizing.rs                       # -> oui
```

### Sources principales

- LiveKit : notes `livekit/v0.9.6` … `v0.12.0` (GitHub releases), `livekit/CHANGELOG.md` (non tenu à jour après 0.7.32 — les releases font foi), PR **#1692** et **#1381** (ouvertes).
- RustSec : `github.com/RustSec/advisory-db` (`main`, 1 573 avis au 24/11/2026).
- Matrix : tags `matrix-sdk-0.19.1` (18/09/2026) ; `matrix-sdk-crypto 0.19.1` → `ruma 0.17`, `vodozemac ^0.11.0`.
- Tauri : `crates/tauri/CHANGELOG.md` (2.12.4 → 2.12.7), `tauri-runtime-wry 2.12.5`.
- gpui / gpui-component : `crates.io` (gpui 0.2.2 dernière), `gpui-component` 0.6.0 → `gpui-pre` (instantanés zed hebdomadaires).
- Diffs locaux : `sion-gpui/vendor/*`, `src-tauri/vendor/*`, `src-tauri/vendor-softbuffer`, comparés aux archives `.crate` du registre.

---

## 11. Mise à jour du 15 décembre 2026

Locks remis à jour partout, puis montées majeures quand elles ne changent ni un
format de données ni un protocole. Vérifié : `cargo check` / build de
`sion-gpui` sans avertissement, tests unitaires GPUI (les 10 échecs en
parallèle passent un par un : état global partagé entre tests, sans lien avec
les dépendances), aperçus GPUI sans écran, module vidéo Linux + Windows
(fumée OK), front (`tsc`, ESLint, 1 110 tests, build Vite, knip), tests
Rust de la CI (`sion-client` 229, `sion-matrix` 234, `camera-effects` 16),
APK Android de dev (Rust 1.98.1, Kotlin 2.5, Gradle 9.9.4). Pour ce dernier,
`racine_de_reponse` (fils, 08/12) est mise en boîte comme les autres futurs
profonds de matrix-sdk : rustc 1.98 dépassait sinon sa limite de requêtes
sur `matrix_repondre`.

### 11.1 Ce qui a bougé

| Composant | Avant → après | Remarque |
|---|---|---|
| Locks (GPUI, Tauri, `crates/*`, planner-check) | ~190 crates par lock | Montées compatibles seulement |
| livekit / libwebrtc / webrtc-sys | 0.12.1 / 0.4.2 / 0.3.55 → **0.13.0 / 0.5.0 / 0.4.0** | WebRTC `a545de4` → `a6e4448` (`gpui-environment.sh` suivi). L'arrêt du transceiver est toujours absent en amont : patch porté dans `finish_unpublish` |
| tauri / runtime-wry / wry / notify-rust | 2.12.3 / 2.12.1 / 0.57.0 / 4.18.2 → **2.12.7 / 2.12.5 / 0.57.4 / 4.19.0** | Morceau `undecorated_resizing` retiré : repris en amont (`toplevel()`) |
| Plugins Tauri | notification 2.6 → **2.8.1**, log 2.10.2, updater 2.14.1 | `@tauri-apps/api` et la CLI restent en `~2.12` (même mineure que la crate) |
| rfd, scraper, svgtypes, libloading, sha2 | → 0.18, 0.29, 0.16.2, 0.9.1, 0.11 | Sans retouche de code |
| tikv-jemallocator / -sys | 0.7 → **0.8** (jemalloc 5.3 → **5.4**) | À garder en tête pour les relevés `[resources]` |
| transcribe-cpp / earshot | 0.4 → **0.6** / 1.2 → **2.0** | earshot 2 : nouveau modèle ; les seuils du repli VAD (0,35 / 0,5) ont été réglés pour la 1.x |
| tract-onnx | 0.23.8 → **0.23.11** | Correctifs `Resize` (RVM) |
| ffmpeg-next | 9.0.0 → **9.1.0** | Toujours lié au FFmpeg 9.0.2 statique |
| Front | i18next **27**, react-i18next **18**, emojibase-data **18** + ~25 mineures | i18next 27 : une traduction vide retombe sur le français |
| Android | Kotlin 2.4.21 → **2.5.0**, Gradle 9.9.3 → **9.9.4** | AGP 9.5.3 et androidx déjà à jour |

### 11.2 Restent en retard, et pourquoi

| Composant | Dernière | Blocage |
|---|---|---|
| gpui-pre / gpui-component | 0.3.16 / 0.13, puis gpui **0.3.0** officiel + GPUI Kit **1.0** | Projet (lot 6). L'atlas de `gpui-pre-wgpu` 0.3.16 est réécrit en amont (récupération des textures, textures dédiées aux grandes tuiles) : nos patchs atlas ne s'appliquent qu'avec tolérance, et un morceau tombe dans `impl Drop`. À rapprocher des patchs « occupation de l'atlas » en cours |
| wgpu-core | 31.0.1 | `gpui-pre-wgpu` impose wgpu 30 |
| ~~tauri 2.13 / wry 0.58~~ | | Fait le 16/12 (§ 11.4), une fois le Tauri bureau archivé |
| keyring | 4.2 | Refonte (`keyring-core` + magasins) : à migrer en vérifiant que les sessions écrites par keyring 3 se relisent (Linux et Windows) |
| rusqlite / qrcode | 0.44 / 0.15 | Alignés sur matrix-sdk 0.20 |
| glib / ashpd / zbus (direct) | 0.22 / 0.14 / 6 | Alignés sur libwebrtc (glib 0.21) et gpui-pre-linux (ashpd 0.13, zbus 5) |
| windows | 0.101 | GPUI reste en 0.62 ; `VARIANT` ne se libère plus seul |
| jni | 0.22 | Tauri et libwebrtc restent en 0.21 |
| matrix-js-sdk | 45.2 | 44/45 changent MatrixRTC (transports LiveKit, format to-device des clés) : migration avec essais d'appels Android ↔ GPUI |
| typescript | 7.0 | typescript-eslint exige < 6.1 |
| jsdom | 31 | Capture du pointeur réelle : `MemeTrimmer` a disparu avec l'import de mèmes de l'APK (§ 11.4), les autres tests restent à repasser |
| knip | 6.56 | Signale 13 exports inutilisés de plus (la CI échouerait) |

### 11.3 Suivre

```sh
python3 build-scripts/vendor-patches.py outdated            # copies patchées
(cd sion-gpui && cargo update --dry-run --verbose)          # idem src-tauri, crates/*
bun outdated
```

`Unchanged … (available: …)` signale une version hors de la plage demandée.
Pour une copie patchée : `vendor-patches.py update CHEMIN [--version X]` ; si
un patch ne s'applique plus, les sources sont dans `target/vendor-port/`. Ne
pas se fier à `patch` avec tolérance (fuzz) pour le portage : relire chaque
morceau à sa place.

### 11.4 Tauri bureau archivé, Tauri 2.13 (16 décembre 2026)

Le client bureau est désormais GPUI seul, sous Windows et Linux. `src-tauri` ne
sert plus qu'à l'APK Android. L'historique du Tauri bureau restera sur une branche
d'archive de `main`, créée à la prochaine publication.

| Composant | Après | Remarque |
|---|---|---|
| tauri / tauri-build / runtime-wry / wry | **2.13.1 / 2.8.1 / 2.14.0 / 0.58.2** | Débloqué : plus de `webkit2gtk` bureau à résoudre |
| tauri-utils / tauri-plugin | **2.11.1 / 2.8.1** | Montées avec la famille (`cargo update -p tauri -p tauri-build …`) |
| Plugins | log 2.10.2, notification 2.8.1 | updater, global-shortcut et window-state retirés (bureau) |
| `@tauri-apps/api` / CLI | **~2.13.0 / ~2.13.1** | Même mineure que la crate |
| Patchs vendorisés | wry, tauri-runtime-wry, notify-rust, softbuffer **retirés** | `vendor-patches/vendor.toml` : 7 crates |

Ce qui est parti avec le bureau :

- côté Rust (`src-tauri`) : ce qui sert à GPUI (overlay des curseurs, pops de
  mèmes, diagnostic Linux, audio système du partage, formats d'import vidéo)
  est déplacé dans `sion-gpui/src`. Le reste est retiré : surfaces vidéo
  natives, PiP, lecteur vidéo natif, notifications D-Bus, raccourcis globaux,
  transcription et synthèse vocale, yt-dlp, mise à jour bureau, réparation du
  micro PipeWire (`linux_microphone`, sans équivalent GPUI) ;
- côté front (APK) : réglages ffmpeg/TTS/yt-dlp/diagnostic/profil, onglet
  Raccourcis, sons de salon personnalisés, import par lien (soundboard, mèmes,
  vidéos), import et découpe de mèmes, fonds de panneau, PiP système, overlay
  des curseurs, préparation des vidéos avant envoi, « Copier l'image »,
  presse-papiers et glisser-déposer natifs. La transcription y est en lecture
  seule ;
- CI et scripts : jobs `build-linux` / `build-windows` de la release, scripts
  AppImage, installeur et diagnostic du Tauri bureau.

Vérifié : `cargo check` hôte et `aarch64-linux-android` sans avertissement,
tests Rust (`sion-client` 118, `sion-matrix` 234, `camera-effects` 16), front
(`tsc`, ESLint sans erreur, knip, 1 017 tests, build Vite), APK de dev,
`run-gpui.sh --check` sans avertissement.
