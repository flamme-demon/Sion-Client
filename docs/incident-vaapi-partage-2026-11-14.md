# Incident VAAPI — crash du partage d'écran GPUI (14 novembre 2026)

Branche `feat/gpui-interface`. Binaire : `src-tauri/target/debug/sion-gpui`.
Machine : AMD radeonsi, Mesa 26.2.4 (Arch `1:26.2.4-1`), libva 2.24.1,
Wayland KDE, écran 5120x1440, HDR, scale 1.

## Constat

Le 14/11 à 14:43, le démarrage du partage d'écran GPUI termine le processus :

```
*** buffer overflow detected ***: terminated
```

SIGABRT, pid 2685043, core conservé par `coredumpctl`. Le client Tauri 2.0.2
installé (`/opt/sion-client/sion-client`) a partagé sans crash le même jour à
13:47 UTC sur la même machine et le même Mesa : ce n'est donc pas une
régression Mesa seule.

## Pile et cause prouvée

`coredumpctl dump 2685043` puis gdb sur le core, avec les symboles Mesa absents
(Arch debuginfod ne publie pas ce build) mais la source Mesa 26.2.4 extraite de
`archive.mesa3d.org` :

```
#5 __chk_fail
#6 radeonsi_drv_video.so (+0xcf89b)   -> vlVaAddRawHeader (inline)
#7 radeonsi_drv_video.so (+0xe2376)   -> vlVaHandleVAEncPackedHeaderDataBufferTypeH264
#8 radeonsi_drv_video.so (+0xcefdc)   -> vlVaRenderPicture
#9 vaRenderPicture
#10 livekit_ffi::VaapiH264EncoderWrapper::Encode
```

`radeonsi_drv_video.so` est un lien vers `libgallium-26.2.4-arch1.1.so`. Le
code fautif est `src/gallium/frontends/va/picture.c` :

```c
header.buffer = MALLOC(size * 3 / 2);
memcpy(header.buffer, buf, emulation_bytes_start);   /* 4 ou 5, non borné à size */
```

Quand le parseur d'en-têtes empaquetés de Mesa ne trouve pas de préfixe
Annex-B, il calcule `size = buf->size - nal_start = 0`, alloue zéro octet puis
copie 4 octets : `__memcpy_chk` appelle `__chk_fail` dans le pilote.

La mémoire du core au moment du crash montre le buffer
`VAEncPackedHeaderDataBufferType` (type 26, taille 15) du SPS :

```
00 00 00 00 67 42 c0 29 8d 95 80 50 01 6b 20 00
```

au lieu de :

```
00 00 00 01 67 42 c0 29 ...
```

Le dernier octet (`0x01`) du préfixe Annex-B a disparu ; `0x67 0x42` est bien
l'en-tête NAL SPS et `profile_idc = 66` (ConstrainedBaseline). Sans
`00 00 01`, Mesa ne trouve aucun NAL et déclenche le débordement.

Cause racine : `bitstream_put_ui` dans
`src-tauri/vendor/webrtc-sys/src/vaapi/vaapi_h264_encoder_wrapper.cpp`.

```cpp
int bit_left = 32 - bit_offset;
...
bs->buffer[pos] = (bs->buffer[pos] << bit_left) | (val >> size_in_bits);
```

Pour le préfixe de 32 bits écrit à l'offset 0, `bit_left == 32` : le décalage
`<< 32` est indéfini en C++. Clang à partir de `-O1` le replie sur zéro, ce qui
efface l'octet `0x01`. Clang `-O0` et GCC `-O2` produisent le bon octet.

Le binaire GPUI compile le C++ de webrtc-sys avec clang 23.1.1 (section
`.comment`) et `sion-gpui/Cargo.toml` impose `[profile.dev] opt-level = 1` et
`[profile.dev.package."*"] opt-level = 2`, donc le wrapper est compilé
optimisé. Le binaire Tauri 2.0.2 ne contient aucune chaîne du wrapper VAAPI
Sion (`Use profile VAProfileH264`, `vaRenderPicture failed`) et sa section
`.comment` ne mentionne pas clang : hypothèse la plus probable, il n'emprunte
pas ce chemin d'encodage (repli logiciel), ce qui explique qu'il ne plante pas.
La cause du crash GPUI, elle, est prouvée par la reproduction ci-dessous.

## Reproduction isolée

Wrapper vendored compilé hors libwebrtc, avec un `rtc_base/logging.h` minimal,
contre libva système ; images I420 synthétiques, 30 fps, 16 Mb/s, profil
ConstrainedBaseline. Source du reproducteur :
[`docs/repro-vaapi-h264/`](repro-vaapi-h264/README.md).

```bash
clang++ -std=c++20 -O2 -Idocs/repro-vaapi-h264/stub -I.../src/vaapi \
  .../vaapi_h264_encoder_wrapper.cpp .../vaapi_display_drm.cpp \
  docs/repro-vaapi-h264/repro.cpp -lva -lva-drm -o repro_clang_O2
./repro_clang_O2 2560x720 30 16000000 5 baseline
```

Avant correctif :

| binaire | 2560x720 | 2560x1440 | 1920x1080 | 5120x1440 | séquence de tailles |
|---|---|---|---|---|---|
| clang `-O2` | abort 134 | abort 134 | abort 134 | refus pilote (statut 19) | abort 134 |
| clang `-O0` | OK | OK | — | — | — |
| g++ `-O2` | OK | OK | — | — | — |

Sortie brute clang `-O2` (avant) :

