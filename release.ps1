# Publishes a new version: bumps Cargo.toml, commits, tags and pushes.
# GitHub Actions then builds the installer and creates the release; every installed app
# shows "Neue Version verfügbar" on its next start.
#   .\release.ps1 0.2.0
param([Parameter(Mandatory)][string]$Version)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "Version bitte als X.Y.Z angeben, z. B. 0.2.0" }
if (git status --porcelain) { throw 'Es gibt noch nicht committete Änderungen. Bitte erst committen.' }

$toml = Get-Content Cargo.toml -Raw
$toml = [regex]::Replace($toml, '(?m)^version = ".+?"', "version = `"$Version`"", 1)
Set-Content Cargo.toml $toml -NoNewline
cargo update -p poe2-multitool --offline 2>$null | Out-Null

git add Cargo.toml Cargo.lock
git commit -m "Release v$Version"
git tag "v$Version"
git push
git push origin "v$Version"
Write-Host "v$Version gepusht. Den Build siehst du unter GitHub -> Actions." -ForegroundColor Green
