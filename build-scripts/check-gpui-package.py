#!/usr/bin/env python3
"""Verify the Linux GPUI archive after relocation, using an empty login profile."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import tarfile
import tempfile


def main():
    repository = Path(__file__).resolve().parent.parent
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archive", type=Path, default=repository / f"dist/gpui/sion-gpui-linux-{platform.machine()}.tar.gz")
    parser.add_argument("--no-gui", action="store_true", help="Vérifier uniquement l'archive et l'édition de liens")
    args = parser.parse_args()
    archive = args.archive.resolve()
    expected = Path(str(archive) + ".sha256").read_text().split()[0]
    with archive.open("rb") as stream:
        actual = hashlib.file_digest(stream, "sha256").hexdigest()
    if expected != actual:
        raise RuntimeError("L'empreinte de l'archive ne correspond pas")
    destination = repository / "sion-gpui/artifacts/release"
    destination.mkdir(parents=True, exist_ok=True)
    environment = dict(os.environ)
    environment.pop("LD_LIBRARY_PATH", None)
    with tempfile.TemporaryDirectory(prefix="sion-gpui-package-") as temporary:
        with tarfile.open(archive) as package:
            package.extractall(temporary, filter="data")
        folder = Path(temporary) / "sion-gpui"
        binary = folder / "sion-gpui"
        linked = subprocess.run(["ldd", str(binary)], env=environment, capture_output=True, text=True, check=True).stdout
        if "not found" in linked:
            raise RuntimeError("Une bibliothèque du paquet est absente :\n" + linked)
        video_module = folder / "sion-gpui-libs/libsion_video.so"
        meme_cadence = False
        if video_module.is_file():
            video_linked = subprocess.run(["ldd", str(video_module)], env=environment, capture_output=True, text=True, check=True).stdout
            if "not found" in video_linked:
                raise RuntimeError("Une dépendance du lecteur intégré est absente :\n" + video_linked)
            import ctypes
            module = ctypes.CDLL(str(video_module), mode=os.RTLD_NOW | os.RTLD_LOCAL | os.RTLD_DEEPBIND)
            meme_cadence = hasattr(module, "sion_video_play_vfr_v1")
            check = module.sion_video_check_v1
            check.argtypes = [ctypes.c_void_p, ctypes.c_size_t]
            check.restype = ctypes.c_int
            error = ctypes.create_string_buffer(2048)
            if check(error, len(error)) != 0:
                raise RuntimeError("Lecteur intégré incompatible : " + error.value.decode(errors="replace"))
        forbidden = {"webkit", "javascriptcore", "tauri", "wry"}
        for line in linked.splitlines():
            name = line.strip().split(" => ", 1)[0].lower()
            if any(word in name for word in forbidden):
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
            "archive": str(archive), "sha256": actual,
            "archive_bytes": archive.stat().st_size,
            "binary_bytes": binary.stat().st_size,
            "installed_bytes": sum(file.stat().st_size for file in folder.rglob("*") if file.is_file()),
            "relocated_libraries": True, "webview_dependencies": [],
            "integrated_video_module": video_module.is_file(),
            "integrated_meme_cadence": meme_cadence,
            "empty_profile_window": not args.no_gui,
        }
        (destination / "package.json").write_text(json.dumps(report, indent=2) + "\n")
        print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
