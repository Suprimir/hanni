#define HanniId "io.github.Suprimir.Hanni"
#define DesktopExe "hanni-desktop.exe"

[Setup]
AppId={#HanniId}
AppName=Hanni
AppVersion={#AppVersion}
AppPublisher=Suprimir
AppPublisherURL=https://github.com/Suprimir/hanni
AppSupportURL=https://github.com/Suprimir/hanni/issues
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\Hanni
DisableDirPage=yes
DisableProgramGroupPage=yes
SetupIconFile=assets\hanni.ico
UninstallDisplayIcon={app}\{#DesktopExe}
OutputBaseFilename=hanni-{#AppVersion}-windows-x86_64-setup
Compression=lzma2/normal
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[InstallDelete]
; Setup copies these again. Without this, an update keeps the ones that Hanni no longer uses.
Type: files; Name: "{app}\*.dll"
Type: files; Name: "{app}\QtWebEngineProcess.exe"
Type: filesandordirs; Name: "{app}\resources"
Type: filesandordirs; Name: "{app}\translations"
Type: filesandordirs; Name: "{app}\plugins"
Type: filesandordirs; Name: "{app}\msys2-licenses"

[Files]
; Install the same staged files as the portable ZIP, including licenses and Qt plugins.
Source: "{#Payload}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{userprograms}\Hanni"; Filename: "{app}\{#DesktopExe}"; WorkingDir: "{app}"; AppUserModelID: "{#HanniId}"
Name: "{userdesktop}\Hanni"; Filename: "{app}\{#DesktopExe}"; WorkingDir: "{app}"; AppUserModelID: "{#HanniId}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#DesktopExe}"; WorkingDir: "{app}"; Description: "{cm:LaunchProgram,Hanni}"; Flags: nowait postinstall skipifsilent
