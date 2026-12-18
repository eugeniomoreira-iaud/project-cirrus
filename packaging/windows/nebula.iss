; Inno Setup script for the Windows installer. Built by .github/workflows/release.yml:
;   iscc /DVersion=0.1.0 /O<out-dir> /F<file-name> packaging\windows\nebula.iss
; Installs per user (no administrator rights) into %LOCALAPPDATA%\Programs\Nebula.

[Setup]
AppId={{8F1F0D3F-3CE2-4AF8-B7F0-F908F943A35E}
AppName=Nebula
AppVersion={#Version}
AppPublisher=Project Nebula
DefaultDirName={autopf}\Nebula
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayIcon={app}\nebula-app.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "..\..\target\release\nebula-app.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\NOTICE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\crates\nebula-app\assets\fonts\OFL-*.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\crates\nebula-app\assets\fonts\LICENSE-*.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Nebula"; Filename: "{app}\nebula-app.exe"
Name: "{autodesktop}\Nebula"; Filename: "{app}\nebula-app.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\nebula-app.exe"; Description: "Launch Nebula"; Flags: nowait postinstall skipifsilent

[InstallDelete]
Type: files; Name: "{app}\cirrus-app.exe"
Type: files; Name: "{autoprograms}\Cirrus.lnk"
Type: files; Name: "{autodesktop}\Cirrus.lnk"
