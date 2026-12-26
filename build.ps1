$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root

$cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
if (-not (Test-Path $cargo)) {
    $cmd = Get-Command cargo -ErrorAction SilentlyContinue
    if ($cmd) { $cargo = $cmd.Source } else { throw 'cargo.exe not found. Install Rust via rustup.' }
}
if (Test-Path "$env:USERPROFILE\.cargo\bin") {
    $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
}

$cargoToml = Get-Content (Join-Path $root 'Cargo.toml') -Raw
if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
    $version = $Matches[1]
} else {
    $version = '2.0.0'
}

Write-Host "==> Building SVG2GCode v$version (Rust release)..."
$extraArgs = @()
if ($env:SVG2GCODE_CARGO_CONFIG -and (Test-Path $env:SVG2GCODE_CARGO_CONFIG)) {
    $extraArgs += @('--offline', '--config', $env:SVG2GCODE_CARGO_CONFIG)
}
& $cargo build --release @extraArgs
if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed with exit code $LASTEXITCODE" }

$builtExe = Join-Path $root 'target\release\SVG2GCode.exe'
if (-not (Test-Path $builtExe)) {
    throw "Expected binary not found: $builtExe"
}

# Embed assets\app.ico into SVG2GCode.exe PE resources using native Win32 UpdateResourceW
$icoPath = Join-Path $root 'assets\app.ico'
if (Test-Path $icoPath) {
    Write-Host "==> Embedding Windows icon ($icoPath)..."
    Add-Type -TypeDefinition @"
using System;
using System.IO;
using System.Runtime.InteropServices;

public static class PeIconUpdater {
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern IntPtr BeginUpdateResourceW(string pFileName, bool bDeleteExistingResources);

    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool UpdateResourceW(IntPtr hUpdate, IntPtr lpType, IntPtr lpName, ushort wLanguage, byte[] lpData, uint cbData);

    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool EndUpdateResourceW(IntPtr hUpdate, bool fDiscard);

    public static void ApplyIcon(string exePath, string icoPath) {
        byte[] ico = File.ReadAllBytes(icoPath);
        if (ico.Length < 6) return;
        ushort reserved = BitConverter.ToUInt16(ico, 0);
        ushort type = BitConverter.ToUInt16(ico, 2);
        ushort count = BitConverter.ToUInt16(ico, 4);
        if (reserved != 0 || type != 1 || count == 0) return;

        IntPtr hUpd = BeginUpdateResourceW(exePath, false);
        if (hUpd == IntPtr.Zero) throw new InvalidOperationException("BeginUpdateResourceW failed");

        using (MemoryStream grp = new MemoryStream())
        using (BinaryWriter bw = new BinaryWriter(grp)) {
            bw.Write((ushort)0);
            bw.Write((ushort)1);
            bw.Write(count);

            for (int i = 0; i < count; i++) {
                int entryOff = 6 + i * 16;
                byte width = ico[entryOff];
                byte height = ico[entryOff + 1];
                byte colorCount = ico[entryOff + 2];
                byte res = ico[entryOff + 3];
                ushort planes = BitConverter.ToUInt16(ico, entryOff + 4);
                ushort bitCount = BitConverter.ToUInt16(ico, entryOff + 6);
                uint bytesInRes = BitConverter.ToUInt32(ico, entryOff + 8);
                uint imageOffset = BitConverter.ToUInt32(ico, entryOff + 12);

                byte[] imgData = new byte[bytesInRes];
                Buffer.BlockCopy(ico, (int)imageOffset, imgData, 0, (int)bytesInRes);
                ushort iconId = (ushort)(i + 1);

                // RT_ICON = 3
                if (!UpdateResourceW(hUpd, (IntPtr)3, (IntPtr)iconId, 0x0409, imgData, bytesInRes)) {
                    EndUpdateResourceW(hUpd, true);
                    throw new InvalidOperationException("UpdateResourceW(RT_ICON) failed");
                }

                bw.Write(width);
                bw.Write(height);
                bw.Write(colorCount);
                bw.Write(res);
                bw.Write(planes);
                bw.Write(bitCount);
                bw.Write(bytesInRes);
                bw.Write(iconId);
            }
            bw.Flush();
            byte[] grpBytes = grp.ToArray();
            // RT_GROUP_ICON = 14, ID = 1
            if (!UpdateResourceW(hUpd, (IntPtr)14, (IntPtr)1, 0x0409, grpBytes, (uint)grpBytes.Length)) {
                EndUpdateResourceW(hUpd, true);
                throw new InvalidOperationException("UpdateResourceW(RT_GROUP_ICON) failed");
            }
        }

        if (!EndUpdateResourceW(hUpd, false)) {
            throw new InvalidOperationException("EndUpdateResourceW failed");
        }
    }
}
"@ -ErrorAction SilentlyContinue
    [PeIconUpdater]::ApplyIcon($builtExe, $icoPath)
}

$relDir = Join-Path $root 'release'
$portRoot = Join-Path $root 'release_portable'
$portDir = Join-Path $portRoot 'SVG2GCode'

New-Item -ItemType Directory -Force -Path $relDir | Out-Null
if (Test-Path $portRoot) { Remove-Item $portRoot -Recurse -Force }
New-Item -ItemType Directory -Force -Path $portDir | Out-Null

Copy-Item $builtExe (Join-Path $relDir 'SVG2GCode.exe') -Force
Copy-Item $builtExe (Join-Path $relDir "SVG2GCode-$version-win64.exe") -Force
Copy-Item $builtExe (Join-Path $portDir 'SVG2GCode.exe') -Force

foreach ($doc in @('README.md', 'README.ru.md', 'LICENSE')) {
    $p = Join-Path $root $doc
    if (Test-Path $p) {
        Copy-Item $p (Join-Path $portDir $doc) -Force
    }
}

$zipOut = Join-Path $relDir "SVG2GCode-$version-portable-win64.zip"
if (Test-Path $zipOut) { Remove-Item $zipOut -Force }
Compress-Archive -Path $portDir -DestinationPath $zipOut -CompressionLevel Optimal

$sizeMb = [Math]::Round((Get-Item $builtExe).Length / 1MB, 2)
Write-Host "Built Rust native SVG2GCode v$version ($sizeMb MB):"
Write-Host "  Single EXE : $(Join-Path $relDir "SVG2GCode-$version-win64.exe")"
Write-Host "  Portable   : $zipOut"
