# SVG2GCode

A lightweight offline desktop application (**Windows and Linux**, **GUI + CLI**) that converts **SVG / SVGZ** vector drawings into clean, plotter-ready **G-code** for pen plotters (GRBL / servo-Z / stepper-Z).

![SVG2GCode interface](docs/screenshot.png)

Russian documentation: [README.ru.md](README.ru.md).

## Downloads

Get the latest prebuilt binaries from the [Releases](https://github.com/Teker325/SVG2GCode/releases/latest) page:

### Windows (x64)

- **`SVG2GCode-1.0.4-portable-win64.zip`** *(recommended)* — unpack and run `SVG2GCode.exe` (keep `_internal` next to it). Fast startup; works from read-only folders.
- **`SVG2GCode-1.0.4-win64.exe`** — single-file executable (unpacks runtime libraries to `%TEMP%` on launch and cleans up on exit).

### Linux (x86_64)

- **`SVG2GCode-1.0.4-linux-x64.tar.gz`** — portable Linux archive; unpack and run `./run-svg2gcode.sh` (or `./SVG2GCode`).
- **`SVG2GCode-1.0.4-x86_64.AppImage`** — single-file AppImage (`chmod +x SVG2GCode-1.0.4-x86_64.AppImage` and run).
- **`SVG2GCode-1.0.4-amd64.deb`** — Debian / Ubuntu package (`sudo apt install ./SVG2GCode-1.0.4-amd64.deb`, then launch **SVG2GCode** from the desktop menu or run `svg2gcode` in a terminal).

No Python, .NET, or Inkscape installation required. Works completely offline.

## Features

- **Full SVG / SVGZ support (zero external vector dependencies):**
  - `<path>` (`M/L/H/V/C/S/Q/T/A/Z`, absolute & relative, compressed arc flags like `0120` / `01-10`, round/square linecap dots)
  - `<rect>` (including rounded corners), `<circle>`, `<ellipse>`, `<line>`, `<polyline>`, `<polygon>`
  - Nested `<g>` / `<svg>` / `transform` (`matrix`, `translate`, `scale`, `rotate`, `skewX`, `skewY`) with scale-aware curve tessellation
  - `<use>` / `<symbol viewBox>` (including inherited `<defs><g>` styles) and `<switch>`
  - Physical units (`mm`, `cm`, `in`, `pt`, `pc`, `%`), alpha colors (`rgba()`, `hsla()`, `#RGBA`, `#RRGGBBAA`), gradient approximation (`url(#...)`), white knockouts over dark fills, `fill-rule="nonzero"` / `evenodd`
  - CSS `<style>` rules (tag, `.class`, `#id`, compound and descendant selectors) with specificity and `!important`
  - Gzip-compressed `.svgz` and built-in XML entity expansion (`<!ENTITY>`) protection
- **Two vectorization modes:**
  - **Contour** — outputs vector paths directly from the SVG, with optional **solid dark-area fill** in three modes: **Zig-zag Hatch**, **Cross-Hatch**, and **Concentric («onion»)** (configurable step, angle, and inward edge inset so thin lines remain untouched).
  - **Centerline** — rasterizes black-and-white traced artwork, runs Zhang-Suen thinning to full convergence, and stitches the 1-px skeleton graph into continuous strokes.
- **Interactive preview with vector zoom & pan:**
  - Crisp vector-rendered zoom from **50% to 2000%** (toolbar `− / % / + / Fit`, mouse wheel toward cursor on Windows & Linux X11/Wayland, `Ctrl++` / `Ctrl+-` / `Ctrl+0`)
  - Drag to pan, double-click to reset view
  - Live stats: bounding box (mm), stroke & vertex counts, ink & travel distance, estimated XY+Z plot time
  - HiDPI-aware UI (Per-Monitor DPI v2 on Windows, Xft scaling on Linux) with live **RU / EN** language switcher (`--lang ru|en`, remembered automatically)
- **Plotter-ready G-code & built-in validation:**
  - Configurable work area presets (`203 × 282 mm`, `A4` portrait/landscape, or custom), uniform scaling, centering, `0/90/180/270°` rotation, RDP simplification, minimum stroke filter, greedy nearest-endpoint stroke ordering
  - Dual Y-axis export: SVG top-down (`Y down`) and GRBL bottom-up (`Y up`, `_yflip.gcode`) in one click
  - Automatic return pen to origin (`G0 X0.000 Y0.000` with pen up before `M2`, toggleable in GUI and via `--return-home` / `--no-return-home` in CLI)
  - Automatic validation of every exported file (`G21`, `G90`, pen-up/pen-down alternation, finite Z values, page bounds, no `-0.000`, `M2` ending)
  - Automatic cache invalidation when the open SVG file is edited on disk
  - Subtle background check for new releases on GitHub (non-intrusive dismissible badge in the status bar; disable with `SVG2GCODE_NO_UPDATE_CHECK=1`)

## CLI Usage

The same binary runs in headless CLI mode on both Windows and Linux:

```bash
# Linux (.deb / portable / AppImage)
svg2gcode --cli drawing.svg --out result.gcode --height 250 \
  --page-w 203 --page-h 282 --preview preview.png --also-yflip
```

```powershell
# Windows (PowerShell)
.\SVG2GCode.exe --cli drawing.svg --out result.gcode --height 250 `
  --page-w 203 --page-h 282 --preview preview.png --also-yflip
```

Useful flags:
- `--mode contour|centerline`
- `--fill none|hatch|cross|concentric --fill-step MM --fill-angle DEG --fill-inset MM`
- `--size N --size-mode long|height|width` (or `--height N` / `--width N`)
- `--rotation 0|90|180|270`
- `--page-w W --page-h H`
- `--eps MM --min-len MM --raster PX`
- `--feed-xy F --feed-z F --pen-down Z --pen-up Z`
- `--return-home` / `--no-return-home` (enabled by default)
- `--y-flip`, `--also-yflip`, `--preview preview.png`, `--log run.log`

> **Windows tip:** Since `SVG2GCode.exe` is a Windows GUI subsystem executable, use `Start-Process -Wait -PassThru` in PowerShell scripts when you need to wait for completion and read the exit code. On Linux, the binary executes synchronously as usual.

## Running from Source & Building

Requirements: **Python 3.12+** (with `tkinter` / `python3-tk`), `numpy`, `Pillow`.

```bash
pip install -r requirements.txt
python3 run.py        # or ./run.sh on Linux
```

Run tests:

```bash
python3 -m unittest discover -s tests -v
```

Build executables (requires `pyinstaller`):

```powershell
# Windows (PowerShell)
pip install -r requirements-build.txt
.\build.ps1
```

```bash
# Linux (x86_64: portable .tar.gz, .deb, and .AppImage)
pip install -r requirements-build.txt
chmod +x build-linux.sh
./build-linux.sh
```

## License

[MIT](LICENSE)
