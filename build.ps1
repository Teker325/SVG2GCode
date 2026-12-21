# Build SVG2GCode.exe (single-file) and portable bundle (onedir + zip).
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root

$py = $env:SVG2GCODE_PYTHON
if (-not $py) {
    $dshPy = "C:\Users\user\.dsh\dsh-runtimes\dsh-primary-runtime\dependencies\python\python.exe"
    if (Test-Path $dshPy) { $py = $dshPy } else { $py = "python" }
}
$env:PYTHONIOENCODING = "utf-8"

$excludes = @(
    "psutil", "yaml", "_yaml", "PySide6", "shiboken6", "pymupdf", "fitz",
    "pyphen", "fontTools", "networkx", "onnxruntime", "webview", "pythonnet",
    "clr_loader", "svgpathtools", "svgwrite", "booleanOperations", "ufoLib2",
    "unittest", "doctest", "pdb", "pydoc", "xmlrpc", "ftplib",
    "numpy.f2py", "numpy.testing", "numpy.polynomial"
)
$excludeArgs = @()
foreach ($mod in $excludes) {
    $excludeArgs += "--exclude-module"
    $excludeArgs += $mod
}

& $py -m PyInstaller --noconfirm --clean --onefile --windowed `
    --name SVG2GCode --icon "$root\assets\app.ico" --add-data "$root\assets\app.ico;assets" `
    --paths $root @excludeArgs `
    --distpath release --workpath build_single --specpath _spec_single run.py
if ($LASTEXITCODE -ne 0) { throw "single-file build failed" }

& $py -m PyInstaller --noconfirm --clean --onedir --windowed `
    --name SVG2GCode --icon "$root\assets\app.ico" --add-data "$root\assets\app.ico;assets" `
    --paths $root @excludeArgs `
    --distpath release_portable --workpath build_portable --specpath _spec_portable run.py
if ($LASTEXITCODE -ne 0) { throw "onedir build failed" }

if (Test-Path "release_portable\SVG2GCode") {
    Copy-Item README.md "release_portable\SVG2GCode\README.md" -Force
    if (Test-Path "README.ru.md") {
        Copy-Item README.ru.md "release_portable\SVG2GCode\README.ru.md" -Force
    }
    if (Test-Path "docs") {
        New-Item -ItemType Directory -Force -Path "release_portable\SVG2GCode\docs" | Out-Null
        Copy-Item "docs\*" "release_portable\SVG2GCode\docs" -Recurse -Force
    }
    $zip = "release\SVG2GCode-portable-win64.zip"
    if (Test-Path $zip) { Remove-Item $zip -Force }
    Compress-Archive -Path "release_portable\SVG2GCode" -DestinationPath $zip -CompressionLevel Optimal
}
Write-Host "Built: $root\release\SVG2GCode.exe and $root\release_portable\SVG2GCode\SVG2GCode.exe"
