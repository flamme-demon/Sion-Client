# vendor/ is not tracked by git: the patched dependencies are generated from
# crates.io + vendor-patches/ by build-scripts/vendor-patches.py (`ensure` only
# reads the stamps when everything is up to date). Called by the Windows build
# scripts before cargo.
#
# Without Python 3.11+, the folders already there (copied from Linux with their
# .sion-vendor.json stamp) are used as they are; if they are missing, it fails.

param(
    # File whose absence means "vendor/ never generated".
    [Parameter(Mandatory = $true)][string]$Probe
)

$ErrorActionPreference = "Stop"
$RepoDir = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$Tool = Join-Path $RepoDir "build-scripts\vendor-patches.py"

foreach ($candidate in @("py -3", "python", "python3")) {
    $parts = $candidate -split " "
    if (-not (Get-Command $parts[0] -ErrorAction SilentlyContinue)) { continue }
    $arguments = @($parts | Select-Object -Skip 1) + @($Tool, "ensure")
    # Output read then shown: the Microsoft Store alias writes an installation
    # message that must be silenced. "Continue" during the call, or Windows
    # PowerShell 5.1 turns the first line of stderr into a fatal error.
    $previous = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    $output = & $parts[0] @arguments 2>&1
    $code = $LASTEXITCODE
    $ErrorActionPreference = $previous
    # 9009: "python" alias of the Microsoft Store, not a real Python.
    if ($code -eq 9009) { continue }
    $output | ForEach-Object { Write-Host "$_" }
    if ($code -eq 0) { return }
    throw "vendor-patches.py ensure a echoue (code $code)"
}

if (-not (Test-Path (Join-Path $RepoDir $Probe))) {
    throw "Python 3.11+ introuvable et $Probe absent : installer Python, ou copier les dossiers vendor generes sur Linux."
}
Write-Host "  ATTENTION: Python introuvable, dossiers vendor utilises tels quels." -ForegroundColor Yellow
