#!/usr/bin/env python3
"""Build guard: does the shipped FFmpeg contain every component of the client?

Two kinds of prefix are accepted:

* a **static** prefix (build-scripts/build-ffmpeg-static.sh): the seven
  `libav*.a`/`libsw*.a` are inspected with `ar t` and `nm --defined-only`,
  against the same lists as configure (decoders, encoders, demuxers, muxers,
  filters including `pad`, `file` protocol, v4l2/dshow devices);
* a **shared** prefix: `libavfilter.so.12` is loaded and the exact camera graph
  of `camera.rs::camera_graph` is really parsed and configured.

A prefix without `pad` breaks the camera preview ("Parse camera filter graph:
Invalid argument"): it must be refused at build time.

Usage: build-scripts/check-ffmpeg-static.py <prefix|libdir> [--quiet]
Exit code: 0 = can be shipped, 1 = missing component or graph.
"""

import ctypes
import os
import subprocess
import sys

# Filters built by crates/sion-video (camera.rs, decode.rs, meme.rs), with the
# object that implements each in libavfilter.a. The names must cover the list of
# the build script.
REQUIRED_FILTERS = {
    "buffer": "buffersrc.o",
    "buffersink": "buffersink.o",
    "abuffer": "buffersrc.o",
    "abuffersink": "buffersink.o",
    # setpts/trim/split also carry their audio variants (asetpts, atrim,
    # asplit): a single object per pair in FFmpeg 9.
    "setpts": "setpts.o",
    "asetpts": "setpts.o",
    "trim": "trim.o",
    "atrim": "trim.o",
    "fps": "vf_fps.o",
    "scale": "vf_scale.o",
    "format": "vf_format.o",
    "pad": "vf_pad.o",
    "gblur": "vf_gblur.o",
    "transpose": "vf_transpose.o",
    "hflip": "vf_hflip.o",
    "vflip": "vf_vflip.o",
    "aformat": "af_aformat.o",
    "aresample": "af_aresample.o",
    "split": "split.o",
    "palettegen": "vf_palettegen.o",
    "paletteuse": "vf_paletteuse.o",
    "null": "vf_null.o",
    "anull": "af_anull.o",
}

# Globally defined symbols required, per archive. These are the
# AVCodec/AVInputFormat/AVOutputFormat/AVClass structures that configure
# enables.
REQUIRED_SYMBOLS = {
    "libavcodec.a": [
        # Decoders of the chat
        # (H.264/HEVC/AV1/VP9/VP8/MPEG-4/MJPEG/GIF/WebP/FFV1)
        "ff_h264_decoder",
        "ff_hevc_decoder",
        "ff_av1_decoder",
        "ff_libdav1d_decoder",
        "ff_vp8_decoder",
        "ff_vp9_decoder",
        "ff_libvpx_vp8_decoder",
        "ff_libvpx_vp9_decoder",
        "ff_mpeg4_decoder",
        "ff_mjpeg_decoder",
        "ff_gif_decoder",
        "ff_webp_decoder",
        "ff_rawvideo_decoder",
        "ff_ffv1_decoder",
        # Audio
        "ff_aac_decoder",
        "ff_opus_decoder",
        "ff_libopus_decoder",
        "ff_vorbis_decoder",
        "ff_mp3_decoder",
        "ff_flac_decoder",
        # Encodeurs (noms d'API : libsvtav1, libaom-av1, libopenh264, mpeg4,
        # aac, libopus, gif, libwebp, mjpeg)
        "ff_libsvtav1_encoder",
        "ff_libaom_av1_encoder",
        "ff_libopenh264_encoder",
        "ff_mpeg4_encoder",
        "ff_aac_encoder",
        "ff_libopus_encoder",
        "ff_gif_encoder",
        "ff_libwebp_encoder",
        "ff_mjpeg_encoder",
        # Parsers/bitstream filters used by the remux and MP4
        "ff_h264_mp4toannexb_bsf",
        "ff_hevc_mp4toannexb_bsf",
        "ff_aac_adtstoasc_bsf",
        "ff_extract_extradata_bsf",
        "ff_vp9_superframe_bsf",
    ],
    "libavformat.a": [
        # Containers read, then written
        "ff_mov_demuxer",
        "ff_matroska_demuxer",
        "ff_ogg_demuxer",
        "ff_wav_demuxer",
        "ff_avi_demuxer",
        "ff_flv_demuxer",
        "ff_mpegts_demuxer",
        "ff_gif_demuxer",
        "ff_image_webp_pipe_demuxer",
        "ff_mp3_demuxer",
        "ff_flac_demuxer",
        "ff_aac_demuxer",
        "ff_mp4_muxer",
        "ff_matroska_muxer",
        "ff_ogg_muxer",
        "ff_gif_muxer",
        # file protocol (no network: --disable-network)
        "ff_file_protocol",
    ],
}

# The input device depends on the target: v4l2 for linux64, dshow for win64. One
# of them must be present.
REQUIRED_INDEVS = ["ff_v4l2_demuxer", "ff_dshow_demuxer"]

# The exact graph of camera.rs: 4:3 -> 16:9 reduction, then centring.
CAMERA_GRAPH = (
    "buffer=video_size=640x480:pix_fmt=0:time_base=1/30:pixel_aspect=1/1,"
    "scale=1280:720:force_original_aspect_ratio=decrease,"
    "pad=1280:720:(ow-iw)/2:(oh-ih)/2,"
    "fps=fps=30,format=yuv420p,buffersink"
)


def libavfilter_path(target):
    for candidate in (
        os.path.join(target, "libavfilter.so.12"),
        os.path.join(target, "lib", "libavfilter.so.12"),
    ):
        if os.path.exists(candidate):
            return candidate
    return None


