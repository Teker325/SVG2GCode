#!/usr/bin/env bash
# Builds SVG2GCode for Linux x86_64:
#   1. PyInstaller onedir bundle (release_linux/SVG2GCode-linux-x64)
#   2. Portable tar.gz (SVG2GCode-<version>-linux-x64.tar.gz)
#   3. Debian/Ubuntu package (installer/SVG2GCode-<version>-amd64.deb)
#   4. AppImage (SVG2GCode-<version>-x86_64.AppImage) when appimagetool is available
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT"

PY=""
for cand in "${SVG2GCODE_PYTHON:-}" "$ROOT/.venv/bin/python3" "$ROOT/.venv/bin/python" "$(dirname "$ROOT")/.venv/bin/python3"; do
  if [[ -n "$cand" && -x "$cand" ]]; then
    PY="$cand"
    break
  fi
done
if [[ -z "$PY" ]]; then
  PY="$(command -v python3 || command -v python)"
fi

export PYTHONIOENCODING="utf-8"
VERSION="$("$PY" -c "import sys; sys.path.insert(0, '.'); from svg2gcode_app import __version__; print(__version__)")"
echo "==> Building SVG2GCode ${VERSION} for Linux x86_64 using $PY"

EXCLUDES=(
  psutil yaml _yaml PySide6 shiboken6 pymupdf fitz
  pyphen fontTools networkx onnxruntime webview pythonnet
  clr_loader svgpathtools svgwrite booleanOperations ufoLib2
  unittest doctest pdb pydoc xmlrpc ftplib
  numpy.f2py numpy.testing numpy.polynomial
)
EXCLUDE_ARGS=()
for mod in "${EXCLUDES[@]}"; do
  EXCLUDE_ARGS+=(--exclude-module "$mod")
done

echo "==> [1/4] Running PyInstaller onedir build"
rm -rf "$ROOT/release_linux" "$ROOT/build_linux" "$ROOT/_spec_linux"
"$PY" -m PyInstaller --noconfirm --clean --onedir --windowed \
  --name SVG2GCode \
  --add-data "$ROOT/assets/app.png:assets" \
  --add-data "$ROOT/assets/app.ico:assets" \
  --hidden-import PIL._tkinter_finder \
  --paths "$ROOT" \
  "${EXCLUDE_ARGS[@]}" \
  --distpath "$ROOT/release_linux" \
  --workpath "$ROOT/build_linux" \
  --specpath "$ROOT/_spec_linux" \
  "$ROOT/run.py"

APP_DIR="$ROOT/release_linux/SVG2GCode-linux-x64"
mv "$ROOT/release_linux/SVG2GCode" "$APP_DIR"

cp "$ROOT/README.md" "$APP_DIR/README.md"
[[ -f "$ROOT/README.ru.md" ]] && cp "$ROOT/README.ru.md" "$APP_DIR/README.ru.md"
[[ -f "$ROOT/LICENSE" ]] && cp "$ROOT/LICENSE" "$APP_DIR/LICENSE"
if [[ -d "$ROOT/docs" ]]; then
  mkdir -p "$APP_DIR/docs"
  cp -a "$ROOT/docs/." "$APP_DIR/docs/"
fi

cat > "$APP_DIR/run-svg2gcode.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec "$HERE/SVG2GCode" "$@"
EOF

chmod -R a+rX "$APP_DIR"
find "$APP_DIR" -type d -exec chmod 0755 {} +
chmod 0755 "$APP_DIR/SVG2GCode" "$APP_DIR/run-svg2gcode.sh"

echo "==> [2/4] Creating portable tar.gz archive"
PORTABLE="$ROOT/SVG2GCode-${VERSION}-linux-x64.tar.gz"
rm -f "$PORTABLE"
tar -C "$ROOT/release_linux" -czf "$PORTABLE" "SVG2GCode-linux-x64"
echo "Portable: $PORTABLE"

echo "==> [3/4] Building Debian/Ubuntu .deb package"
mkdir -p "$ROOT/installer"
if command -v dpkg-deb >/dev/null 2>&1; then
  DEB_STAGE="$ROOT/build_linux/deb-stage"
  rm -rf "$DEB_STAGE"
  mkdir -p "$DEB_STAGE/DEBIAN" \
           "$DEB_STAGE/opt/SVG2GCode" \
           "$DEB_STAGE/usr/bin" \
           "$DEB_STAGE/usr/share/applications" \
           "$DEB_STAGE/usr/share/icons/hicolor/256x256/apps"

  cp -a "$APP_DIR/." "$DEB_STAGE/opt/SVG2GCode/"
  cp "$ROOT/assets/app.png" "$DEB_STAGE/usr/share/icons/hicolor/256x256/apps/svg2gcode.png"

  cat > "$DEB_STAGE/usr/bin/svg2gcode" <<'EOF'
