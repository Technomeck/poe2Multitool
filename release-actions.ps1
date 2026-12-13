# Publishes a new version, built on GitHub's Action Runner instead of this PC:
# checks the changelog, bumps the version, commits, pushes and starts the workflow
# .github/workflows/release-actions.yml. That one tests, builds the installer, sets the tag
# and uploads the release (text = the CHANGELOG.md entry); this script waits and shows its progress.
# Every installed app then shows "Neue Version verfügbar" with that text on its next start.
#   1. add a section "## 0.2.0 – <date>" at the top of CHANGELOG.md
#   2. .\release-actions.ps1 0.2.0
# If the run fails: fix it, commit, and start the script again with the same version.
# Needs the GitHub CLI once: winget install GitHub.cli ; gh auth login
# and the workflow file on the default branch (GitHub only offers workflows from there to start).
param([Parameter(Mandatory)][string]$Version)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')
$workflow = 'release-actions.yml'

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

$branch = git rev-parse --abbrev-ref HEAD
if ($branch -eq 'HEAD') { throw "Kein Branch ausgecheckt (detached HEAD). Bitte erst einen Branch auschecken." }

gh workflow view $workflow --repo $repo 2>$null | Out-Null
if ($LASTEXITCODE -ne 0) {
    throw "GitHub kennt den Workflow $workflow noch nicht. Er muss einmal auf dem Standard-Branch (main) liegen."
}

# the changelog entry becomes the release text and the text of the in-app update dialog
$changelog = Get-Content CHANGELOG.md -Raw
$m = [regex]::Match($changelog, "(?ms)^## \[?$([regex]::Escape($Version))\]?[^\r\n]*\r?\n(.*?)(?=^## |\z)")
if (-not $m.Success -or -not $m.Groups[1].Value.Trim()) {
    throw "CHANGELOG.md hat keinen Abschnitt '## $Version'. Bitte erst eintragen, was sich geändert hat."
}

# only CHANGELOG.md may be uncommitted (so it can be written right before releasing)
$dirty = git status --porcelain | Where-Object { $_ -notmatch 'CHANGELOG\.md$' }
if ($dirty) { throw "Es gibt noch nicht committete Änderungen:`n$($dirty -join "`n")`nBitte erst committen." }
if (git tag --list "v$Version") { throw "Das Tag v$Version gibt es schon. Bitte eine höhere Version nehmen." }
git ls-remote --exit-code --tags origin "refs/tags/v$Version" | Out-Null
if ($LASTEXITCODE -eq 0) { throw "Das Tag v$Version gibt es auf GitHub schon. Bitte eine höhere Version nehmen." }

# ---- bump only the package version (the first 'version = ' line, inside [package]).
# Already bumped (a previous run failed on GitHub)? Then this just builds again.
$current = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
if ($current -ne $Version) {
    $toml = Get-Content Cargo.toml -Raw
    $re = [regex]::new('(?m)^version = ".+?"')
    Set-Content Cargo.toml $re.Replace($toml, "version = `"$Version`"", 1) -NoNewline
    try {
        # writes the new version into Cargo.lock without building anything
        Invoke-Checked 'cargo update' { cargo update --workspace --offline --quiet }
    } catch {
        git checkout -- Cargo.toml Cargo.lock 2>$null
        throw
    }
} else {
    Write-Host "Cargo.toml steht schon auf ${Version}: baue erneut." -ForegroundColor Yellow
}

# ---- commit and push (the tag is set by the workflow, only when everything passed)
Invoke-Checked 'git add' { git add Cargo.toml Cargo.lock CHANGELOG.md }
git diff --cached --quiet
if ($LASTEXITCODE -ne 0) { Invoke-Checked 'git commit' { git commit -m "Release v$Version" } }
Invoke-Checked 'git push' { git push origin HEAD }
$sha = git rev-parse HEAD

# ---- start the workflow and find its run (runs that existed before are ignored)
function Get-RunIds {
    $json = gh run list --repo $repo --workflow $workflow --event workflow_dispatch --commit $sha --limit 20 --json databaseId
    if ($LASTEXITCODE -ne 0) { throw "gh run list fehlgeschlagen" }
    @($json | ConvertFrom-Json | ForEach-Object { $_.databaseId })
}
$before = Get-RunIds
Write-Host "Starte Build auf GitHub..." -ForegroundColor Cyan
Invoke-Checked 'gh workflow run' { gh workflow run $workflow --repo $repo --ref $branch -f "version=$Version" | Out-Null }

$runId = $null
for ($i = 0; $i -lt 30 -and -not $runId; $i++) {
    Start-Sleep -Seconds 2
    $runId = Get-RunIds | Where-Object { $_ -notin $before } | Select-Object -First 1
}
if (-not $runId) {
    throw "Der Workflow wurde gestartet, aber nicht gefunden. Bitte nachsehen: https://github.com/$repo/actions/workflows/$workflow"
}
Write-Host "Läuft: https://github.com/$repo/actions/runs/$runId" -ForegroundColor Cyan

# ---- wait for it
gh run watch $runId --repo $repo --exit-status --interval 10
if ($LASTEXITCODE -ne 0) {
    Write-Host "Der Build auf GitHub ist fehlgeschlagen. Log der fehlgeschlagenen Schritte:" -ForegroundColor Red
    gh run view $runId --repo $repo --log-failed | Select-Object -Last 40
    throw "Release v$Version nicht veröffentlicht. Fehler beheben, committen und dann erneut: .\release-actions.ps1 $Version"
}

git fetch origin tag "v$Version" --no-tags --quiet 2>$null
Write-Host "Fertig: https://github.com/$repo/releases/tag/v$Version" -ForegroundColor Green
