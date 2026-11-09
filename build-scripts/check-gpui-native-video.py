#!/usr/bin/env python3
"""Verify actual GPUI/LiveKit + isolated decoder pixels, PCM, seek and loops.

Local generated media only: no window, profile, network or audio device.
Run inside the usual limited build scope. Artifacts are kept for review.
"""
import argparse
import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parent.parent


def run(*args):
    result = subprocess.run(list(map(str, args)), capture_output=True, timeout=60)
    assert result.returncode == 0, result.stderr.decode(errors="replace")
    return result.stdout


def fnv(data):
    value = 0xcbf29ce484222325
    for byte in data:
        value = ((value ^ byte) * 0x100000001b3) & 0xffffffffffffffff
    return f"{value:016x}"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", type=Path, default=ROOT / "src-tauri/target/debug/sion-gpui")
    parser.add_argument("--library", type=Path, default=ROOT / "src-tauri/target/debug/libsion_video.so")
    parser.add_argument("--output", type=Path, default=ROOT / "sion-gpui/artifacts/video-native")
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    ffmpeg = ["/usr/bin/ffmpeg", "-v", "error", "-nostdin", "-threads", "1", "-filter_threads", "1"]
    fixtures = [
        ("h264", "mp4", ["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"]),
        ("hevc", "mkv", ["-c:v", "libx265", "-preset", "ultrafast", "-x265-params", "pools=none:frame-threads=1:log-level=error", "-pix_fmt", "yuv420p"]),
        ("vp9", "webm", ["-c:v", "libvpx-vp9", "-deadline", "realtime", "-cpu-used", "8"]),
        ("av1", "mkv", ["-c:v", "libaom-av1", "-cpu-used", "8", "-row-mt", "0"]),
        ("ffv1", "mkv", ["-c:v", "ffv1"]),
    ]
    report = {}

    def inspect(path, *options):
        result = json.loads(run(args.binary, f"--check-video-playback={path}", f"--check-video-plugin={args.library}", *options))
        assert result["native_voice_linked"], "Test must include the actual native voice engine"
        return result

    def compare(name, path, *, offset=0, blur=False, fps=12):
        options = [f"--video-fps={fps}"] + ([f"--video-offset-ms={offset}"] if offset else []) + (["--video-blur"] if blur else [])
        decoded = inspect(path, *options)
        assert decoded["frames"], f"{name}: no decoded image"
        width, height = decoded["frames"][0]["width"], decoded["frames"][0]["height"]
        filters = (f"fps={fps}," if fps else "") + f"scale={width}:{height}" + (",gblur=sigma=12" if blur else "")
        reference = run(*ffmpeg, *(["-ss", str(offset / 1000)] if offset else []), "-i", path, "-an", "-vf", filters, "-fps_mode", "passthrough", "-pix_fmt", "bgra", "-f", "rawvideo", "pipe:1")
        size = width * height * 4
        assert len(reference) % size == 0
        expected = [fnv(reference[i:i+size]) for i in range(0, len(reference), size)]
        actual = [frame["hash"] for frame in decoded["frames"]]
        assert actual == expected, f"{name}: pixel mismatch ({len(actual)} vs {len(expected)})"
        points = [f["pts"] for f in decoded["frames"]]
        assert points and points == sorted(set(points)), (name, points)
        assert abs(points[0] - offset) <= 84, (name, points[0], offset)
        report[name] = decoded
        print(f"OK {name}: {len(actual)} images BGRA identiques à FFmpeg, PTS croissants", flush=True)

    for codec, extension, options in fixtures:
        path = args.output / f"fixture-{codec}.{extension}"
        run(*ffmpeg, "-f", "lavfi", "-i", "testsrc2=size=160x96:rate=24", "-t", "1", *options, "-threads", "1", "-y", path)
        compare(codec, path)
    path = args.output / "fixture-h264.mp4"
    compare("seek-500ms", path, offset=500)
    tail=inspect(path,"--video-offset-ms=999")
    assert len(tail["frames"])==1 and tail["frames"][0]["hash"]==report["h264"]["frames"][-1]["hash"],tail
    report["seek-last-millisecond"]=tail
    print("OK recherche à la dernière milliseconde : dernière image conservée",flush=True)
    slow=args.output / "fixture-slow-tail.mkv"
    run(*ffmpeg,"-f","lavfi","-i","testsrc2=size=160x96:rate=1","-t","2","-c:v","ffv1","-threads","1","-y",slow)
    slow_full=inspect(slow)
    slow_tail=inspect(slow,"--video-offset-ms=1999")
    assert len(slow_tail["frames"])==1 and slow_tail["frames"][0]["hash"]==slow_full["frames"][-1]["hash"],slow_tail
    report["slow-video-last-millisecond"]=slow_tail
    print("OK vidéo à 1 image/s : dernière image conservée après recherche",flush=True)
    compare("blur", path, blur=True)
    compare("original-cadence", path, fps=0)
    assert len(report["original-cadence"]["frames"]) == 24
    from PIL import Image, ImageDraw
    gif = args.output / "fixture-transparent-vfr.gif"
    images = []
    for x in (5, 45, 85):
        frame = Image.new("RGBA", (160, 96))
        ImageDraw.Draw(frame).ellipse((x, 12, x+40, 65), fill=(230, 50, 120, 255))
        images.append(frame)
    images[0].save(gif, save_all=True, append_images=images[1:], duration=[120, 600, 200], loop=0, disposal=2)
    compare("transparent-vfr-gif", gif, fps=0)
    assert [f["pts"] for f in report["transparent-vfr-gif"]["frames"]] == [0, 120, 720]
    for rotation in (90, 180, 270):
        rotated = args.output / f"fixture-rotation-{rotation}.mp4"
        run(*ffmpeg, "-i", path, "-c", "copy", "-metadata:s:v:0", f"rotate={rotation}", "-y", rotated)
        compare(f"rotation-{rotation}", rotated)
    loop = inspect(path, "--video-loop", "--video-frames=36")
    assert len(loop["frames"]) == 36
    assert [f["hash"] for f in loop["frames"][:12]] == [f["hash"] for f in loop["frames"][12:24]]
    points = [f["pts"] for f in loop["frames"]]
    assert points == sorted(set(points)) and 2900 < points[-1] < 3000
    report["loop-and-cancel"] = loop
    print("OK boucle et arrêt du callback : 36 images, 3 boucles, horodatage continu", flush=True)
    short = args.output / "fixture-short-loop.mkv"
    run(*ffmpeg, "-f", "lavfi", "-i", "testsrc2=size=160x96:rate=24", "-frames:v", "7", "-c:v", "ffv1", "-threads", "1", "-y", short)
    decoded = inspect(short, "--video-loop", "--video-frames=36")
    reference = run(*ffmpeg, "-stream_loop", "-1", "-i", short, "-an", "-vf", "fps=12,scale=160:96", "-frames:v", "36", "-pix_fmt", "bgra", "-f", "rawvideo", "pipe:1")
    size = 160 * 96 * 4
    actual = [f["hash"] for f in decoded["frames"]]
    expected = [fnv(reference[i:i+size]) for i in range(0,len(reference),size)]
    assert actual == expected, ("Short loop cadence drift",[(i,a,e) for i,(a,e) in enumerate(zip(actual,expected)) if a!=e][:4])
    report["fractional-loop"] = decoded
    print("OK boucle de 7 images : cadence/pixels identiques au lecteur continu, sans arrondi par boucle", flush=True)

    audio = args.output / "fixture-audio.m4a"
    run(*ffmpeg, "-f", "lavfi", "-i", "sine=frequency=523:sample_rate=44100", "-t", "1", "-c:a", "aac", "-threads", "1", "-y", audio)
    for offset in (0, 500):
        decoded = inspect(audio, "--video-audio", f"--video-offset-ms={offset}")
        reference = run(*ffmpeg, *(["-ss", str(offset/1000)] if offset else []), "-i", audio, "-vn", "-f", "s16le", "-ar", "48000", "-ac", "2", "pipe:1")
        assert decoded["audio_samples"] == len(reference) // 2, (decoded, len(reference))
        assert decoded["audio_hash"] == fnv(reference), "PCM mismatch"
        report[f"audio-{offset}ms"] = decoded
        print(f"OK audio {offset} ms : PCM stéréo 48 kHz identique, aucune sortie sonore", flush=True)

    delayed = args.output / "fixture-delayed-audio.mkv"
    run(*ffmpeg, "-f", "lavfi", "-i", "testsrc2=size=160x96:rate=24", "-itsoffset", "0.25", "-f", "lavfi", "-i", "sine=frequency=523:sample_rate=48000", "-t", "1", "-c:v", "ffv1", "-c:a", "pcm_s16le", "-threads", "1", "-y", delayed)
    for offset in (0, 100):
        decoded = inspect(delayed, "--video-audio", f"--video-offset-ms={offset}")
        reference = run(*ffmpeg, *(["-ss", str(offset/1000)] if offset else []), "-i", delayed, "-vn", "-af", "aresample=48000:async=1:first_pts=0", "-f", "s16le", "-ar", "48000", "-ac", "2", "pipe:1")
        assert decoded["audio_samples"] == len(reference)//2, ("delayed", offset, decoded["audio_samples"],len(reference)//2)
        assert decoded["audio_hash"] == fnv(reference), "Initial audio delay lost"
        report[f"audio-delay-{offset}ms"] = decoded
        print(f"OK audio décalé, lecture à {offset} ms : silence initial et PCM identiques", flush=True)

    invalid = args.output / "invalid.bin"
    invalid.write_bytes(b"Not a media file\n")
    failed = subprocess.run([str(args.binary), f"--check-video-playback={invalid}", f"--check-video-plugin={args.library}"], capture_output=True, timeout=10)
    assert failed.returncode == 2 and b"Native media" in failed.stderr
    report["invalid-file-rejected"] = True
    (args.output / "playback-checks.json").write_text(json.dumps(report, indent=2) + "\n")
    print("OK fichier invalide rejeté sans crash", flush=True)


if __name__ == "__main__":
    main()
