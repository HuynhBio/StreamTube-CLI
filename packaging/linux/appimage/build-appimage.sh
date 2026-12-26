#!/usr/bin/env bash
set -euo pipefail

VERSION="${VERSION:-0.1.0}"
APPDIR="dist/StreamTube-CLI.AppDir"

rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin"

install -m 755 target/release/stube "$APPDIR/usr/bin/stube"
install -m 755 target/release/streamtube-cli "$APPDIR/usr/bin/streamtube-cli"

cat > "$APPDIR/AppRun" <<'EOF'
#!/usr/bin/env bash
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/stube" "$@"
EOF
chmod +x "$APPDIR/AppRun"

cat > "$APPDIR/streamtube-cli.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=StreamTube-CLI
Exec=stube
Icon=streamtube-cli
Categories=AudioVideo;Video;ConsoleOnly;
Terminal=true
EOF

# Minimal 1x1 SVG placeholder icon for AppImage metadata compliance
cat > "$APPDIR/streamtube-cli.svg" <<'EOF'
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
  <rect width="64" height="64" rx="14" fill="#E53935"/>
  <polygon points="24,18 48,32 24,46" fill="#FFFFFF"/>
</svg>
EOF

if command -v appimagetool >/dev/null 2>&1; then
  ARCH=x86_64 appimagetool "$APPDIR" "dist/StreamTube-CLI-${VERSION}-x86_64.AppImage"
else
  echo "appimagetool not found; AppDir prepared at $APPDIR"
fi

