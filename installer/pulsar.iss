; Inno-Setup-Skript fuer den Pulsar-Installer.
; Installiert fuer den aktuellen Benutzer (ohne Adminrechte) nach %LOCALAPPDATA%\Programs\Pulsar,
; legt einen Startmenue-Eintrag an (von dort an die Taskleiste anheftbar), optional ein
; Desktop-Symbol, und traegt sich unter "Apps & Features" zum Deinstallieren ein.
;
; Bauen:  cargo build --release
;         "%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe" installer\pulsar.iss
; Anderer Exe-Ordner:  ISCC.exe /DExeDir=..\anderer\ordner installer\pulsar.iss

#define AppName "Pulsar"
#define AppDir "Pulsar"
#define AppVersion "0.1.0"
#ifndef ExeDir
  #define ExeDir "..\target\release"
#endif

[Setup]
AppId={{6F1B7C2E-4D7A-4E59-9B3C-5A0F2D8E1C47}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppName}
DefaultDirName={autopf}\{#AppDir}
DefaultGroupName={#AppDir}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir=Output
OutputBaseFilename=Pulsar-Setup-{#AppVersion}
SetupIconFile=..\assets\pulsar.ico
UninstallDisplayIcon={app}\pulsar.exe
UninstallDisplayName={#AppName}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=yes

[Languages]
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "{#ExeDir}\pulsar.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\pulsar.exe"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\pulsar.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\pulsar.exe"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent

; Chats und Einstellungen in %APPDATA%\Pulsar bleiben beim Deinstallieren erhalten.
