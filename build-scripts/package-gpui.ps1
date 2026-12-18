# Sion GPUI - paquet Windows autonome (sans ffmpeg.exe).
#
# `sion_video.dll` est cross-compile depuis Linux (build-scripts/build-gpui-video-win.sh,
# FFmpeg 9.0.2 statique) : la machine Windows ne construit plus que
# sion-gpui.exe (MSVC) et assemble le paquet. Le dossier sion-gpui-libs ne
# contient que le module, FFMPEG-LICENSE.txt et FFMPEG-STATIC.txt : plus aucune
# DLL av*/sw* a livrer.
#
# Usage :
#   .\build-scripts\package-gpui.ps1 -VideoModule C:\sg\sion_video.dll
#   .\build-scripts\package-gpui.ps1 -SkipBuild -TargetDir C:\sion\src-tauri\target
#
# -VideoModule pointe la DLL produite sur Linux (ou deja deposee dans
# <TargetDir>\release\sion-gpui-libs\sion_video.dll). -SkipBuild empaquette un
# binaire deja construit (utile apres un build manuel).
# Le paquet Tauri (src-tauri\resources) n'est jamais reutilise : ses DLL
# appartiennent a l'autre client.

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

# Interpreteur Python utilisable (le raccourci du Microsoft Store repond
# a Get-Command mais echoue a l'execution).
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
    # Comme run-gpui.sh sous Linux, la sortie cargo est relue par
    # check-gpui-warnings.py : un avertissement de sion-gpui, sion-matrix ou
    # sion-video fait echouer le paquet. Les lignes sont affichees au fil de
    # l'eau puis ecrites en UTF-8 (Tee-Object ecrit en UTF-16 sous
    # PowerShell 5.1) ; stderr ne doit pas interrompre le build (5.1 en fait
    # une erreur avec ErrorActionPreference = Stop).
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
    # La licence et la trace du build statique accompagnent la DLL produite
    # sur Linux (build-ffmpeg-static.sh les pose a cote du module).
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

# Le lot B supprime les sept DLL FFmpeg partagees : leur presence signifie
# qu'un module non statique a ete fourni.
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

    # Transcription locale : sion-gpui.exe importe transcribe.dll au demarrage,
    # et le chargeur Windows ne cherche pas dans sion-gpui-libs\ (sans elle,
    # l'exe ne demarre pas : 0xC0000135). init_backends_default cherche les
    # variantes ggml-cpu-*.dll dans le dossier de transcribe.dll : toute la
    # famille va donc a cote de l'exe, comme dans l'installeur Tauri.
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
    # Notices des modeles embarques dans le binaire (Silero VAD, detection camera).
    foreach ($notice in @("transcription-NOTICES.txt", "camera-NOTICES.txt")) {
        $source = Join-Path $RepoDir "src-tauri\resources\$notice"
        if (Test-Path $source) { Copy-Item $source (Join-Path $bundle $notice) -Force }
    }
    @(
        "@echo off",
        "rem Sion GPUI - FFmpeg est statique dans sion-gpui-libs\sion_video.dll ; aucun ffmpeg.exe requis.",
        "start `"`" `"%~dp0sion-gpui.exe`" %*"
    ) | Set-Content (Join-Path $bundle "lancer.cmd") -Encoding ASCII

    # Un programme ffmpeg dans l'archive rendrait la verification du critere
    # (machine sans ffmpeg) impossible : le paquet doit le refuser.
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

    # Verification du tableau d'imports quand dumpbin est disponible : le
    # module ne doit dependre que de DLL systeme Windows, jamais d'une DLL
    # av*/sw* (qui n'existe plus dans le paquet) ni du runtime MinGW.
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

# Code de sortie explicite : sinon l'appelant lirait celui de la derniere
# commande native (9009 du raccourci Python du Microsoft Store, par exemple).
exit 0
