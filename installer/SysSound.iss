; Installateur SysSound (Inno Setup 6). Compiler : ISCC.exe installer\SysSound.iss  (après cargo build --release)
#define AppVer "0.2.1"

[Setup]
AppName=SysSound
AppVersion={#AppVer}
AppPublisher=SysSound
DefaultDirName={autopf}\SysSound
DefaultGroupName=SysSound
PrivilegesRequired=lowest
OutputDir=..\dist
OutputBaseFilename=SysSound-Setup-{#AppVer}
SetupIconFile=SysSound.ico
UninstallDisplayIcon={app}\syssound.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesInstallIn64BitMode=x64compatible
; The app and its guard refuse to be closed from outside: ask the user to quit SysSound first (install and uninstall)
AppMutex=SysSound.SingleInstance
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "french"; MessagesFile: "compiler:Languages\French.isl"

[Tasks]
Name: "startup"; Description: "Lancer SysSound au démarrage de Windows (réduit près de l'horloge)"
Name: "desktopicon"; Description: "Créer un raccourci sur le Bureau"; Flags: unchecked

[Files]
Source: "..\target\release\syssound.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "SysSound.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\SysSound"; Filename: "{app}\syssound.exe"; IconFilename: "{app}\SysSound.ico"
Name: "{autodesktop}\SysSound"; Filename: "{app}\syssound.exe"; IconFilename: "{app}\SysSound.ico"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "SysSound"; ValueData: """{app}\syssound.exe"" --tray"; Tasks: startup; Flags: uninsdeletevalue

[Run]
Filename: "{app}\syssound.exe"; Description: "Lancer SysSound"; Flags: nowait postinstall skipifsilent
