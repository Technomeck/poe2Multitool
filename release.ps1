# Publishes a new version, built on this PC (about 2-3 minutes):
# checks the changelog, bumps the version, tests, builds the installer, commits, tags, pushes
# and uploads the installer as a GitHub release (text = the CHANGELOG.md entry).
# Every installed app then shows "Neue Version verfügbar" with that text on its next start.
#   1. add a section "## 0.2.0 – <date>" at the top of CHANGELOG.md
#   2. .\release.ps1 0.2.0
# Needs the GitHub CLI once: winget install GitHub.cli ; gh auth login
param([Parameter(Mandatory)][string]$Version)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')

function Invoke-Checked([string]$what, [scriptblock]$cmd) {
    & $cmd
    if ($LASTEXITCODE -ne 0) { throw "$what fehlgeschlagen (Exit-Code $LASTEXITCODE)" }
}

if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "Version bitte als X.Y.Z angeben, z. B. 0.2.0" }

# ---- checks before anything is changed
if (-not (Get-Command gh -ErrorAction SilentlyContinue)) {
    throw "GitHub CLI fehlt. Einmalig: winget install GitHub.cli  und danach  gh auth login"
}
gh auth status 2>$null | Out-Null
if ($LASTEXITCODE -ne 0) { throw "GitHub CLI ist nicht angemeldet. Bitte einmalig: gh auth login" }

$remote = git remote get-url origin
if ($remote -notmatch 'github\.com[:/](.+?)(\.git)?$') { throw "Kein GitHub-Remote gefunden" }
$repo = $Matches[1]

# the changelog entry becomes the release text and the text of the in-app update dialog
$changelog = Get-Content CHANGELOG.md -Raw
$m = [regex]::Match($changelog, "(?ms)^## \[?$([regex]::Escape($Version))\]?[^\r\n]*\r?\n(.*?)(?=^## |\z)")
if (-not $m.Success -or -not $m.Groups[1].Value.Trim()) {
    throw "CHANGELOG.md hat keinen Abschnitt '## $Version'. Bitte erst eintragen, was sich geändert hat."
}
$notes = $m.Groups[1].Value.Trim()

# only CHANGELOG.md may be uncommitted (so it can be written right before releasing)
$dirty = git status --porcelain | Where-Object { $_ -notmatch 'CHANGELOG\.md$' }
if ($dirty) { throw "Es gibt noch nicht committete Änderungen:`n$($dirty -join "`n")`nBitte erst committen." }
if (git tag --list "v$Version") { throw "Das Tag v$Version gibt es schon. Bitte eine höhere Version nehmen." }

# the app must not be running from target\release while it is rebuilt
Get-Process poe2-multitool -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -like "$PSScriptRoot\target\*" } |
    ForEach-Object { Stop-Process -Id $_.Id }

# ---- bump only the package version (the first 'version = ' line, inside [package])
$toml = Get-Content Cargo.toml -Raw
$re = [regex]::new('(?m)^version = ".+?"')
Set-Content Cargo.toml $re.Replace($toml, "version = `"$Version`"", 1) -NoNewline

try {
    Write-Host "Teste..." -ForegroundColor Cyan
    Invoke-Checked 'cargo test' { cargo test --release --quiet }
    Write-Host "Baue Installer..." -ForegroundColor Cyan
    & .\build.ps1
} catch {
    git checkout -- Cargo.toml Cargo.lock 2>$null
    throw
}
$setup = "dist\PoE2-MultiTool-Setup-$Version.exe"
if (-not (Test-Path $setup)) { throw "$setup wurde nicht erzeugt" }

# ---- publish
Invoke-Checked 'git add' { git add Cargo.toml Cargo.lock CHANGELOG.md }
Invoke-Checked 'git commit' { git commit -m "Release v$Version" }
Invoke-Checked 'git tag' { git tag -a "v$Version" -m "Release v$Version" }
Invoke-Checked 'git push' { git push }
Invoke-Checked 'git push tag' { git push origin "v$Version" }

$notesFile = "dist\release-notes-$Version.md"
Set-Content $notesFile $notes -Encoding utf8
Write-Host "Lade Installer hoch..." -ForegroundColor Cyan
Invoke-Checked 'gh release create' {
    gh release create "v$Version" $setup --repo $repo --title "PoE2 MultiTool v$Version" --notes-file $notesFile --latest
}
Write-Host "Fertig: https://github.com/$repo/releases/tag/v$Version" -ForegroundColor Green
