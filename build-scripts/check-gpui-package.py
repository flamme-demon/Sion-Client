#!/usr/bin/env python3
"""Verify the Linux GPUI archive after relocation, using an empty login profile.

The package is autonomous because `sion-gpui-libs/libsion_video.so` carries
FFmpeg 9.0.2 **statically** (tiers included). `sion-gpui-libs/` therefore holds
only the module, its LGPL licence, the static build trace and the ASR
libraries; no `libav*`/`libsw*` may ship beside it.

Assertions:
  * the seven FFmpeg archives are NOT present as shared objects (a shared
    module would ship `libav*.so.*` again) ;
  * `readelf -d libsion_video.so` NEEDED only names base system libraries
    (glibc, libm, libpthread, libdl, librt, libstdc++, libgcc_s) — never
    libav/libsw/libatomic ;
  * `nm -D --defined-only` exports only the versioned `sion_video_*` /
    `sion_audio_*` ABI (an exported `av_*` would collide with LiveKit) ;
  * the transitive NEEDED closure of every shipped library stays inside the
    package or in the base system set ;
  * a real H.264 fixture is decoded through the module's C ABI ;
  * no `ffmpeg` program ships in the archive.
"""
import argparse
import ctypes
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import tarfile
import tempfile

FFMPEG_PREFIXES = ("libav", "libsw")
# Bibliotheques de base autorisees dans les NEEDED du module statique.
ALLOWED_SYSTEM = re.compile(
    r"^(lib(m|c|dl|pthread|rt|gcc_s|stdc\+\+|mvec)\.so|ld-linux|linux-vdso)"
)
# Symboles exportes autorises par l'ABI versionnee du module.
EXPORTED_SYMBOL = re.compile(r"^(sion_(video|audio)_.*|rust_eh_personality)$")
# Fichiers attendus dans sion-gpui-libs (hors DLL ASR).
FFMPEG_TRACE_FILES = ["FFMPEG-LICENSE.txt", "FFMPEG-STATIC.txt"]


class Info(ctypes.Structure):
    _fields_ = [
        ("duration_ms", ctypes.c_uint64),
        ("width", ctypes.c_uint32),
        ("height", ctypes.c_uint32),
        ("audio", ctypes.c_uint32),
    ]


class Options(ctypes.Structure):
    _fields_ = [
        ("offset_ms", ctypes.c_uint64),
        ("max_width", ctypes.c_uint32),
        ("max_height", ctypes.c_uint32),
        ("fps", ctypes.c_uint32),
        ("blur", ctypes.c_uint32),
        ("looping", ctypes.c_uint32),
    ]


class VideoFrame(ctypes.Structure):
    _fields_ = [
        ("data", ctypes.POINTER(ctypes.c_uint8)),
        ("length", ctypes.c_size_t),
        ("stride", ctypes.c_size_t),
        ("width", ctypes.c_uint32),
        ("height", ctypes.c_uint32),
        ("timestamp_ms", ctypes.c_uint64),
    ]


def needed_libraries(binary):
    output = subprocess.run(
        ["readelf", "-d", str(binary)], capture_output=True, text=True, check=True
    ).stdout
    return [
        line.split("[", 1)[1].split("]", 1)[0]
        for line in output.splitlines()
        if "(NEEDED)" in line and "[" in line
    ]


def exported_symbols(binary):
    output = subprocess.run(
        ["nm", "-D", "--defined-only", str(binary)], capture_output=True, text=True, check=True
    ).stdout
    names = []
    for line in output.splitlines():
        parts = line.split()
        if parts:
            names.append(parts[-1])
    return names


def ldd_resolved(binary, environment):
    output = subprocess.run(
        ["ldd", str(binary)], env=environment, capture_output=True, text=True
    )
    if output.returncode != 0:
        raise RuntimeError(f"ldd a échoué sur {binary} :\n{output.stdout}{output.stderr}")
    resolved = {}
    for line in output.stdout.splitlines():
        if "not found" in line:
            raise RuntimeError(f"Bibliothèque introuvable : {line.strip()}")
        if "=>" in line:
            name, rest = line.strip().split("=>", 1)
            resolved[name.strip()] = rest.split(" (", 1)[0].strip()
    return resolved


def shipped_libraries(libs):
    """Bibliotheques partagees du dossier (hors module) : doit etre vide,
    sauf les DLL ASR (transcribe/ggml) qui ne sont pas du FFmpeg."""
    return sorted(
        path
        for path in libs.iterdir()
        if path.is_file() and ".so" in path.name and not path.name.startswith("libsion_video")
    )


