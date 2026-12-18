Name:           fedora-offline-dictation
Version:        0.1.0
Release:        1%{?dist}
Summary:        Offline-first local speech dictation for Fedora
License:        Apache-2.0 AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR MIT) AND (Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT) AND BSD-3-Clause AND CDLA-Permissive-2.0 AND ISC AND (ISC AND (Apache-2.0 OR ISC)) AND (ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0)) AND MIT AND (MIT OR Apache-2.0) AND ((MIT OR Apache-2.0) AND Unicode-3.0) AND Unlicense AND (Unlicense OR MIT)
Source0:        %{name}-%{version}.tar.gz

BuildRequires:  cargo
BuildRequires:  clang-devel
BuildRequires:  cmake
BuildRequires:  desktop-file-utils
BuildRequires:  gcc-c++
BuildRequires:  pkgconfig(gtk4)
BuildRequires:  pkgconfig(libadwaita-1)
BuildRequires:  pkgconfig(libpipewire-0.3)
Recommends:     xdg-desktop-portal
Recommends:     gstreamer1-plugins-good

%description
Local Dictation records speech through PipeWire and transcribes it on-device
with whisper.cpp or Cohere Transcribe 2. A bundled helper isolates Cohere's
local inference runtime; model downloads are optional and verified. The app
also uses desktop portals for global shortcuts and best-effort automatic paste.

%prep
%autosetup -n %{name}-%{version}

%build
set -o pipefail
cargo build --locked --offline --release --bins
cargo tree --locked --offline --workspace \
    --edges no-build,no-dev,no-proc-macro --no-dedupe \
    --format '{l}: {p}' --prefix none \
    | sed -e 's: / : OR :g' -e 's:/: OR :g' \
    | sort -u > LICENSE.dependencies

%install
cargo_target_dir="${CARGO_TARGET_DIR:-target}"
install -Dpm0755 "$cargo_target_dir/release/%{name}" %{buildroot}%{_bindir}/%{name}
install -Dpm0755 "$cargo_target_dir/release/cohere-transcriber" %{buildroot}%{_bindir}/cohere-transcriber
install -Dpm0644 data/io.github.whisprclone.LocalDictation.desktop \
    %{buildroot}%{_datadir}/applications/io.github.whisprclone.LocalDictation.desktop

%check
cargo test --locked --offline
desktop-file-validate data/io.github.whisprclone.LocalDictation.desktop

%files
%license LICENSE LICENSE.dependencies
%{_bindir}/%{name}
%{_bindir}/cohere-transcriber
%{_datadir}/applications/io.github.whisprclone.LocalDictation.desktop