```
Using EntryPoint - 6... Use profile VAProfileH264ConstrainedBaseline
*** buffer overflow detected ***: terminated
exit=134
```

Après correctif, clang `-O2` :

```
first encoded frame: 143196 bytes
OK 2560x720 frames=5 bytes=350733
OK 2560x1440 frames=5 bytes=475836
OK 1920x1080 frames=5 bytes=1428677
OK séquence 2560x720 -> 2560x1440 -> 1920x1080 -> 2560x720
OK 2560x720 6 Mb/s frames=10
```

5120x1440 est refusé proprement par radeonsi (`vaCreateContext`,
`va_status = 19`), sans crash : le pilote ne supporte pas cette taille en
H264, indépendamment du correctif.

## Correctif

Dans `vaapi_h264_encoder_wrapper.cpp` :

1. `bitstream_put_ui` traite le mot complet (`bit_left == 32`) sans décalage
   indéfini ; le flux SPS/PPS/slice redevient identique à la sortie
   `-O0`/GCC.
2. `packed_header_is_valid` refuse un en-tête empaqueté de moins de 5 octets ou
   sans préfixe Annex-B, au lieu de laisser Mesa déborder.
3. `sion_vaapi_h264_probe(width, height)` (extern "C") encode trois images
   synthétiques par le même chemin `Initialize`/`Encode` pour la sonde.

Documenté dans `src-tauri/vendor/webrtc-sys/SION_PATCH.md` (entrée 14/11).

## Filet de sécurité

Avant d'utiliser H264 matériel pour un partage, GPUI exécute une sonde
dans un processus enfant :

```
sion-gpui --probe-vaapi-encode=2560x1440
```

- Timeout 12 s ; un signal (abort/segfault), le code 4 (encodage refusé) ou
  un timeout vaut refus. Les codes 2/3 (taille refusée, pas d'encodeur VAAPI
  H264) valent « sonde indisponible » : le choix matériel reste à WebRTC pour
  ne pas désactiver NVENC sur une machine NVIDIA.
- Résultat mis en cache dans `$XDG_CACHE_HOME/sion/vaapi-encode-probe.txt`
  (ou `~/.cache/sion/...`), clé `mesa=<version>;kernel=<release>;<W>x<H>`.
  Une mise à jour de Mesa ou du noyau invalide donc le cache.
- `SION_SHARE_ENCODER=software|hardware` force le choix ; `software` saute la
  sonde, `hardware` aussi (comportement d'avant, pour le support).
- En cas de refus : log
  `[Sion][partage] encodeur matériel refusé par la sonde : ...`, backend H264
  logiciel, et message localisé non bloquant
  `gpui.ui.share_hardware_encoder_refused` (FR/EN).
- La décision pure (`decide_share_encoder`) est testée sans GPU.

Le chemin Tauri partage `screenshare_options.rs` et peut recevoir la même
décision ; le binaire 2.0.2 installé ne semble toutefois pas lier le wrapper
VAAPI Sion (aucune chaîne `vaapi`), donc le filet est câblé côté GPUI.

## Vérifications

- Reproducer avant/après : ci-dessus (sorties brutes). Matrice finale avec le
  wrapper courant compilé clang `-O2` : 2560x720, 2560x1440, 1920x1080,
  séquence de changements de taille et 2560x720 à 6 Mb/s sortent tous en code
  0 (`OK ... frames=...`). 5120x1440 reste refusé proprement par le pilote
  (statut 19), sans crash.
- Sonde C++ directe : `probe rc=0` en 2560x720 et 2560x1440.
- Le binaire final lui-même, lancé en `--probe-vaapi-encode=2560x1440`,
  encode trois images et sort en code 0 : le wrapper corrigé est bien lié dans
  l'artefact livré (l'ancien wrapper abortait à la première image).
- `sion-gpui --check-vaapi-encode=2560x720` (mode dev) :
  `hardware=true notify=false reason=sonde VAAPI réussie`, puis cache
  `mesa=26.2.4-arch1.1;kernel=7.2.9-1-MANJARO;2560x720  ok`.
  Cache forcé à `refused` : `hardware=false notify=true reason=sonde VAAPI en
  échec`. `SION_SHARE_ENCODER=software` : `hardware=false notify=false`.
  `SION_SHARE_ENCODER=hardware` : `hardware=true notify=false` même avec un
  cache refusé.
- `run-gpui.sh --check` : OK.
- `run-gpui.sh --test -- --test-threads=1` : 168 réussis, 0 échoué, 3 ignorés.
- `cargo check -p sion-client --lib` : OK.
- `run-gpui.sh --build-only` : OK ; binaire
  `src-tauri/target/debug/sion-gpui`, 291 684 344 octets, 14/11 15:32.

## Reste à vérifier sur le vrai partage

- Refaire un partage GPUI réel (portail Wayland + publication LiveKit) et
  confirmer l'absence d'abort, avec le log de la sonde et `backend=Hardware`.
- Vérifier qu'un pair distant décode bien la première image (le SPS corrigé
  doit être accepté par le décodeur, pas seulement par Mesa).
- Mesurer le coût de la sonde au premier partage (elle est censée être
  instantanée ensuite grâce au cache).
- Vérifier le repli forcé `SION_SHARE_ENCODER=software` dans l'UI et le cas
  d'un pilote qui crasherait à une autre taille que le plafond testé.
- Côté Tauri, confirmer si le binaire de production utilise réellement le
  wrapper VAAPI Sion ou seulement le repli logiciel.
