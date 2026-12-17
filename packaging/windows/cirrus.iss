; Inno Setup script for the Windows installer. Built by .github/workflows/release.yml:
;   iscc /DVersion=0.1.0 /O<out-dir> /F<file-name> packaging\windows\cirrus.iss
; Installs per user (no administrator rights) into %LOCALAPPDATA%\Programs\Cirrus.

[Setup]
AppId={{8F1F0D3F-3CE2-4AF8-B7F0-F908F943A35E}
AppName=Cirrus
AppVersion={#Version}
AppPublisher=Project Cirrus
DefaultDirName={autopf}\Cirrus
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayIcon={app}\cirrus-app.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "..\..\target\release\cirrus-app.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\NOTICE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\crates\cirrus-app\assets\fonts\OFL-*.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\crates\cirrus-app\assets\fonts\LICENSE-*.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Cirrus"; Filename: "{app}\cirrus-app.exe"
Name: "{autodesktop}\Cirrus"; Filename: "{app}\cirrus-app.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\cirrus-app.exe"; Description: "Launch Cirrus"; Flags: nowait postinstall skipifsilent