def check_static_module(module, libs, environment):
    """Sept libav* absentes, NEEDED de base, exports sion_* uniquement."""
    shipped = shipped_libraries(libs)
    ffmpeg_shipped = [path.name for path in shipped if path.name.startswith(FFMPEG_PREFIXES)]
    if ffmpeg_shipped:
        raise RuntimeError(
            "Le module n'est pas statique : bibliotheques FFmpeg livrees "
            + ", ".join(ffmpeg_shipped)
        )
    needed = needed_libraries(module)
    foreign = [name for name in needed if not ALLOWED_SYSTEM.match(name)]
    if foreign:
        raise RuntimeError(
            "libsion_video.so exige des bibliotheques hors du socle systeme : "
            + ", ".join(foreign)
        )
    exports = exported_symbols(module)
    stray = [name for name in exports if not EXPORTED_SYMBOL.match(name)]
    if stray:
        raise RuntimeError(
            "symboles exportes hors ABI sion_* : " + ", ".join(sorted(stray)[:10])
        )
    if not any(name.startswith("sion_video_check") for name in exports):
        raise RuntimeError("sion_video_check_v1 n'est pas exporte")
    # Chaque NEEDED se resout sur le systeme, jamais dans le paquet.
    resolved = ldd_resolved(module, environment)
    inside = {
        name: location for name, location in resolved.items()
        if Path(os.path.realpath(location)).parent == libs
    }
    if inside:
        raise RuntimeError(
            "des dependances sont resolues dans le paquet alors que le module "
            "doit etre autonome : " + ", ".join(sorted(inside))
        )
    return needed, exports, resolved


def decode_fixture(module, fixture):
    info_fn = module.sion_video_info_v1
    info_fn.argtypes = [ctypes.c_char_p, ctypes.POINTER(Info), ctypes.c_char_p, ctypes.c_size_t]
    info_fn.restype = ctypes.c_int
    info = Info()
    error = ctypes.create_string_buffer(2048)
    code = info_fn(str(fixture).encode(), ctypes.byref(info), error, len(error))
    if code != 0:
        raise RuntimeError("sion_video_info_v1 a échoué : " + error.value.decode(errors="replace"))
    if info.width == 0 or info.height == 0 or info.duration_ms == 0:
        raise RuntimeError(f"métadonnées invalides : {info.width}x{info.height} {info.duration_ms} ms")

    frames = []

    def callback(_user, frame):
        picture = frame.contents
        if not picture.data:
            raise RuntimeError("trame vidéo sans données")
        frames.append(
            (
                picture.width,
                picture.height,
                picture.stride,
                picture.length,
                picture.timestamp_ms,
                bytes(picture.data[: min(picture.stride, 64)]),
            )
        )
        return 0  # arrête la lecture après la première image

    play_fn = module.sion_video_play_v1
    play_fn.argtypes = [
        ctypes.c_char_p,
        ctypes.POINTER(Options),
        ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.POINTER(VideoFrame)),
        ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_void_p),
        ctypes.c_void_p,
        ctypes.c_char_p,
        ctypes.c_size_t,
    ]
    play_fn.restype = ctypes.c_int
    options = Options(0, info.width, info.height, 0, 0, 0)
    cancel = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_void_p)(lambda _user: 0)
    callback_type = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.POINTER(VideoFrame))
    code = play_fn(
        str(fixture).encode(),
        ctypes.byref(options),
        callback_type(callback),
        cancel,
        None,
        error,
        len(error),
    )
    if code != 0:
        raise RuntimeError("sion_video_play_v1 a échoué : " + error.value.decode(errors="replace"))
    if not frames:
        raise RuntimeError("sion_video_play_v1 n'a livré aucune image")
    width, height, stride, length, timestamp, first = frames[0]
    if width == 0 or height == 0 or stride < width * 4 or length < stride * height:
        raise RuntimeError(f"trame BGRA invalide : {width}x{height} stride={stride} length={length}")
    if not any(first):
        raise RuntimeError("première image BGRA entièrement nulle")
    return {
        "duration_ms": info.duration_ms,
        "width": info.width,
        "height": info.height,
        "audio_streams": info.audio,
        "frames": len(frames),
        "first_frame": {
            "width": width,
            "height": height,
            "stride": stride,
            "length": length,
            "timestamp_ms": timestamp,
        },
    }


