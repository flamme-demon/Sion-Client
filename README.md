<p align="center">
  <img src="src-tauri/icons/icon.png" alt="Sion logo" width="128">
</p>

# Sion Client

A TeamSpeak-like voice and text client built on the [Matrix](https://matrix.org/) protocol, with [LiveKit](https://livekit.io/) for real-time audio and video. Native on Linux and Windows, with an Android app.

> **Current release:** [Sion 3.0.0](https://github.com/flamme-demon/Sion-Client/releases/tag/v3.0.0) for Linux (AppImage), Windows (installer) and Android (APK). The [release notes](docs/release-notes-3.0.0.md) list what changed since 2.0.2.
>
> **Upgrading:** from 2.0 on a computer, 3.0 replaces the old application and takes over its session and settings at first launch. Upgrades are supported from **2.0.0-beta.6** on. The former Tauri desktop client is kept in the branch [`archive/tauri-2.0.2`](https://github.com/flamme-demon/Sion-Client/tree/archive/tauri-2.0.2), the 1.x client in [`release/1.6`](https://github.com/flamme-demon/Sion-Client/tree/release/1.6).

![A Sion space: text and voice channels with who is talking, the chat, and the soundboard docked on the right](docs/screenshots/en/hero.png)

## Features

**Voice and video**
- **Voice channels** — LiveKit/WebRTC engine in Rust; open mic or push-to-talk, with mute and deafen shown next to each name in the channel list
- **Clean sound** — RNNoise noise suppression, echo cancellation and automatic gain in the capture pipeline
- **Screen sharing** with system audio, hardware encoding when available, and viewers' cursors drawn on the shared screen; a received video can be hidden to save data
- **Webcam** with background blur or replacement, filters and accessories, all processed on your machine
- **Soundboard and memeboard** — sounds and short video memes shared by the whole space and played to everyone in the call; category, emoji, hotkey and gain per sound, visual trimmer, import from a link (yt-dlp)
- **Generated voices** — clone a voice from a short clip and make it say anything, entirely on your machine (audio.cpp)
- **Meeting transcription** — each participant chooses whether to be transcribed, and their own microphone is transcribed locally (whisper.cpp or Parakeet v3); history, and minutes written by a local model (llama.cpp)

**Text**
- Markdown, replies, reactions, edits, polls, pinned messages, albums, files, GIFs, link previews and coloured code blocks
- **Matrix threads** on the desktop client, inside the conversation or apart, with unread counts per thread
- Video and audio playback in the chat, without any external player
- "New messages" marker, and a download centre with its history

**Security and accounts**
- **End-to-end encryption** for text and voice: [matrix-rust-sdk](https://github.com/matrix-org/matrix-rust-sdk) crypto and LiveKit E2EE, with keys distributed over MatrixRTC
- **Device verification** by QR code, emoji comparison or recovery key
- **Sign-in by QR code, both ways** — a computer signs in by being scanned from the phone, and the other way round
- **Invitations** — [join.sionchat.fr](https://join.sionchat.fr) links to a room or a space, and single-use links to create an account; Sion also opens `matrix:` and matrix.to links

**Android**
- Native voice (same Rust engine), push-to-talk, soundboard and memeboard, screen shares received from others
- **Push notifications without Google services** — Sion keeps its own connection to an [ntfy](https://ntfy.sh/) server; notifications arrive with the app closed and can be answered inline
- Receives pictures, videos, contacts and links from the Android "Share" menu

**Everything else**
- Dockable and floating panels, themes, accent colours and panel backgrounds; the whole profile exports to a `.sionprofil` file
- Global keyboard shortcuts for mute, deafen, sounds and memes (desktop portal on Linux, native on Windows)
- Signed updates installed from the application, with their release notes
- Administration panel for [Continuwuity](https://github.com/continuwuation/continuwuity): pending accounts, registration tokens, roles, rooms and spaces
- French and English, following the language of the system

**Not there yet:** system notifications on Windows (Linux has them, with inline reply where the desktop supports it), threads on Android, and macOS.

## Performance

The desktop client has no embedded browser: the interface is drawn by the GPU from native Rust code. In a voice call, with the animated background running:

| | 2.0 (webview) | 3.0 (native) |
|---|---|---|
| Memory (PSS) | about 805 MB | **about 215 MB** |
| Processor, share of one core | about 34 % | **13 to 19 %** |
| GPU load / video memory | not measured | about 0.5 % / 100 MB |

- **No growth over time**: memory stayed flat over a 27-hour session with voice calls.
- **Idle when hidden**: the animated background stops when the window is minimised, on another virtual desktop, or when the screen is locked.
- **Muted means closed**: when you join a call muted, the microphone is not read until you unmute.

<sub>Measured on Linux (16-core AMD desktop) with real accounts and optimised development builds: 2.0 on 27 September 2026 over 10 minutes, 3.0 on 29 December 2026 over samples of 25 and 40 seconds, microphone open. The calls were not identical, so read these as orders of magnitude. 13 % of one core is less than 1 % of that machine.</sub>

## A closer look

<table>
<tr>
<td width="50%" valign="top">
<img src="docs/screenshots/en/memeboard.png" alt="Memeboard panel with video meme thumbnails">
<br><b>Memeboard</b> — video memes with thumbnails, categories and a "Top" tab, played to the whole call. The soundboard works the same way for short sounds. Any sound or meme can have its own global hotkey.
</td>
<td width="50%" valign="top">
<img src="docs/screenshots/en/voices.png" alt="Generated voices tab of the soundboard">
<br><b>Generated voices</b> — pick a voice and type what it should say. Speech is synthesized on your machine from a short reference clip (Chatterbox, Qwen3-TTS, Higgs Audio); add your own voice from a local file.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="docs/screenshots/en/transcript.png" alt="Live transcription panel during a call">
<br><b>Live transcription</b> — nobody is transcribed without consent: each participant turns on "My voice transcribed" and their own microphone is transcribed locally (whisper.cpp or Parakeet v3). The panel shows who speaks, in real time.
</td>
<td width="50%" valign="top">
<img src="docs/screenshots/en/minutes.png" alt="Meeting minutes generated from a transcript">
<br><b>Meeting minutes</b> — every session is kept in the history; a local model (llama.cpp) writes the minutes: decisions and actions per person. Copy them or export the session as Markdown; each participant can withdraw their part.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="docs/screenshots/en/share.png" alt="Screen sharing options with advanced settings open">
<br><b>Screen sharing options</b> — automatic quality (up to 1440p at 30 fps, adaptive bitrate) or your own resolution and frame rate, a video encoder choice (hardware first, H.264 so everyone can decode), system audio, and viewers' cursors and clicks shown on your screen.
</td>
<td width="50%" valign="top">
<img src="docs/screenshots/en/appearance.png" alt="Appearance settings with themes and accent colours">
<br><b>Make it yours</b> — dark, light and AMOLED themes, accent colours, JSON themes to import and share, and a still or animated background for each panel. Settings open in their own window, with a search field.
</td>
</tr>
</table>

The screenshots show a fictional community; the same ones in French are in [docs/screenshots/fr](docs/screenshots/fr). They are generated from the client's debug preview, without any Matrix account: `python3 build-scripts/capture-readme-screenshots.py`.

## Stack

| Layer | Technology |
|-------|-----------|
| Desktop client | `sion-gpui`: native Rust interface on [GPUI](https://www.gpui.rs/), for Linux and Windows. No webview |
| Android app | [Tauri 2](https://tauri.app/) and Kotlin around the same Rust core; interface in React 19, TypeScript, Tailwind CSS 4 and Zustand, built with Vite and [Bun](https://bun.sh/) |
| Matrix | `sion-matrix`, shared by both: [matrix-sdk](https://crates.io/crates/matrix-sdk) 0.20 (sync, encryption, verification, MatrixRTC) |
| Voice and video | [LiveKit Rust SDK](https://github.com/livekit/rust-sdks) 0.13 with a patched `webrtc-sys`, native audio devices, RNNoise |
| Media | FFmpeg 9 linked statically into the desktop video module; no `ffmpeg` program is needed |
| Local AI | whisper.cpp or Parakeet v3 (speech), llama.cpp (minutes), audio.cpp (voices); models are downloaded on demand by the desktop client |
| Languages | one catalogue shared by both clients (`public/locales`) |

## Project structure

```
sion-gpui/               # desktop client: interface, voice, video, updates
src/                     # React interface of the Android app
src-tauri/
├── src/                 # Android app in Rust: commands, voice, media, JNI
├── gen/android/         # Android project (Kotlin services, Gradle)
├── sion-matrix/         # Matrix core, shared with sion-gpui: rooms, timelines,
│                        #   verification, voice membership and keys
├── native-audio/        # RNNoise and audio processing (shared)
└── camera-effects/      # webcam background, filters, accessories (shared)
crates/                  # sion-video (FFmpeg module), sion-asr (speech),
                         #   sion-inference (minutes and generated voices)
vendor-patches/          # Sion's patches to its dependencies (see CONTRIBUTING.md)
public/                  # translations, fonts and logo
web/join/                # join.sionchat.fr, the invitation page
server/                  # optional additions for a Continuwuity server
build-scripts/           # run, check, build and release scripts
docs/                    # release notes, plans and measurements (mostly in French)
```

## Prerequisites

- [Rust](https://rustup.rs/) through rustup: the desktop client pins its toolchain (`sion-gpui/rust-toolchain.toml`); the Android app needs stable ≥ 1.96
- Python ≥ 3.11 and git (patched dependencies are generated by `build-scripts/vendor-patches.py`)
- Linux: clang ≥ 21 (the prebuilt libwebrtc ships a hermetic libc++), and nasm, meson, ninja and CMake for the static FFmpeg, built once on the first run. The exact packages are listed in `.github/workflows/ci.yml`
- Android: [Bun](https://bun.sh/) ≥ 1.4, the Android SDK, NDK 30.0.16248370, JDK 17 and the `aarch64-linux-android` Rust target
- To use the client: a Matrix homeserver (tested with [Continuwuity](https://github.com/continuwuation/continuwuity)) and a LiveKit server with its MatrixRTC token service

## Development

```bash
./build-scripts/run-gpui.sh          # build and start the desktop client (Linux)
./build-scripts/run-gpui.sh --check  # type-check every target, no linking

bun install                          # Android app and its tests
./build-scripts/build-android.sh debug   # "Sion Dev" APK, installed next to the released app
```

These scripts first generate the patched crates (`vendor/`, not tracked). Before calling cargo directly or opening the project in an IDE, run `python3 build-scripts/vendor-patches.py ensure`.

## Testing

```bash
bunx tsc -b                          # typecheck (the root tsconfig is a solution file:
                                     #   `tsc --noEmit` against it checks nothing)
bun run lint
bun run code:check                   # unused front-end files, exports and dependencies
bun run test                         # vitest
./build-scripts/run-gpui.sh --test   # desktop client tests (one thread: shared audio state)
cd src-tauri && cargo test -j4       # Android app's Rust code, on the host
cd src-tauri && cargo test -j4 -p sion-matrix   # Matrix core
python3 build-scripts/check-gpui-translations.py   # every key used by the desktop client exists
```

Integration tests of the Matrix core (`src-tauri/sion-matrix/tests/`) run against a disposable local Continuwuity server and are ignored by default; each file explains how to run it.

The `check-gpui-*.py` scripts drive the real desktop client on a private virtual display, through `build-scripts/run-gpui-headless.py`.

CI runs the tests and builds the Linux package on every push and PR to `main` (`.github/workflows/ci.yml`), and compiles the Matrix core on Windows when it changes (`matrix-rust.yml`). To run the same gate before each push, enable the versioned hook once per clone:

```bash
git config core.hooksPath .githooks
```

## Build

```bash
./build-scripts/package-gpui.sh            # Linux archive, static FFmpeg
./build-scripts/package-gpui-appimage.sh   # AppImage made from that archive
./build-scripts/build-android.sh build     # Android release APK → build-apps/
```

On Windows, `build-scripts\package-gpui.ps1` builds `sion-gpui.exe` and assembles the package around the video module cross-built from Linux (`build-gpui-video-win.sh`); `package-gpui-installer.sh` turns it into the NSIS installer.

The Android release APK must be signed with the key of the published versions, or Android refuses to install it over them: `build-scripts/verifier-cle-android.sh` checks a keystore (password, alias, certificate) without building anything.

### Releases (CI)

Pushing a `v*.*.*` tag triggers the **Release** workflow: the Linux AppImage, the Windows installer and the signed Android APK are built in parallel, then published as a GitHub Release with their update signatures and `updater.json`. A tag with a suffix such as `-beta.4` gives a pre-release. A stable release is only published when all three builds succeed. Release notes come from `docs/release-notes-<version>.md`.

Started by hand, the workflow builds the chosen branch or tag without publishing, unless `publish` is enabled.

| Secret | Used for |
|---|---|
| `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD` | signing the APK (`ANDROID_KEY_PASSWORD` too if the key has its own); the manual **Vérifier la clé Android** workflow checks them in a minute |
| `TAURI_SIGNING_PRIVATE_KEY` | signing the desktop packages for in-app updates |
| `KLIPY_API_KEY` | GIF search; without it, the clients have no GIFs |

## Architecture

- **One Rust core, two interfaces.** `sion-matrix` holds the session, the rooms, the encryption and the voice membership. The desktop client calls it directly; the Android interface goes through Tauri commands and events (`src/services/matrixCore.ts`).
- **A voice channel is a Matrix room.** Being in its call is a MatrixRTC membership (`org.matrix.msc3401.call.member`), published and renewed by the core, which also sends the media keys of the call as encrypted to-device messages.
- **Joining a call**: an OpenID token from the homeserver is exchanged for a LiveKit token at the token service (`/sfu/get`, or `/get_token`), then the Rust engine connects to LiveKit. On Android too, audio never goes through the webview.
- **The participant list** merges the MatrixRTC memberships with the LiveKit participants, per device: a phone and a computer can be in the same call with the same account.
- **Media are decrypted by the core**, never by the interface. On Android, the core serves them to the webview locally.
- **Transcription, minutes and generated voices run on the user's computer**; only the resulting text or sound is shared.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for the checks to run, the patched dependencies and the comment convention.

## License

Sion is free software, licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

at your option. Forks and derivative works — including commercial ones — are
welcome, as long as the copyright notice is kept.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in Sion shall be dual-licensed as above, without any additional
terms or conditions.
