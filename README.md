<p align="center">
  <img src="src-tauri/icons/icon.png" alt="Sion logo" width="128">
</p>

# Sion Client

A TeamSpeak-like voice and text client built on the [Matrix](https://matrix.org/) protocol with [LiveKit](https://livekit.io/) for real-time audio/video — on Linux, Windows and Android.

> **Current release:** [Sion Client 2.0.0](https://github.com/flamme-demon/Sion-Client/releases/tag/v2.0.0), for Linux (AppImage), Windows (installer) and Android (APK). See the [release notes](docs/release-notes-2.0.0.md) for the major changes since 1.6.4. Supported upgrades start at **2.0.0-beta.6**. The 1.x session/key-store migration has been retired; current native sessions and encryption keys use the Rust core's stores. The 1.x maintenance branch is `release/1.6`.

![A Sion space: text and voice channels with who is talking, the chat, and the soundboard docked on the right](docs/screenshots/en/hero.png)

## Features

**Voice**
- **Voice channels** — native LiveKit/WebRTC engine in Rust, outside the webview; push-to-talk or open mic, mute/deafen visible in every channel's sidebar
- **Noise suppression** — RNNoise inside WebRTC's capture pipeline, alongside echo cancellation and automatic gain
- **Screen sharing** with a dedicated viewer, system-audio capture, a native cursor overlay, and received video that can be hidden to save data and battery
- **Soundboard & memeboard** — shared server-wide sounds and video memes, played to everyone in the call; per-sound category, emoji, hotkey and gain, in-app trimmer, URL import (yt-dlp)
- **Generated voices** — clone a voice from a short reference clip and make it say anything, entirely locally (audio.cpp / ggml, Vulkan-accelerated; engine and models downloaded on demand)
- **Meeting transcription** — consent-based, each participant transcribing their own mic locally (whisper.cpp / Parakeet v3); live panel, history, and meeting minutes generated locally (llama.cpp)
- **Voice & event sounds** — join/leave/timeout cues, poke and kick notifications

**Text**
- Markdown, replies, reactions, edits, polls, pinned messages, file attachments, link previews
- Video and audio playback in chat (FFmpeg linked statically into the desktop client)
- Unread tracking with a "new messages" marker; desktop notifications (with inline reply on KDE)

**Security & accounts**
- **End-to-end encryption** for text and voice: [matrix-rust-sdk](https://github.com/matrix-org/matrix-rust-sdk) crypto + LiveKit E2EE, keys distributed over MatrixRTC
- **Device verification** by QR code, emoji comparison or recovery key
- **Room creation in Spaces** — text or voice, common or invitation-only, with an explicit end-to-end encryption option
- **Phone sign-in by QR code** — on the PC, *Account → Connect a phone*; the phone scans it and signs in without typing anything (single-use `m.login.token`, 2 minutes)

**Android**
- The same client on phones: native voice (Rust), push-to-talk, soundboard and memeboard, screen shares
- **Push notifications without Google services** — Sion keeps its own connection to an [ntfy](https://ntfy.sh/) server (Matrix push gateway); notifications arrive with the app closed, and can be answered inline

**Everything else**
- Integrated updates with release notes, downloaded/total size and percentage progress
- Customizable layout: dockable/floating panels, themes and accent colour, exportable profiles (`.sionprofil`)
- Global keyboard shortcuts (mute/deafen/soundboard), including AZERTY keys
- Admin panel for [Continuwuity](https://github.com/continuwuation/continuwuity) (pending users, registration tokens, server stats and actions)
- French (default) and English

## A closer look

<table>
<tr>
<td width="50%" valign="top">
<img src="docs/screenshots/en/memeboard.png" alt="Memeboard panel with video meme thumbnails">
<br><b>Memeboard</b> — video memes with thumbnails, categories and a "Top" tab, played to the whole call. The soundboard works the same way for short sounds, with an emoji, a hotkey and a gain per sound.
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
<br><b>Make it yours</b> — dark, light and AMOLED themes, accent colours, JSON themes to import and share, and a background image for each panel.
</td>
</tr>
</table>

The screenshots show a fictional community; the same ones in French (the default language) are in [docs/screenshots/fr](docs/screenshots/fr). They are generated from the client's debug preview, without any Matrix account: `python3 build-scripts/capture-readme-screenshots.py`.

## Stack

| Layer | Technology |
|-------|-----------|
| Runtime | [Bun](https://bun.sh/) 1.4+ |
| Frontend | React 19.3, TypeScript 6.0, Vite 8.3, Tailwind CSS v4, Zustand 5 |
| Desktop app | `sion-gpui`: native Rust UI on [GPUI](https://www.gpui.rs/) (Linux, Windows) |
| Android app | [Tauri 2](https://tauri.app/) with the Android WebView and the React frontend. The Tauri desktop client was archived in December 2026 |
| Matrix | Native Rust core `sion-matrix` on [matrix-sdk](https://crates.io/crates/matrix-sdk) 0.19 (sync, crypto, verification, MatrixRTC). matrix-js-sdk supports the browser/development alternative |
| Voice/Video | LiveKit Rust SDK (`livekit` + a patched `webrtc-sys`), native audio device and RNNoise |
| i18n | react-i18next 18, i18next 27 |

## Project Structure

```
sion-gpui/               # desktop client (GPUI): UI, voice, video, updates
src/                     # React UI of the Android app
├── services/            # matrixCore.ts (bridge to the Rust core), push, updates…
├── stores/              # Zustand stores
├── components/          # layout, sidebar, chat, admin, qr…
└── pages/               # login
src-tauri/
├── src/                 # Android Tauri app: commands, native voice (voice_engine.rs),
│                        #   media server, notifications, JNI glue
├── sion-matrix/         # Rust Matrix core (matrix-sdk), shared with sion-gpui: rooms,
│                        #   timelines, verification, MatrixRTC voice membership and keys
├── native-audio/        # RNNoise and audio processing for WebRTC capture
├── camera-effects/      # camera background blur and replacement (shared)
└── gen/android/         # Android project (Kotlin services, Gradle)
crates/                  # sion-video (FFmpeg module), sion-asr, sion-inference
build-scripts/           # run, build and release scripts (see below)
docs/                    # plans and release notes
```

## Prerequisites

- [Bun](https://bun.sh/) ≥ 1.4 and [Rust](https://rustup.rs/) stable (≥ 1.96, required by matrix-sdk)
- clang ≥ 21 on Linux (the prebuilt libwebrtc ships a hermetic libc++), CMake + Ninja
- Python ≥ 3.11 and git (patched dependencies are generated by `build-scripts/vendor-patches.py`)
- Android: SDK, NDK 30.0.16248370, JDK 17 and the `aarch64-linux-android` Rust target
- A Matrix homeserver (tested with [Continuwuity](https://github.com/continuwuation/continuwuity)) and a LiveKit server with its MatrixRTC token service (`/sfu/get`)
- Optional, downloaded in-app by the desktop client when needed: yt-dlp, audio.cpp models

## Development

```bash
bun install
python3 build-scripts/vendor-patches.py ensure   # patched crates (vendor/, not tracked);
                                     #   the build scripts and .githooks rerun it
./build-scripts/run-gpui.sh          # desktop client (Linux), debug build
./build-scripts/run-gpui.sh --check  # type-check every target, no linking
./build-scripts/build-android.sh debug   # "Sion Dev" APK, installed next to the released app
```

## Testing

```bash
bunx tsc -b                          # typecheck (the root tsconfig is a solution file:
                                     #   `tsc --noEmit` against it checks nothing)
bun run lint
bun run code:check                   # unused frontend files, exports and dependencies
bun run test                         # vitest
./build-scripts/run-gpui.sh --test   # desktop client tests (one thread: shared audio state)
cd src-tauri && cargo test -j4       # Android app's Rust code, on the host
cd src-tauri && cargo test -j4 -p sion-matrix   # Matrix core
```

Integration tests of the Matrix core (`src-tauri/sion-matrix/tests/`) run against a disposable local Continuwuity server and are ignored by default; each file explains how to run it.

CI runs these checks on every push and PR to `main` (`.github/workflows/ci.yml`), and the Matrix core tests whenever the core changes (`matrix-rust.yml`). To run the same gate before each push, enable the versioned hook once per clone:

```bash
git config core.hooksPath .githooks
```

## Build

```bash
./build-scripts/package-gpui.sh            # Linux archive, static FFmpeg (then package-gpui-appimage.sh)
./build-scripts/build-android.sh build     # Android release APK → build-apps/
```

On Windows, `build-scripts\package-gpui.ps1` builds `sion-gpui.exe` and assembles the package around the video module cross-built from Linux (`build-gpui-video-win.sh`); `package-gpui-installer.sh` turns it into the NSIS installer.

The Android release APK must be signed with the key of the published versions, or Android refuses to install it over them: `build-scripts/verifier-cle-android.sh` checks a keystore (password, alias, certificate) without building anything.

### Releases (CI)

Pushing a `v*.*.*` tag triggers the **Release** workflow: Linux AppImage, Windows installer and signed Android APK are built in parallel and published as a GitHub Release (a pre-release when the tag has a suffix such as `-beta.4`). Release notes come from `docs/release-notes-<version>.md`. The Android job needs the `ANDROID_KEYSTORE_BASE64` and `ANDROID_KEYSTORE_PASSWORD` secrets (plus `ANDROID_KEY_PASSWORD` if the key has its own); the manual **Vérifier la clé Android** workflow checks them in a minute.

Manual Release runs build the selected branch or existing tag without publishing
by default. Enable `publish` to publish an existing tag. A stable release requires
successful Linux, Windows and Android builds.

## Architecture

- A voice channel is a Matrix room; being in its call is a MatrixRTC membership (`org.matrix.msc3401.call.member`), published and renewed by the Rust core, which also distributes the per-call media keys as encrypted to-device messages
- Joining = OpenID token → LiveKit token service (`/sfu/get`) → native LiveKit connection; audio never goes through the webview
- The UI talks to the Rust core through Tauri commands and events (`src/services/matrixCore.ts`); media are served to the webview by the core (`sion-media://`), decrypted on the fly
- Participant list = MatrixRTC memberships merged with LiveKit participants, per device (phone and PC can be in the same call)

## License

See [CONTRIBUTING.md](CONTRIBUTING.md) for contribution checks and the English code-comment convention.

Sion is free software, licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

at your option. Forks and derivative works — including commercial ones — are
welcome, as long as the copyright notice is kept.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in Sion shall be dual-licensed as above, without any additional
terms or conditions.
