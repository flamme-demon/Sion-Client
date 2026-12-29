# Sion GPUI: standalone Windows package (without ffmpeg.exe).
#
# `sion_video.dll` is cross-compiled from Linux (build-scripts/build-gpui-video-win.sh,
# static FFmpeg 9.0.2): the Windows machine only builds sion-gpui.exe (MSVC) and
# assembles the package. The sion-gpui-libs folder only holds the module,
# FFMPEG-LICENSE.txt and FFMPEG-STATIC.txt: no av*/sw* DLL to ship any more.
#
# Usage:
#   .\build-scripts\package-gpui.ps1 -VideoModule C:\sg\sion_video.dll
#   .\build-scripts\package-gpui.ps1 -SkipBuild -TargetDir C:\sion\src-tauri\target
#
# -VideoModule points to the DLL made on Linux (or already placed in
# <TargetDir>\release\sion-gpui-libs\sion_video.dll). -SkipBuild packages a binary
# already built (useful after a manual build).

param(
    [string]$VideoModule = "",
    [string]$TargetDir = "",
    [string]$OutputDir = "",
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoDir = Split-Path -Parent $ScriptDir
if (-not $TargetDir) { $TargetDir = Join-Path $RepoDir "src-tauri\target" }
if (-not $OutputDir) { $OutputDir = Join-Path $RepoDir "dist\gpui" }
$TargetDir = [System.IO.Path]::GetFullPath($TargetDir)
$OutputDir = [System.IO.Path]::GetFullPath($OutputDir)
$Profile = "release"
$ReleaseDir = Join-Path $TargetDir $Profile
$LibsDir = Join-Path $ReleaseDir "sion-gpui-libs"

function Fail($message) {
    Write-Host "ERREUR: $message" -ForegroundColor Red
    exit 1
}

# Usable Python interpreter (the shortcut of the Microsoft Store answers to
# Get-Command but fails when run).
function Find-Python {
    foreach ($candidate in @("python", "py", "python3")) {
        if (-not (Get-Command $candidate -ErrorAction SilentlyContinue)) { continue }
        $previous = $ErrorActionPreference
        $ErrorActionPreference = "Continue"
        $null = & $candidate --version 2>&1
        $usable = ($LASTEXITCODE -eq 0)
        $ErrorActionPreference = $previous
        if ($usable) { return $candidate }
    }
    return $null
}

if (-not $SkipBuild) {
    & (Join-Path $ScriptDir "vendor-patches-ensure.ps1") -Probe "sion-gpui\vendor\gpui-pre\Cargo.toml"
    # As in run-gpui.sh on Linux, the cargo output is read by
    # check-gpui-warnings.py: a warning from sion-gpui, sion-matrix or
    # sion-video makes the package fail. The lines are shown as they come then
    # written in UTF-8 (Tee-Object writes UTF-16 with PowerShell 5.1); stderr
    # must not interrupt the build (5.1 turns it into an error with
    # ErrorActionPreference = Stop).
    $CargoLog = Join-Path ([System.IO.Path]::GetTempPath()) ("sion-gpui-cargo-" + [guid]::NewGuid().ToString("N") + ".log")
    $cargoLines = New-Object System.Collections.Generic.List[string]
    Push-Location (Join-Path $RepoDir "sion-gpui")
    try {
        $previous = $ErrorActionPreference
        $ErrorActionPreference = "Continue"
        cargo build --release --locked --jobs 4 --target-dir $TargetDir 2>&1 | ForEach-Object {
            $line = "$_"
            Write-Host $line
            $cargoLines.Add($line)
        }
        $cargoStatus = $LASTEXITCODE
        $ErrorActionPreference = $previous
        if ($cargoStatus -ne 0) { Fail "compilation de sion-gpui echouee (code $cargoStatus)" }
    } finally {
        Pop-Location
    }
    [System.IO.File]::WriteAllLines($CargoLog, $cargoLines)
    $python = Find-Python
    if ($python) {
        $env:PYTHONUTF8 = "1"
        & $python (Join-Path $ScriptDir "check-gpui-warnings.py") --log $CargoLog
        $guardStatus = $LASTEXITCODE
        Remove-Item $CargoLog -ErrorAction SilentlyContinue
        if ($guardStatus -ne 0) {
            Fail "avertissements de compilation dans sion-gpui, sion-matrix ou sion-video (liste ci-dessus)"
        }
    } elseif ($env:GITHUB_ACTIONS -eq "true") {
        Fail "Python introuvable : la garde des avertissements (check-gpui-warnings.py) doit tourner en CI"
    } else {
        Remove-Item $CargoLog -ErrorAction SilentlyContinue
        Write-Host "ATTENTION: Python introuvable, garde des avertissements sautee (build local)" -ForegroundColor Yellow
    }
}

New-Item -ItemType Directory -Force -Path $LibsDir | Out-Null
$staged = Join-Path $LibsDir "sion_video.dll"
if ($VideoModule) {
    $VideoModule = [System.IO.Path]::GetFullPath($VideoModule)
    if (-not (Test-Path $VideoModule)) { Fail "sion_video.dll introuvable : $VideoModule" }
    Copy-Item $VideoModule $staged -Force
    # The licence and the trace of the static build go with the DLL made on
    # Linux (build-ffmpeg-static.sh puts them next to the module).
    $moduleDir = Split-Path -Parent $VideoModule
    foreach ($trace in @("FFMPEG-LICENSE.txt", "FFMPEG-STATIC.txt")) {
        $source = Join-Path $moduleDir $trace
        if (Test-Path $source) { Copy-Item $source (Join-Path $LibsDir $trace) -Force }
    }
}
if (-not (Test-Path $staged)) {
    Fail ("sion_video.dll absent de $LibsDir : passer -VideoModule <chemin de sion_video.dll> " +
          "(produit par build-scripts/build-gpui-video-win.sh sous Linux)")
}
if (-not (Test-Path (Join-Path $LibsDir "FFMPEG-LICENSE.txt"))) {
    Fail "FFMPEG-LICENSE.txt absent de $LibsDir (le module FFmpeg statique doit voyager avec sa licence)"
}

# There are no shared FFmpeg DLLs any more: their presence means that a
# non-static module was given.
$sharedFfmpeg = Get-ChildItem $LibsDir -File |
    Where-Object { $_.Name -match '^(av|sw)[a-z]+-\d+\.dll$' -or $_.Name -match '^lib(av|sw)' }
if ($sharedFfmpeg) {
    Fail ("bibliotheques FFmpeg partagees dans sion-gpui-libs (module non statique) : " +
          (($sharedFfmpeg | ForEach-Object Name) -join ", "))
}

$exe = Join-Path $ReleaseDir "sion-gpui.exe"
if (-not (Test-Path $exe)) { Fail "binaire GPUI absent : $exe (lancer sans -SkipBuild)" }

New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null
$staging = Join-Path $OutputDir ("sion-gpui-" + [System.Guid]::NewGuid().ToString("N"))
$bundle = Join-Path $staging "sion-gpui"
New-Item -ItemType Directory -Force -Path $bundle | Out-Null

try {
    Copy-Item $exe (Join-Path $bundle "sion-gpui.exe") -Force
    Copy-Item $LibsDir (Join-Path $bundle "sion-gpui-libs") -Recurse -Force

    # Local transcription: sion-gpui.exe imports transcribe.dll at startup, and
    # the Windows loader does not search sion-gpui-libs\ (without it, the exe
    # does not start: 0xC0000135). init_backends_default looks for the
    # ggml-cpu-*.dll variants in the folder of transcribe.dll: the whole family
    # therefore goes next to the exe.
    $asr = @(Get-ChildItem (Join-Path $bundle "sion-gpui-libs") -File |
        Where-Object { $_.Name -like "transcribe*.dll" -or $_.Name -like "ggml*.dll" })
    foreach ($dll in $asr) { Move-Item $dll.FullName (Join-Path $bundle $dll.Name) -Force }
    $hasEngine = @($asr | Where-Object { $_.Name -like "transcribe*.dll" }).Count
    $hasBase = @($asr | Where-Object { $_.Name -eq "ggml-base.dll" -or $_.Name -eq "ggml.dll" }).Count
    $hasCpu = @($asr | Where-Object { $_.Name -like "ggml-cpu-*.dll" }).Count
    if ($hasEngine -eq 0 -or $hasBase -lt 2 -or $hasCpu -eq 0) {
        Fail "DLL de transcription manquantes (transcribe: $hasEngine, ggml/ggml-base: $hasBase, variantes CPU: $hasCpu)"
    }
    $readme = Join-Path $RepoDir "docs\migration-gpui.md"
    if (Test-Path $readme) { Copy-Item $readme (Join-Path $bundle "LISEZ-MOI.md") -Force }
    $video = Join-Path $RepoDir "docs\video-gpui.md"
    if (Test-Path $video) { Copy-Item $video (Join-Path $bundle "LECTEUR-VIDEO.md") -Force }
    foreach ($licenseFile in @("LICENSE-MIT", "LICENSE-APACHE")) {
        $source = Join-Path $RepoDir $licenseFile
        if (Test-Path $source) { Copy-Item $source (Join-Path $bundle $licenseFile) -Force }
    }
    # Notices of the models embedded in the binary (Silero VAD, camera detection).
    foreach ($notice in @("transcription-NOTICES.txt", "camera-NOTICES.txt")) {
        $source = Join-Path $RepoDir "src-tauri\resources\$notice"
        if (Test-Path $source) { Copy-Item $source (Join-Path $bundle $notice) -Force }
    }
    @(
        "@echo off",
        "rem Sion GPUI - FFmpeg est statique dans sion-gpui-libs\sion_video.dll ; aucun ffmpeg.exe requis.",
        "start `"`" `"%~dp0sion-gpui.exe`" %*"
    ) | Set-Content (Join-Path $bundle "lancer.cmd") -Encoding ASCII

    # An ffmpeg program in the archive would make the criterion (machine without
    # ffmpeg) impossible to check: the package must refuse it.
    $forbidden = Get-ChildItem $bundle -Recurse -File -Include "ffmpeg.exe", "ffprobe.exe", "ffplay.exe"
    if ($forbidden) {
        Fail ("programme FFmpeg present dans le paquet : " + (($forbidden | ForEach-Object FullName) -join ", "))
    }

    $required = @(
        "sion-gpui.exe",
        "sion-gpui-libs\sion_video.dll",
        "sion-gpui-libs\FFMPEG-LICENSE.txt"
    )
    foreach ($relative in $required) {
        if (-not (Test-Path (Join-Path $bundle $relative))) {
            Fail "paquet incomplet : $relative manquant"
        }
    }

    # Check of the import table when dumpbin is available: the module must only
    # depend on Windows system DLLs, never on an av*/sw* DLL (which no longer
    # exists in the package) nor on the MinGW runtime.
    $dumpbin = Get-Command dumpbin -ErrorAction SilentlyContinue
    if ($dumpbin) {
        $imports = & $dumpbin.Source /nologo /dependents (Join-Path $bundle "sion-gpui-libs\sion_video.dll")
        $safe = '^(api-ms-win-[a-z0-9-]+|kernel32|kernelbase|user32|gdi32|advapi32|shell32|shlwapi|ole32|oleaut32|uuid|bcrypt|bcryptprimitives|crypt32|secur32|ws2_32|wsock32|psapi|vfw32|strmiids|msvcrt|ntdll|userenv|setupapi|winmm|avicap32|comdlg32|comctl32|dwmapi|imm32|oleacc|powrprof|uxtheme|version|wldap32|wininet|wintrust|iphlpapi|dnsapi|netapi32|normaliz|rpcrt4)\.dll$'
        $foreign = $imports | Where-Object { $_ -match '^\s+\S+\.dll\s*$' } |
            ForEach-Object { $_.Trim() } | Where-Object { $_ -notmatch $safe }
        if ($foreign) {
            Fail ("sion_video.dll importe des DLL non systeme : " + ($foreign -join ", "))
        }
    } else {
        Write-Host "[paquet] dumpbin absent : imports du module non verifies (non bloquant)" -ForegroundColor Yellow
    }

    $archive = Join-Path $OutputDir "sion-gpui-windows-x64.zip"
    if (Test-Path $archive) { Remove-Item $archive -Force }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [System.IO.Compression.ZipFile]::CreateFromDirectory($staging, $archive, [System.IO.Compression.CompressionLevel]::Optimal, $false)
    $hash = (Get-FileHash $archive -Algorithm SHA256).Hash.ToLower()
    "$hash  $(Split-Path -Leaf $archive)" | Set-Content "$archive.sha256" -Encoding ASCII

    $total = (Get-ChildItem $bundle -Recurse -File | Measure-Object Length -Sum).Sum
    $moduleBytes = (Get-Item (Join-Path $bundle "sion-gpui-libs\sion_video.dll")).Length
    Write-Host ("[paquet] module {0:N1} Mo ; {1:N1} Mo installes, archive {2:N1} Mo" -f ($moduleBytes / 1MB), ($total / 1MB), ((Get-Item $archive).Length / 1MB)) -ForegroundColor Green
    Write-Host "[paquet] $archive" -ForegroundColor Green
    Write-Host "[paquet] sha256 $hash" -ForegroundColor Green
} finally {
    if (Test-Path $staging) { Remove-Item $staging -Recurse -Force }
}

# Explicit exit code: otherwise the caller would read that of the last native
# command (9009 from the Python shortcut of the Microsoft Store, for instance).
exit 0
