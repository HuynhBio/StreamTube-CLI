Name:           streamtube-cli
Version:        @VERSION@
Release:        1%{?dist}
Summary:        Full-featured YouTube TUI & CLI client in Rust (stube)
License:        GPL-3.0-only
URL:            https://github.com/HuynhBioPatch/StreamTube-CLI
Source0:        streamtube-cli-%{version}-linux-x86_64.tar.gz

Requires:       mpv-libs
Recommends:     yt-dlp ffmpeg

%description
StreamTube-CLI (stube) brings 100% of Stream-Tube-Desktop's YouTube engine to
the terminal with native wid 4K60 embedding, Wayland PiP, Unicode Sextant 2x3
rendering, SponsorBlock, bilingual subtitle translation, Live Chat, Shorts,
Shazam v2 music ID, Offline Library, and JSON CLI scripting.

%prep
%setup -q -n streamtube-cli-%{version}-linux-x86_64

%install
install -Dm755 streamtube-cli %{buildroot}%{_bindir}/streamtube-cli
install -Dm755 stube %{buildroot}%{_bindir}/stube
install -Dm644 README.md %{buildroot}%{_docdir}/%{name}/README.md
install -Dm644 README.en.md %{buildroot}%{_docdir}/%{name}/README.en.md
install -Dm644 LICENSE %{buildroot}%{_docdir}/%{name}/LICENSE

%files
%{_bindir}/streamtube-cli
%{_bindir}/stube
%doc %{_docdir}/%{name}/README.md
%doc %{_docdir}/%{name}/README.en.md
%license %{_docdir}/%{name}/LICENSE

