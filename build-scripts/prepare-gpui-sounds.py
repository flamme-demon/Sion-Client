#!/usr/bin/env python3
"""Prepare original Sion MP3 cues as embedded mono 48 kHz signed LE PCM.

The conversion goes through `sion_audio_decode_v1` of the integrated native
module (crates/sion-video), the same FFmpeg the client links. No `ffmpeg`
program is spawned: the source is decoded, bounded to 5 s, downmixed to mono
and resampled to 48 kHz by the module itself.

The generated PCM files are committed under `sion-gpui/assets/sounds/`. Re-running
this script may end a file one partial frame (68 octets) shorter than the old
`ffmpeg -f s16le` command; that tail is inaudible and no test compares the bytes.
"""
import ctypes
import os
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MODULE = Path(os.environ.get(
    "SION_VIDEO_MODULE",
    ROOT / "src-tauri/target/debug/sion-gpui-libs/libsion_video.so",
))


class AudioFrame(ctypes.Structure):
    _fields_ = [
        ("data", ctypes.POINTER(ctypes.c_int16)),
        ("samples", ctypes.c_size_t),
        ("timestamp_ms", ctypes.c_uint64),
    ]


def decode(source, target, max_ms=5000, sample_rate=48000, channels=1):
    if not MODULE.is_file():
        raise SystemExit(f"Module vidéo absent : {MODULE} (lancer run-gpui.sh --build-only)")
    module = ctypes.CDLL(str(MODULE), mode=os.RTLD_NOW | os.RTLD_LOCAL | os.RTLD_DEEPBIND)
    callback_type = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.POINTER(AudioFrame))
    cancel_type = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_void_p)
    chunks = []

    def collect(_user, frame):
        picture = frame.contents
        chunks.append(ctypes.string_at(picture.data, picture.samples * 2))
        return 1

    decode_fn = module.sion_audio_decode_v1
    decode_fn.argtypes = [
        ctypes.c_char_p,
        ctypes.c_uint64,
        ctypes.c_uint32,
        ctypes.c_uint32,
        ctypes.c_uint32,
        callback_type,
        cancel_type,
        ctypes.c_void_p,
        ctypes.c_char_p,
        ctypes.c_size_t,
    ]
    decode_fn.restype = ctypes.c_int
    error = ctypes.create_string_buffer(2048)
    code = decode_fn(
        str(source).encode(),
        0,
        max_ms,
        channels,
        sample_rate,
        callback_type(collect),
        cancel_type(lambda _user: 0),
        None,
        error,
        len(error),
    )
    if code != 0:
        raise SystemExit(f"{source.name} : {error.value.decode(errors='replace')}")
    target.write_bytes(b"".join(chunks))
    return target.stat().st_size


def main():
    destination = ROOT / "sion-gpui/assets/sounds"
    destination.mkdir(exist_ok=True)
    for source in sorted((ROOT / "src/assets/sounds").glob("*.mp3")):
        target = destination / f"{source.stem}.pcm"
        size = decode(source, target)
        print(f"{target.name}: {size} octets")


if __name__ == "__main__":
    main()
