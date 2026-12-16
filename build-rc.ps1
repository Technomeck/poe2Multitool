# Builds a release candidate (RC, shown as "PoE2 MultiTool BETA <name>") of the current feature branch and installs it next to the normal
# app, e.g. 0.1.7-memmo.rc from feature/memmo while 0.1.6 stays installed. The RC has its own
# start-menu entry ("PoE2 MultiTool BETA memmo"), its own settings (its first start copies the normal
# app's) and no auto-update. Nothing is committed, pushed or uploaded.
#   .\build-rc.ps1                  next patch version + branch name  -> 0.1.7-memmo.rc
#   .\build-rc.ps1 -Version 0.2.0   other version                     -> 0.2.0-memmo.rc
#   .\build-rc.ps1 -NoInstall       only build dist\PoE2-MultiTool-BETA-Setup-0.1.7-memmo.rc.exe
# Built only from a commit (clean working tree), so it is clear which code was tested.
# Tested, verified and approved in the RC app? Then: .\merge-rc.ps1
param([string]$Version, [string]$Name, [switch]$NoInstall)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')

function Invoke-Checked([string]$what, [scriptblock]$cmd) {
    & $cmd
    if ($LASTEXITCODE -ne 0) { throw "$what fehlgeschlagen (Exit-Code $LASTEXITCODE)" }
}

# ---- branch, name and version
$branch = git rev-parse --abbrev-ref HEAD
if ($branch -eq 'HEAD') { throw "Kein Branch ausgecheckt (detached HEAD). Bitte erst den Feature-Branch auschecken." }
if ($branch -in 'main', 'master') { throw "Eine RC wird aus einem Feature-Branch gebaut, nicht aus $branch." }

if (-not $Name) { $Name = ($branch -split '/')[-1] }
$Name = ($Name.ToLower() -replace '[^a-z0-9]+', '-').Trim('-')
if (-not $Name) { throw "Aus '$branch' ergibt sich kein RC-Name. Bitte -Name angeben, z. B. -Name memmo" }

$current = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
if (-not $Version) {
    $p = ($current -split '-')[0] -split '\.'
    $Version = "$($p[0]).$($p[1]).$([int]$p[2] + 1)"
}
if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "Version bitte als X.Y.Z angeben, z. B. 0.2.0" }
$rcVersion = "$Version-$Name.rc"

# ---- only from a commit
$dirty = git status --porcelain
if ($dirty) {
    throw "Es gibt noch nicht committete Änderungen:`n$($dirty -join "`n")`nBitte erst committen: die RC wird nur aus einem Commit gebaut, damit klar ist, was getestet wurde."
}
$commit = git rev-parse HEAD
$short = git rev-parse --short HEAD

$iscc = @(
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup nicht gefunden (winget install JRSoftware.InnoSetup)' }

# ---- test and build into target\rc (the normal build in target\release stays as it is).
# The variables are only set for this build and removed again afterwards.
Write-Host "RC $rcVersion aus $branch ($short)" -ForegroundColor Cyan
$env:POE2MT_RC = $Name
$env:POE2MT_VERSION = $rcVersion
$env:CARGO_TARGET_DIR = Join-Path $PSScriptRoot 'target\rc'
try {
    Write-Host "Teste..." -ForegroundColor Cyan
    Invoke-Checked 'cargo test' { cargo test --release --quiet }
    Write-Host "Baue..." -ForegroundColor Cyan
    Invoke-Checked 'cargo build' { cargo build --release }
} finally {
    Remove-Item Env:POE2MT_RC, Env:POE2MT_VERSION, Env:CARGO_TARGET_DIR -ErrorAction SilentlyContinue
}

Write-Host "Baue Installer..." -ForegroundColor Cyan
Invoke-Checked 'Installer' { & $iscc /Qp "/DAppVersion=$rcVersion" "/DRcName=$Name" installer.iss }
$setup = "dist\PoE2-MultiTool-BETA-Setup-$rcVersion.exe"
if (-not (Test-Path $setup)) { throw "$setup wurde nicht erzeugt" }

# ---- remember which commit this RC is: merge-rc.ps1 only merges exactly that
[ordered]@{
    name    = $Name
    version = $rcVersion
    branch  = $branch
    commit  = $commit
    built   = (Get-Date).ToString('yyyy-MM-dd HH:mm')
} | ConvertTo-Json | Set-Content "dist\rc-$Name.json" -Encoding utf8

if ($NoInstall) {
    Write-Host "Fertig: $setup" -ForegroundColor Green
    return
}

# silent install; replaces an older build of this RC, never the normal app, and starts the RC
Write-Host "Installiere..." -ForegroundColor Cyan
# WaitForExit, not -Wait: -Wait would also wait for the RC app the installer starts at the end
$p = Start-Process $setup -ArgumentList '/SILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -PassThru
$p.WaitForExit()
if ($p.ExitCode -ne 0) { throw "Installation fehlgeschlagen (Exit-Code $($p.ExitCode))" }

Write-Host ""
Write-Host "Fertig: BETA $rcVersion ($short) ist installiert und gestartet." -ForegroundColor Green
Write-Host "  Startmenü: PoE2 MultiTool BETA $Name  (eigene Einstellungen, kein Auto-Update)"
Write-Host "  Läuft die normale App auch, reagieren beide auf dieselben Hotkeys: zum Testen die normale im Tray beenden."
Write-Host "  Getestet, verifiziert und abgesegnet?  .\merge-rc.ps1"
