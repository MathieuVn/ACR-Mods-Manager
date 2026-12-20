; Inno Setup script for ACR Mods Manager.
; Build: ISCC.exe /DAppVersion=0.1.0 installer\acr-mods-manager.iss  (after `cargo build --release`)

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

[Setup]
AppId={{6B1C2E8A-4F3D-4C9B-9A57-2D6E1F0C8B41}
AppName=ACR Mods Manager
AppVersion={#AppVersion}
AppPublisher=ACR Mods Manager contributors
DefaultDirName={autopf}\ACR Mods Manager
DefaultGroupName=ACR Mods Manager
DisableProgramGroupPage=yes
; Per-user install by default: no admin prompt. The user can still pick "all users".
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
LicenseFile=..\LICENSE
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\acr-mods-manager.exe
OutputDir=..\dist
OutputBaseFilename=ACR-Mods-Manager-{#AppVersion}-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "..\target\release\acr-mods-manager.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\ACR Mods Manager"; Filename: "{app}\acr-mods-manager.exe"
Name: "{autodesktop}\ACR Mods Manager"; Filename: "{app}\acr-mods-manager.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\acr-mods-manager.exe"; Description: "{cm:LaunchProgram,ACR Mods Manager}"; Flags: nowait postinstall skipifsilent