def main():
    repository = Path(__file__).resolve().parent.parent
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archive", type=Path, default=repository / f"dist/gpui/sion-gpui-linux-{platform.machine()}.tar.gz")
    parser.add_argument("--fixture", type=Path, default=repository / "crates/sion-video/tests/fixtures/fixture-video-h264.mp4")
    parser.add_argument("--extract-dir", type=Path, help="Extraire ici et garder les fichiers (scratch, conteneur)")
    parser.add_argument("--no-gui", action="store_true", help="Vérifier uniquement l'archive, l'édition de liens et le décodage")
    args = parser.parse_args()
    archive = args.archive.resolve()
    expected = Path(str(archive) + ".sha256").read_text().split()[0]
    with archive.open("rb") as stream:
        actual = hashlib.file_digest(stream, "sha256").hexdigest()
    if expected != actual:
        raise RuntimeError("L'empreinte de l'archive ne correspond pas")
    fixture = args.fixture.resolve()
    if not fixture.is_file():
        raise RuntimeError(f"Fixture de décodage absente : {fixture}")
    destination = repository / "sion-gpui/artifacts/release"
    destination.mkdir(parents=True, exist_ok=True)
    environment = dict(os.environ)
    environment.pop("LD_LIBRARY_PATH", None)

    temporary = None
    if args.extract_dir:
        args.extract_dir.mkdir(parents=True, exist_ok=True)
        root = args.extract_dir
    else:
        temporary = tempfile.TemporaryDirectory(prefix="sion-gpui-package-")
        root = Path(temporary.name)
    try:
        with tarfile.open(archive) as package:
            forbidden = [
                name for name in package.getnames()
                if Path(name).name in {"ffmpeg", "ffprobe", "ffplay"}
            ]
            if forbidden:
                raise RuntimeError("Programme FFmpeg dans l'archive : " + ", ".join(forbidden))
            package.extractall(root, filter="data")
        folder = root / "sion-gpui"
        binary = folder / "sion-gpui"
        linked = subprocess.run(
            ["ldd", str(binary)], env=environment, capture_output=True, text=True, check=True
        ).stdout
        if "not found" in linked:
            raise RuntimeError("Une bibliothèque du paquet est absente :\n" + linked)
        video_module = folder / "sion-gpui-libs/libsion_video.so"
        if not video_module.is_file():
            raise RuntimeError("sion-gpui-libs/libsion_video.so absent du paquet")
        libs = video_module.parent.resolve()
        for trace in FFMPEG_TRACE_FILES:
            if not (libs / trace).is_file():
                raise RuntimeError(f"trace FFmpeg absente du paquet : sion-gpui-libs/{trace}")
        needed, exports, resolved = check_static_module(video_module, libs, environment)
        module = ctypes.CDLL(str(video_module), mode=os.RTLD_NOW | os.RTLD_LOCAL | os.RTLD_DEEPBIND)
        check = module.sion_video_check_v1
        check.argtypes = [ctypes.c_void_p, ctypes.c_size_t]
        check.restype = ctypes.c_int
        error = ctypes.create_string_buffer(2048)
        if check(error, len(error)) != 0:
            raise RuntimeError("Lecteur intégré incompatible : " + error.value.decode(errors="replace"))
        decoded = decode_fixture(module, fixture)
        meme_cadence = hasattr(module, "sion_video_play_vfr_v1")
        forbidden_suffixes = {"webkit", "javascriptcore", "tauri", "wry"}
        for line in linked.splitlines():
            name = line.strip().split(" => ", 1)[0].lower()
            if any(word in name for word in forbidden_suffixes):
                raise RuntimeError(f"Moteur WebView lié : {name}")
            if any(library in name for library in ["libtranscribe", "libggml"]):
                location = line.split(" => ", 1)[1].split(" (", 1)[0].strip()
                if not Path(location).resolve().is_relative_to(folder):
                    raise RuntimeError(f"Le paquet utilise une bibliothèque de compilation : {name}")
        if not args.no_gui:
            subprocess.run([
                sys.executable, str(repository / "build-scripts/check-gpui-ui.py"),
                "--release-login", "--binary", str(binary), "--destination", str(destination),
            ], env=environment, check=True, timeout=60)
        report = {
            "archive": str(archive),
            "sha256": actual,
            "archive_bytes": archive.stat().st_size,
            "binary_bytes": binary.stat().st_size,
            "installed_bytes": sum(file.stat().st_size for file in folder.rglob("*") if file.is_file()),
            "relocated_libraries": True,
            "webview_dependencies": [],
            "integrated_video_module": True,
            "integrated_meme_cadence": meme_cadence,
            "ffmpeg_flavor": "static",
            "module_bytes": video_module.stat().st_size,
            "module_needed": needed,
            "module_exports": sorted(exports),
            "module_ldd_paths": resolved,
            "shipped_libraries": [path.name for path in shipped_libraries(libs)],
            "decode": decoded,
            "empty_profile_window": not args.no_gui,
        }
        (destination / "package.json").write_text(json.dumps(report, indent=2) + "\n")
        print(json.dumps(report, indent=2))
    finally:
        if temporary is not None:
            temporary.cleanup()


if __name__ == "__main__":
    main()
