# Fedora Offline Dictation

A Fedora desktop dictation app built with Rust, GTK4/libadwaita, PipeWire, and local Whisper or Cohere Transcribe 2 inference. It can download verified models once, then transcribes offline. A portal-provided global shortcut can start/stop dictation from other apps and auto-paste the result; recordings and speech stay on this device.

## Requirements

- Fedora Workstation with a running PipeWire session and a working microphone.
- Rust and Cargo 1.88 or newer.
- GTK4 and libadwaita development files, PipeWire development files, CMake, a C/C++ toolchain, and Clang development files for the local inference bindings.
- Internet access for an initial model download, or a compatible local `whisper.cpp` `.bin` or Cohere `transcribe.cpp` `.gguf` model file.
- A Fedora desktop portal backend with GlobalShortcuts and RemoteDesktop support for global control and auto-paste; clipboard copy remains available without those portal interfaces.

Install the Fedora build prerequisites:

```sh
sudo dnf install rust cargo rustfmt gcc-c++ cmake clang-devel pkgconf-pkg-config gtk4-devel libadwaita-devel pipewire-devel gstreamer1-plugins-good
```

## Build and run

From the project directory:

```sh
cargo fmt --check
cargo test
cargo build --release --bins
```

For global shortcuts, install the built binary and desktop entry so the portal can associate the app with its desktop ID, then launch it:

```sh
install -Dm0755 target/release/fedora-offline-dictation "$HOME/.local/bin/fedora-offline-dictation"
install -Dm0755 target/release/cohere-transcriber "$HOME/.local/bin/cohere-transcriber"
install -Dm0644 data/io.github.whisprclone.LocalDictation.desktop "$HOME/.local/share/applications/io.github.whisprclone.LocalDictation.desktop"
"$HOME/.local/bin/fedora-offline-dictation"
```

After building both binaries with `cargo build --release --bins`, `cargo run --release` starts the app directly. A recent portal backend may refuse global shortcut registration unless the matching desktop entry is installed.

Choose a model from the download selector. **Cohere Transcribe 2 Q8 (~2.35 GB)** is the accuracy-first option; its [model card](https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf) reports 1.37% WER on LibriSpeech test-clean. **Cohere Transcribe 2 Nano Q8 (~528 MB)** is smaller and faster, with a reported 1.59% WER on that benchmark ([Nano model card](https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf)). **Whisper tiny (~78 MB)** remains available for a lightweight option. Benchmarks may not predict results for your microphone, accent, or environment. The full model uses more memory during inference; switch to Nano or Whisper tiny if your PC has memory or latency issues.

Downloads are explicit, pinned to model revisions, and checked for exact size and SHA-256 before installation. They are stored under `${XDG_DATA_HOME:-$HOME/.local/share}/fedora-offline-dictation/models/`. The Cohere GGUF model files are Apache-2.0; the Whisper tiny file comes from the MIT-licensed `ggerganov/whisper.cpp` repository. Model files are not included with the app, and downloading needs a network connection once; inference stays local. If Handy saved a compatible `transcribe.cpp` `.gguf` model on this PC, use **Browse…** to select it instead of downloading again.

The app requests **Ctrl+Alt+Space** as its preferred global shortcut; the desktop can assign a different key, which the app displays in its status. Use that shortcut to start recording globally, then press it again to stop. Select **Change shortcut…** in the app to open the desktop-approved shortcut configuration and see the resulting binding. If that portal flow is unavailable or denied, try the desktop's shortcut settings; the in-app record control still works. After local transcription, the app places the result on the clipboard and asks the desktop RemoteDesktop portal to send Ctrl+V to the focused app. The desktop may ask permission on first use; if auto-paste is unavailable, the transcript remains copied so you can paste manually.

You can still hold the in-app record button to record, review/edit the transcript, and copy it manually. The app remains running when its window is closed; reopen it from the application launcher, or use **Quit** in the header to stop it. The app requests microphone capture through your PipeWire session. If the microphone is unavailable, check the selected input device and the desktop’s microphone privacy controls. First-time Cargo builds may also need network access for Rust dependencies.

## Recording history

Completed recordings are automatically saved as mono 16 kHz WAV files before transcription, including when transcription later fails. They are listed newest-first under **Recording history**, where GTK media controls play them inside the app and **Delete** removes an individual file. Files are stored at `${XDG_DATA_HOME:-$HOME/.local/share}/fedora-offline-dictation/recordings/`; the app does not upload them or delete them automatically. Each recording is limited to two minutes and uses about 3.8 MB at the maximum length.

## Tests and smoke checks

`cargo test` includes model-path validation, audio capture bounds, WAV recording/history and deletion checks, a WAV fixture passed through a stub transcriber, model-download integrity/error cases, helper I/O, and portal fallback/configuration feedback; the tests do not need a microphone, downloaded model, or live desktop portal. A full Fedora GNOME Wayland check should additionally verify model download and inference, microphone permission, shortcut configuration, in-app audio playback, the RemoteDesktop permission prompt, and paste into a normal text editor.

Portal-mediated paste works in apps that accept standard clipboard paste and synthetic Ctrl+V from the desktop. It is not guaranteed in password/secure fields, apps that reject injected input, or desktops without the needed portal support. If an app doesn't receive the paste, the text is still on the clipboard for manual pasting.

## Install a Fedora RPM

Versioned releases publish an x86_64 RPM and source RPM built on Fedora 45, along with `SHA256SUMS`, on the GitHub Releases page. Download the binary RPM and install it with DNF so Fedora can resolve its system-library dependencies:

```sh
sudo dnf install ./fedora-offline-dictation-0.1.0-1.fc45.x86_64.rpm
```

Replace the example filename with the RPM attached to the release. The current workflow targets Fedora 45 x86_64; other Fedora versions are not verified. The package installs the app, its `cohere-transcriber` helper, and the desktop launcher; it does not include model weights or recordings. Models are downloaded only after an explicit in-app action, while recordings remain in the user's data directory. Remove the app with `sudo dnf remove fedora-offline-dictation`.

To check downloaded release files, place the RPM and checksum file in the same directory and run `sha256sum -c SHA256SUMS`.

## Build an RPM

On Fedora, install the package and build prerequisites:

```sh
sudo dnf install cargo clang-devel cmake desktop-file-utils gcc-c++ gtk4-devel libadwaita-devel pipewire-devel rpm-build
```

From the project directory, run:

```sh
packaging/build-rpm.sh
```

The script creates a source archive without build/session files, vendors the exact locked Rust dependencies and Cargo source configuration into that archive, builds and tests the RPM offline with Cargo, and writes the binary RPM, source RPM, and checksums to `dist/`. The build generates `LICENSE.dependencies` from the statically linked Rust dependency metadata; review that list and the RPM `License` expression whenever `Cargo.lock` changes.

## Publish a GitHub release

Push the project to a GitHub repository, then create and push a version tag matching both `Cargo.toml` and the RPM spec's `Version` (for example, `v0.1.0`):

```sh
git tag -a v0.1.0 -m "Release v0.1.0"
git push origin v0.1.0
```

The `.github/workflows/release-rpm.yml` workflow builds the RPMs in a Fedora 45 container and attaches the RPM, source RPM, and checksums to a GitHub Release. The workflow needs the repository's default `GITHUB_TOKEN` permission to create releases; its `contents: write` permission is declared in the workflow. Fedora 45 x86_64 is the initial release target.

Global shortcut configuration and best-effort auto-paste still depend on the session's XDG desktop portals.