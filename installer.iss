; Inno Setup script for PoE2 MultiTool.
; Built by build.ps1 (local) or .github/workflows/release*.yml (GitHub):
;   ISCC.exe /DAppVersion=0.1.0 installer.iss
; Release candidate (build-rc.ps1), installs next to the normal app:
;   ISCC.exe /DAppVersion=0.1.7-memmo.rc /DRcName=memmo installer.iss
; Installs per user (no admin prompt), so the auto-updater can run it silently.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifdef RcName
  ; own AppId, folder, exe name and autostart entry: installing or uninstalling an RC
  ; never touches the normal app (the installer kills running instances by exe name)
  #define AppName "PoE2 MultiTool BETA " + RcName
  #define AppExe "poe2-multitool-beta-" + RcName + ".exe"
  #define AppIdValue "PoE2MultiTool-BETA-" + RcName
  #define AppDir "PoE2 MultiTool BETA " + RcName
  #define RunValue "PoE2MultiTool-BETA-" + RcName
  #define SourceExe "target\rc\release\poe2-multitool.exe"
  #define SetupName "PoE2-MultiTool-BETA-Setup-" + AppVersion
#else
  #define AppName "PoE2 MultiTool"
  #define AppExe "poe2-multitool.exe"
  #define AppIdValue "{{8F3C2A51-6B7D-4E2A-9C1F-5D2E7A9B4C31}"
  #define AppDir "PoE2 MultiTool"
  #define RunValue "PoE2MultiTool"
  #define SourceExe "target\release\poe2-multitool.exe"
  #define SetupName "PoE2-MultiTool-Setup-" + AppVersion
#endif

[Setup]
AppId={#AppIdValue}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=PoE2 MultiTool
DefaultDirName={localappdata}\Programs\{#AppDir}
DisableProgramGroupPage=yes
DisableDirPage=yes
DisableWelcomePage=no
PrivilegesRequired=lowest
OutputDir=dist
OutputBaseFilename={#SetupName}
SetupIconFile=assets\app.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=force
RestartApplications=no
ShowLanguageDialog=no
LanguageDetectionMethod=uilanguage

[Languages]
Name: "german"; MessagesFile: "compiler:Languages\German.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
german.AutoStart=Mit Windows starten
english.AutoStart=Start with Windows

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked
Name: "autostart"; Description: "{cm:AutoStart}"; Flags: unchecked

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "{#AppExe}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "{#RunValue}"; ValueData: """{app}\{#AppExe}"""; Flags: uninsdeletevalue; Tasks: autostart

[Run]
; also runs after a silent auto-update (/SILENT), which restarts the app
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM {#AppExe}"; Flags: runhidden; RunOnceId: "KillApp"

[Code]
// Ends a running instance right away (it would only hide into the tray on a normal close,
// which makes the Restart Manager wait ~30 s before it forces the shutdown).
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM {#AppExe}', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Sleep(300);
  Result := '';
end;