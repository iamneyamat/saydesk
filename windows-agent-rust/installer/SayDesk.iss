; SayDesk Windows installer (Inno Setup 6.3+).
;
; Build (from windows-agent-rust\):
;   cargo build --release -p agent-app
;   ISCC.exe installer\SayDesk.iss
; Output: installer\output\SayDesk-Setup.exe
;
; Per-user install: no admin rights, installs under
; %LOCALAPPDATA%\Programs\SayDesk. Classic Next-Next-Install wizard:
; Welcome -> [License] -> Folder -> Options (desktop shortcut /
; autostart) -> Ready -> Install -> Finish (launch SayDesk).
;
; Keep MyAppVersion in sync with crates\agent-app\Cargo.toml, or pass
; it at compile time:  ISCC.exe /DMyAppVersion=2.0.0 installer\SayDesk.iss
; (must stay a 3-part version; VersionInfoVersion appends ".0").

#define MyAppName "SayDesk"
#ifndef MyAppVersion
  #define MyAppVersion "2.6.0"
#endif
#define MyAppExeName "saydesk.exe"

[Setup]
; AppId identifies the app for upgrades/uninstall. Never change it,
; or Windows will treat a new build as a different app.
AppId={{F7F53EA5-1A05-42B3-9DCE-C3BBDA006079}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppName}
VersionInfoVersion={#MyAppVersion}.0
VersionInfoProductName={#MyAppName}
VersionInfoProductVersion={#MyAppVersion}.0

; Per-user, no elevation prompt.
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
UsePreviousAppDir=yes
UsePreviousTasks=yes

; x64 Windows 10 or newer (the Rust build is x64).
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0

; License page only when a LICENSE file actually exists next to the
; Rust workspace or at the repo root; otherwise the page is skipped.
#if FileExists("..\LICENSE")
LicenseFile=..\LICENSE
#elif FileExists("..\LICENSE.txt")
LicenseFile=..\LICENSE.txt
#elif FileExists("..\..\LICENSE")
LicenseFile=..\..\LICENSE
#elif FileExists("..\..\LICENSE.txt")
LicenseFile=..\..\LICENSE.txt
#endif

; Wizard pages: keep the standard Next-Next-Install flow.
DisableWelcomePage=no
DisableDirPage=no
DisableReadyPage=no
DisableFinishedPage=no
WizardStyle=modern
ShowLanguageDialog=no

; If SayDesk is running (e.g. in the tray) during an upgrade or
; uninstall, ask Windows to close it so the exe is not locked.
CloseApplications=yes
RestartApplications=no

SetupIconFile=..\assets\app.ico
UninstallDisplayName={#MyAppName}
UninstallDisplayIcon={app}\{#MyAppExeName}
OutputDir=output
OutputBaseFilename=SayDesk-Setup
Compression=lzma2/ultra64
SolidCompression=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: unchecked
Name: "autostart"; Description: "Start SayDesk automatically when I sign in to Windows (minimized to the system tray)"; GroupDescription: "Startup:"

[Files]
Source: "..\target\release\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"; Tasks: desktopicon
; Right click on a file > Send to > My phone.
Name: "{usersendto}\My phone (SayDesk)"; Filename: "{app}\{#MyAppExeName}"; Parameters: "--send-to-phone"; IconFilename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"

[Registry]
; Autostart for the current user only; removed on uninstall.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "{#MyAppName}"; ValueData: """{app}\{#MyAppExeName}"" --minimized"; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#MyAppName}}"; Flags: nowait postinstall skipifsilent

[Code]
// The autostart checkbox is authoritative: if the user unticks it on a
// reinstall/upgrade, remove any Run value an earlier install created
// (the [Registry] entry above only writes, it never deletes on its own).
procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
  begin
    if not WizardIsTaskSelected('autostart') then
      RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', '{#MyAppName}');
  end;
end;
