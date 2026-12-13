# Publishes a new version: checks the changelog, bumps the version, tests, commits, tags and pushes.
# GitHub Actions then builds the installer and creates the release (text = the CHANGELOG.md entry);
# every installed app shows "Neue Version verfügbar" with that text on its next start.
#   1. add a section "## 0.2.0 – <date>" at the top of CHANGELOG.md
#   2. .\release.ps1 0.2.0
param([Parameter(Mandatory)][string]$Version)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

function Invoke-Checked([string]$what, [scriptblock]$cmd) {
    & $cmd
    if ($LASTEXITCODE -ne 0) { throw "$what fehlgeschlagen (Exit-Code $LASTEXITCODE)" }
}

if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "Version bitte als X.Y.Z angeben, z. B. 0.2.0" }

# the changelog entry becomes the release text and the text of the in-app update dialog
$changelog = Get-Content CHANGELOG.md -Raw
if ($changelog -notmatch "(?m)^## \[?$([regex]::Escape($Version))\]?") {
    throw "CHANGELOG.md hat keinen Abschnitt '## $Version'. Bitte erst eintragen, was sich geändert hat."
}

# only CHANGELOG.md may be uncommitted (so it can be written right before releasing)
$dirty = git status --porcelain | Where-Object { $_ -notmatch 'CHANGELOG\.md$' }
if ($dirty) { throw "Es gibt noch nicht committete Änderungen:`n$($dirty -join "`n")`nBitte erst committen." }

if (git tag --list "v$Version") { throw "Das Tag v$Version gibt es schon. Bitte eine höhere Version nehmen." }

# bump only the package version (the first 'version = ' line, inside [package])
$toml = Get-Content Cargo.toml -Raw
$re = [regex]::new('(?m)^version = ".+?"')
$toml = $re.Replace($toml, "version = `"$Version`"", 1)
Set-Content Cargo.toml $toml -NoNewline

# never tag something that does not build
Write-Host "Teste den Build lokal..." -ForegroundColor Cyan
Invoke-Checked 'cargo test' { cargo test --release --quiet }

Invoke-Checked 'git add' { git add Cargo.toml Cargo.lock CHANGELOG.md }
Invoke-Checked 'git commit' { git commit -m "Release v$Version" }
Invoke-Checked 'git tag' { git tag -a "v$Version" -m "Release v$Version" }
Invoke-Checked 'git push' { git push }
Invoke-Checked 'git push tag' { git push origin "v$Version" }
Write-Host "v$Version gepusht. Den Build siehst du unter GitHub -> Actions (ca. 5-10 Minuten)." -ForegroundColor Green
