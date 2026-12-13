# Builds the release exe and the installer into .\dist
#   .\build.ps1
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

# make freshly installed tools visible in this shell
$env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value

# The auto-updater needs to know the GitHub repository ("owner/repo"); taken from the git remote.
$remote = git remote get-url origin 2>$null
if ($remote -match 'github\.com[:/](.+?)(\.git)?$') {
    $env:POE2MT_REPO = $Matches[1]
    Write-Host "Update-Quelle: $env:POE2MT_REPO"
} else {
    Write-Warning 'Kein GitHub-Remote gefunden: dieser Build hat keinen Auto-Updater.'
}

cargo build --release
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }

$iscc = @(
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup nicht gefunden (winget install JRSoftware.InnoSetup)' }

& $iscc /Qp "/DAppVersion=$version" installer.iss
if ($LASTEXITCODE -ne 0) { throw 'Installer build failed' }

Write-Host "Fertig: dist\PoE2-MultiTool-Setup-$version.exe" -ForegroundColor Green
