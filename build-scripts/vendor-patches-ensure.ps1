# vendor/ n'est pas suivi par git : les dependances corrigees sont generees
# depuis crates.io + vendor-patches/ par build-scripts/vendor-patches.py
# (`ensure` ne lit que les tampons quand tout est a jour). Appele par les
# scripts de build Windows avant cargo.
#
# Sans Python 3.11+, les dossiers deja presents (copies depuis Linux avec leur
# tampon .sion-vendor.json) sont utilises tels quels ; s'ils manquent, echec.

param(
    # Fichier dont l'absence signifie "vendor/ jamais genere".
    [Parameter(Mandatory = $true)][string]$Probe
)

$ErrorActionPreference = "Stop"
$RepoDir = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$Tool = Join-Path $RepoDir "build-scripts\vendor-patches.py"

foreach ($candidate in @("py -3", "python", "python3")) {
    $parts = $candidate -split " "
    if (-not (Get-Command $parts[0] -ErrorAction SilentlyContinue)) { continue }
    $arguments = @($parts | Select-Object -Skip 1) + @($Tool, "ensure")
    # Sortie lue puis affichee : l'alias du Microsoft Store ecrit un message
    # d'installation a taire. "Continue" le temps de l'appel, sinon Windows
    # PowerShell 5.1 change la premiere ligne de stderr en erreur fatale.
    $previous = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    $output = & $parts[0] @arguments 2>&1
    $code = $LASTEXITCODE
    $ErrorActionPreference = $previous
    # 9009 : alias "python" du Microsoft Store, pas un vrai Python.
    if ($code -eq 9009) { continue }
    $output | ForEach-Object { Write-Host "$_" }
    if ($code -eq 0) { return }
    throw "vendor-patches.py ensure a echoue (code $code)"
}

if (-not (Test-Path (Join-Path $RepoDir $Probe))) {
    throw "Python 3.11+ introuvable et $Probe absent : installer Python, ou copier les dossiers vendor generes sur Linux."
}
Write-Host "  ATTENTION: Python introuvable, dossiers vendor utilises tels quels." -ForegroundColor Yellow
