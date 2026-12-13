# Merges the current feature branch into main, once its release candidate (build-rc.ps1) was
# checked, verified and approved in the RC app. Only exactly the tested code gets onto main:
#   1. pulls first: the feature branch and main
#   2. the branch must still be at the commit the RC was built from (newer commits are untested)
#   3. the branch must already contain all of main (otherwise main + branch would be code nobody
#      tested: then  git merge origin/main , build a new RC, test it, and start this again)
#   4. the developer confirms the approval
#   5. merge commit on main (records RC, commit and who approved it), push main
#   .\merge-rc.ps1
# Publishing is a separate step afterwards: .\release.ps1 0.1.7  or  .\release-actions.ps1 0.1.7
param([string]$Name)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')
$main = 'main'

function Invoke-Checked([string]$what, [scriptblock]$cmd) {
    & $cmd
    if ($LASTEXITCODE -ne 0) { throw "$what fehlgeschlagen (Exit-Code $LASTEXITCODE)" }
}

# ---- which branch and which RC
$branch = git rev-parse --abbrev-ref HEAD
if ($branch -eq 'HEAD') { throw "Kein Branch ausgecheckt (detached HEAD). Bitte den Feature-Branch auschecken." }
if ($branch -in 'main', 'master') { throw "Bitte den Feature-Branch auschecken, der gemergt werden soll (nicht $branch)." }

if (-not $Name) { $Name = ($branch -split '/')[-1] }
$Name = ($Name.ToLower() -replace '[^a-z0-9]+', '-').Trim('-')
$recordFile = "dist\rc-$Name.json"
if (-not (Test-Path $recordFile)) {
    throw "Für '$Name' wurde noch keine RC gebaut. Erst .\build-rc.ps1, in der RC-App testen, dann dieses Skript."
}
$rc = Get-Content $recordFile -Raw | ConvertFrom-Json
if ($rc.branch -ne $branch) { throw "Die RC $($rc.version) wurde aus $($rc.branch) gebaut, nicht aus $branch." }
$rcShort = $rc.commit.Substring(0, 7)

$dirty = git status --porcelain
if ($dirty) { throw "Es gibt noch nicht committete Änderungen:`n$($dirty -join "`n")`nBitte erst committen oder verwerfen." }

# ---- 1. pull first
Write-Host "Hole den aktuellen Stand von GitHub..." -ForegroundColor Cyan
Invoke-Checked 'git fetch' { git fetch origin --prune }
git ls-remote --exit-code --heads origin $branch | Out-Null
if ($LASTEXITCODE -eq 0) {
    Invoke-Checked "git pull $branch" { git pull --ff-only origin $branch }
}

# ---- 2. still exactly the tested code?
$head = git rev-parse HEAD
if ($head -ne $rc.commit) {
    $new = git log --oneline "$($rc.commit)..HEAD"
    throw "$branch steht nicht mehr auf dem Commit der RC $($rc.version) ($rcShort). Diese Commits sind ungetestet:`n$($new -join "`n")`nBitte .\build-rc.ps1, in der RC-App testen, dann erneut .\merge-rc.ps1"
}

# ---- 3. does the branch contain all of main?
git merge-base --is-ancestor "origin/$main" HEAD
if ($LASTEXITCODE -ne 0) {
    $missing = git log --oneline "HEAD..origin/$main"
    throw "$main hat Commits, die nicht in der getesteten RC stecken:`n$($missing -join "`n")`nBitte  git merge origin/$main  (Konflikte lösen, committen), dann .\build-rc.ps1, testen und erneut .\merge-rc.ps1"
}

# ---- 4. approval
$approver = git config user.name
Write-Host ""
Write-Host "BETA $($rc.version)  –  Branch $branch, Commit $rcShort, gebaut $($rc.built)" -ForegroundColor Yellow
$answer = Read-Host "Hast du diese BETA in der Test-App geprüft, verifiziert und gibst sie für $main frei? Zum Bestätigen 'ja' eingeben"
if ($answer.Trim().ToLower() -ne 'ja') { throw "Abgebrochen: nicht freigegeben. Es wurde nichts geändert." }

# ---- 5. merge into the freshly pulled main, push
Invoke-Checked "git checkout $main" { git checkout $main }
try {
    Invoke-Checked "git pull $main" { git pull --ff-only origin $main }
    # main may have changed since the check above (or has local commits): same rule again
    git merge-base --is-ancestor $main $branch
    if ($LASTEXITCODE -ne 0) {
        throw "$main enthält Commits, die nicht in der RC stecken. Bitte $main in $branch mergen, neue RC bauen und testen."
    }
    $msg = "Merge ${branch}: BETA $($rc.version) getestet und freigegeben`n`nRC-Commit: $($rc.commit)`nFreigegeben von: $approver"
    git merge --no-ff $branch -m $msg
    if ($LASTEXITCODE -ne 0) {
        git merge --abort 2>$null
        throw "Merge fehlgeschlagen."
    }
    git push origin $main
    if ($LASTEXITCODE -ne 0) {
        git reset --keep HEAD~1   # undo the local merge commit; main is as before
        throw "Push von $main abgelehnt (vermutlich hat sich $main gerade geändert). Bitte das Skript erneut starten."
    }
} catch {
    git checkout $branch 2>$null | Out-Null
    throw
}

$base = ($rc.version -split '-')[0]
Write-Host ""
Write-Host "Fertig: $branch ist auf $main gemergt und gepusht (du bist jetzt auf $main)." -ForegroundColor Green
Write-Host "  Veröffentlichen: Abschnitt '## $base' in CHANGELOG.md eintragen, dann .\release.ps1 $base  oder  .\release-actions.ps1 $base"
