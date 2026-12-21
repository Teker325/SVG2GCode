# SVG2GCode

A lightweight offline Windows desktop application (**GUI + CLI**) that converts **SVG / SVGZ** vector drawings into clean, plotter-ready **G-code** for pen plotters (GRBL / servo-Z / stepper-Z).

![SVG2GCode interface](docs/screenshot.png)

Russian documentation: [README.ru.md](README.ru.md).

## Downloads

Get the latest prebuilt Windows (x64) binaries from the [Releases](https://github.com/Teker325/SVG2GCode/releases/latest) page:

- **`SVG2GCode-1.0.2-portable-win64.zip`** *(recommended)* — unpack and run `SVG2GCode.exe` (keep `_internal` next to it). Fast startup; works from read-only folders.
- **`SVG2GCode-1.0.2-win64.exe`** — single-file executable (unpacks runtime libraries to `%TEMP%` on launch and cleans up on exit).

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
  - **Contour** — outputs vector paths directly from the SVG.
  - **Centerline** — rasterizes black-and-white traced artwork, runs Zhang-Suen thinning to full convergence, and stitches the 1-px skeleton graph into continuous strokes.
- **Interactive preview with vector zoom & pan:**
  - Crisp vector-rendered zoom from **50% to 2000%** (toolbar `− / % / + / Fit`, mouse wheel toward cursor, `Ctrl++` / `Ctrl+-` / `Ctrl+0`)
  - Drag to pan, double-click to reset view
  - Live stats: bounding box (mm), stroke & vertex counts, ink & travel distance, estimated XY+Z plot time
  - Per-Monitor DPI v2 aware UI (crisp and unclipped at 100%, 125%, 150%, and 200% Windows scaling)
- **Plotter-ready G-code & built-in validation:**
  - Configurable work area presets (`203 × 282 mm`, `A4` portrait/landscape, or custom), uniform scaling, centering, `0/90/180/270°` rotation, RDP simplification, minimum stroke filter, greedy nearest-endpoint stroke ordering
  - Dual Y-axis export: SVG top-down (`Y down`) and GRBL bottom-up (`Y up`, `_yflip.gcode`) in one click
  - Automatic validation of every exported file (`G21`, `G90`, pen-up/pen-down alternation, finite Z values, page bounds, no `-0.000`, `M2` ending)
  - Automatic cache invalidation when the open SVG file is edited on disk

## CLI Usage

The same `SVG2GCode.exe` runs in headless CLI mode without opening a console window:

```powershell
.\SVG2GCode.exe --cli drawing.svg --out result.gcode --height 250 `
  --page-w 203 --page-h 282 --preview preview.png --also-yflip
```

Useful flags:
- `--mode contour|centerline`
- `--size N --size-mode long|height|width` (or `--height N` / `--width N`)
- `--rotation 0|90|180|270`
- `--page-w W --page-h H`
- `--eps MM --min-len MM --raster PX`
- `--feed-xy F --feed-z F --pen-down Z --pen-up Z`
- `--y-flip`, `--also-yflip`, `--preview preview.png`, `--log run.log`

> **Tip:** Since `SVG2GCode.exe` is a Windows GUI subsystem executable, use `Start-Process -Wait -PassThru` in PowerShell scripts when you need to wait for completion and read the exit code.

## Running from Source & Building

Requirements: **Python 3.12+** (with `tkinter`), `numpy`, `Pillow`.

```powershell
pip install -r requirements.txt
python run.py
```

Run tests:

```powershell
python -m unittest discover -s tests -v
```

Build standalone & portable Windows executables (requires `pyinstaller`):

```powershell
pip install -r requirements-build.txt
.\build.ps1
```

## License

[MIT](LICENSE)
