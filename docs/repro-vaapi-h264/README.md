# Reproducteur isolé — encodeur VAAPI H264

Reproduit le crash `*** buffer overflow detected ***` du partage GPUI sans
portail, sans LiveKit et sans serveur : images I420 synthétiques, wrapper
vendored, libva/radeonsi système. Chaque cas doit tourner dans son propre
processus (le pilote peut abort).

## Compilation

Depuis la racine du dépôt :

```bash
SRC=src-tauri/vendor/webrtc-sys/src/vaapi
clang++ -std=c++20 -O2 -Idocs/repro-vaapi-h264/stub -I"$SRC" \
  "$SRC/vaapi_h264_encoder_wrapper.cpp" "$SRC/vaapi_display_drm.cpp" \
  docs/repro-vaapi-h264/repro.cpp -lva -lva-drm -o /tmp/repro_vaapi
```

`stub/rtc_base/logging.h` remplace le logging WebRTC (les messages vont sur
stderr). Pour le contrôle, compiler aussi avec `-O0` et/ou `g++ -O2`.

## Exécution

```bash
/tmp/repro_vaapi 2560x720  30 16000000 5 baseline
/tmp/repro_vaapi 2560x1440 30 16000000 5 baseline
/tmp/repro_vaapi 1920x1080 30 16000000 5 baseline
/tmp/repro_vaapi 5120x1440 30 16000000 5 baseline
/tmp/repro_vaapi seq       30 16000000 5 baseline
/tmp/repro_vaapi 2560x720  30  6000000 10 baseline
```

`seq` enchaîne 2560x720 → 2560x1440 → 1920x1080 → 2560x720 sur le même
encodeur. Le dernier argument accepte `baseline`, `main` ou `high`.

## Résultats attendus

Avant le correctif (wrapper d'origine) :

| binaire | 2560x720 | 2560x1440 | 1920x1080 | 5120x1440 | seq |
|---|---|---|---|---|---|
| clang `-O2` | abort 134 | abort 134 | abort 134 | refus pilote 19 | abort 134 |
| clang `-O0` | OK | OK | OK | — | — |
| g++ `-O2` | OK | OK | OK | — | — |

Après le correctif `bitstream_put_ui` (mot complet à `bit_left == 32`), clang
`-O2` réussit 2560x720, 2560x1440, 1920x1080, `seq` et 6 Mb/s. 5120x1440 est
refusé proprement par radeonsi (`vaCreateContext`, `va_status = 19`) : le
pilote ne supporte pas cette taille en H264.

## Pourquoi `-O2` change le résultat

`sps_rbsp` écrit le préfixe Annex-B avec `bitstream_put_ui(0x00000001, 32)`.
Dans l'ancien code, `buffer[pos] << 32` est un décalage indéfini ; clang
`-O1+` le replie sur zéro, ce qui remplace `00 00 00 01` par `00 00 00 00`.
Mesa ne trouve plus de NAL dans l'en-tête empaqueté, calcule une taille nulle
et `vlVaAddRawHeader` copie 4 octets dans un buffer de 0 octet : fortify
abortit dans `radeonsi_drv_video.so`. GCC et clang `-O0` conservent l'octet
`0x01`, d'où l'absence de crash selon les flags.

Voir `docs/incident-vaapi-partage-2026-11-14.md` pour la pile, la mémoire du
core et le correctif complet.