def archive_path(target, name):
    for candidate in (os.path.join(target, name), os.path.join(target, "lib", name)):
        if os.path.exists(candidate):
            return candidate
    return None


def archive_members(path):
    output = subprocess.run(["ar", "t", path], capture_output=True, text=True, check=True)
    return set(output.stdout.split())


def defined_symbols(path):
    output = subprocess.run(
        ["nm", "--defined-only", path], capture_output=True, text=True, check=True
    )
    names = set()
    for line in output.stdout.splitlines():
        parts = line.split()
        if len(parts) >= 3:
            names.add(parts[2])
        elif len(parts) == 2:  # archives sometimes without an address
            names.add(parts[1])
    return names


def check_static(target, quiet):
    """Static prefix: components of the archives, then camera graph."""
    missing = []
    filters_archive = archive_path(target, "libavfilter.a")
    if filters_archive is None:
        print(f"[ffmpeg-static] libavfilter.a introuvable sous {target}", file=sys.stderr)
        return 1
    members = archive_members(filters_archive)
    for name, member in sorted(REQUIRED_FILTERS.items()):
        if member not in members:
            missing.append(f"filtre {name} ({member})")
    symbols = {}
    for archive, required in REQUIRED_SYMBOLS.items():
        path = archive_path(target, archive)
        if path is None:
            missing.append(f"archive {archive}")
            continue
        symbols[archive] = defined_symbols(path)
        for symbol in required:
            if symbol not in symbols[archive]:
                missing.append(f"{symbol} ({archive})")
    device = archive_path(target, "libavdevice.a")
    if device is None:
        missing.append("archive libavdevice.a")
    else:
        indevs = defined_symbols(device)
        if not any(symbol in indevs for symbol in REQUIRED_INDEVS):
            missing.append("peripherique d'entree v4l2/dshow (libavdevice.a)")
    if missing:
        print(f"[ffmpeg-static] REFUSE : composants absents de {target} : "
              + ", ".join(missing), file=sys.stderr)
        return 1
    # The presence of `pad` in the archive is checked above; the graph itself is
    # exercised at run time by the GPUI suite and the smoke test.
    if not quiet:
        print(f"[ffmpeg-static] {len(REQUIRED_FILTERS)} filtres, decodeurs/encodeurs, "
              f"conteneurs, protocole file et peripherique d'entree presents dans {target}")
        print(f"[ffmpeg-static] graphe camera attendu : {CAMERA_GRAPH}")
    return 0


def check_shared(path, quiet):
    """Shared prefix: real parsing of the camera graph."""
    # RUNPATH=$ORIGIN of the prefix resolves the neighbouring
    # libavutil/libswscale.
    lib = ctypes.CDLL(path, mode=os.RTLD_NOW | os.RTLD_LOCAL)
    lib.avfilter_get_by_name.argtypes = [ctypes.c_char_p]
    lib.avfilter_get_by_name.restype = ctypes.c_void_p
    lib.avfilter_graph_alloc.restype = ctypes.c_void_p
    lib.avfilter_graph_parse_ptr.argtypes = [
        ctypes.c_void_p, ctypes.c_char_p,
        ctypes.POINTER(ctypes.c_void_p), ctypes.POINTER(ctypes.c_void_p),
        ctypes.c_void_p,
    ]
    lib.avfilter_graph_parse_ptr.restype = ctypes.c_int
    lib.avfilter_graph_config.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
    lib.avfilter_graph_config.restype = ctypes.c_int
    lib.avfilter_graph_free.argtypes = [ctypes.POINTER(ctypes.c_void_p)]
    lib.av_strerror.argtypes = [ctypes.c_int, ctypes.c_char_p, ctypes.c_size_t]
    lib.av_strerror.restype = ctypes.c_int

    def describe(rc):
        buffer = ctypes.create_string_buffer(256)
        lib.av_strerror(rc, buffer, len(buffer))
        detail = buffer.value.decode(errors="replace")
        return "%d (%s)" % (rc, detail)

    missing = [name for name in REQUIRED_FILTERS
               if not lib.avfilter_get_by_name(name.encode())]
    if missing:
        print(f"[ffmpeg-static] REFUSE : filtres absents de {path} : "
              + ", ".join(missing), file=sys.stderr)
        return 1

    graph = lib.avfilter_graph_alloc()
    if not graph:
        print("[ffmpeg-static] avfilter_graph_alloc a echoue", file=sys.stderr)
        return 1
    try:
        rc = lib.avfilter_graph_parse_ptr(
            graph, CAMERA_GRAPH.encode(), None, None, None)
        if rc < 0:
            print(f"[ffmpeg-static] REFUSE : graphe camera non analysable "
                  f"{describe(rc)} ({path})", file=sys.stderr)
            return 1
        rc = lib.avfilter_graph_config(graph, None)
        if rc < 0:
            print(f"[ffmpeg-static] REFUSE : graphe camera non configurable "
                  f"{describe(rc)} ({path})", file=sys.stderr)
            return 1
    finally:
        pointer = ctypes.c_void_p(graph)
        lib.avfilter_graph_free(ctypes.byref(pointer))
    if not quiet:
        print(f"[ffmpeg-static] filtres et graphe camera OK dans {path}")
    return 0


def main(argv):
    if len(argv) < 2:
        print("usage: check-ffmpeg-static.py <prefix|libdir>", file=sys.stderr)
        return 2
    target = os.path.abspath(argv[1])
    quiet = "--quiet" in argv[2:]
    shared = libavfilter_path(target)
    if shared is not None:
        return check_shared(shared, quiet)
    return check_static(target, quiet)


if __name__ == "__main__":
    sys.exit(main(sys.argv))