#!/usr/bin/env bash
exec /opt/SVG2GCode/SVG2GCode "$@"
EOF
  chmod 0755 "$DEB_STAGE/usr/bin/svg2gcode"

  cat > "$DEB_STAGE/usr/share/applications/svg2gcode.desktop" <<'EOF'
[Desktop Entry]
Name=SVG2GCode
Comment=Convert SVG/SVGZ drawings into G-code for pen plotters
Comment[ru]=Конвертер SVG/SVGZ в G-code для перьевого плоттера
Exec=/usr/bin/svg2gcode %f
Icon=svg2gcode
Terminal=false
Type=Application
Categories=Graphics;2DGraphics;VectorGraphics;Engineering;
MimeType=image/svg+xml;image/svg+xml-compressed;
StartupWMClass=SVG2GCode
EOF

  INSTALLED_KB="$(du -sk "$DEB_STAGE/opt/SVG2GCode" | awk '{print $1}')"
  cat > "$DEB_STAGE/DEBIAN/control" <<EOF
Package: svg2gcode
Version: ${VERSION}
Section: graphics
Priority: optional
Architecture: amd64
Installed-Size: ${INSTALLED_KB}
Maintainer: Teker325 <https://github.com/Teker325/SVG2GCode>
Depends: libc6, libx11-6, libxext6, libxrender1, libxss1, libxft2, libfontconfig1, libfreetype6
Description: Offline GUI and CLI converter from SVG/SVGZ to pen-plotter G-code
 Desktop and command-line application that converts SVG and SVGZ vector drawings
 into validated pen-plotter G-code with contour and Zhang-Suen centerline modes,
 interactive vector zoom preview, rotation, scaling, and dual Y-axis export.
EOF

  chmod -R a+rX "$DEB_STAGE"
  find "$DEB_STAGE" -type d -exec chmod 0755 {} +
  chmod 0755 "$DEB_STAGE/DEBIAN" "$DEB_STAGE/usr/bin/svg2gcode" "$DEB_STAGE/opt/SVG2GCode/SVG2GCode" "$DEB_STAGE/opt/SVG2GCode/run-svg2gcode.sh"

  DEB_OUT="$ROOT/installer/SVG2GCode-${VERSION}-amd64.deb"
  rm -f "$DEB_OUT"
  dpkg-deb --build --root-owner-group -Zxz "$DEB_STAGE" "$DEB_OUT"
  rm -rf "$DEB_STAGE"
  echo "Debian package: $DEB_OUT"
else
  echo "dpkg-deb not found; skipping .deb build."
fi

echo "==> [4/4] Building AppImage (if appimagetool is available)"
APPIMAGETOOL=""
if command -v appimagetool >/dev/null 2>&1; then
  APPIMAGETOOL="$(command -v appimagetool)"
elif [[ -x "$ROOT/build_linux/appimagetool-x86_64.AppImage" ]]; then
  APPIMAGETOOL="$ROOT/build_linux/appimagetool-x86_64.AppImage"
elif [[ -x "$ROOT/build/appimagetool-x86_64.AppImage" ]]; then
  APPIMAGETOOL="$ROOT/build/appimagetool-x86_64.AppImage"
fi

if [[ -n "$APPIMAGETOOL" ]]; then
  APPDIR="$ROOT/build_linux/SVG2GCode.AppDir"
  rm -rf "$APPDIR"
  mkdir -p "$APPDIR"
  cp -a "$APP_DIR/." "$APPDIR/"
  cp "$ROOT/assets/app.png" "$APPDIR/svg2gcode.png"
  ln -sf "svg2gcode.png" "$APPDIR/.DirIcon"

  cat > "$APPDIR/AppRun" <<'EOF'
#!/usr/bin/env bash
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec "$HERE/SVG2GCode" "$@"
EOF

  cat > "$APPDIR/svg2gcode.desktop" <<'EOF'
[Desktop Entry]
Name=SVG2GCode
Comment=Convert SVG/SVGZ drawings into G-code for pen plotters
Comment[ru]=Конвертер SVG/SVGZ в G-code для перьевого плоттера
Exec=AppRun %f
Icon=svg2gcode
Terminal=false
Type=Application
Categories=Graphics;2DGraphics;VectorGraphics;Engineering;
MimeType=image/svg+xml;image/svg+xml-compressed;
StartupWMClass=SVG2GCode
EOF

  chmod -R a+rX "$APPDIR"
  find "$APPDIR" -type d -exec chmod 0755 {} +
  chmod 0755 "$APPDIR" "$APPDIR/AppRun" "$APPDIR/SVG2GCode" "$APPDIR/run-svg2gcode.sh"

  APPIMAGE_OUT="$ROOT/SVG2GCode-${VERSION}-x86_64.AppImage"
  rm -f "$APPIMAGE_OUT"
  ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$APPIMAGETOOL" "$APPDIR" "$APPIMAGE_OUT"
  chmod 0755 "$APPIMAGE_OUT"
  rm -rf "$APPDIR"
  echo "AppImage: $APPIMAGE_OUT"
else
  echo "appimagetool not found; skipping AppImage."
fi
