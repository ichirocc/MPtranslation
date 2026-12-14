#define MyAppName "MagiTranslator"
#define MyAppVersion "3.0.0"
#define MyAppExeName "MagiTranslator.Win.exe"


[Setup]
AppId={{8E74A2D1-4B9E-4D1F-9E23-6B5A7C1D8F02}
AppMutex=MagiTranslator_Win_SingleInstance_8E74A2D1
AppName={#MyAppName}
AppVersion={#MyAppVersion}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64
ArchitecturesInstallIn64BitMode=x64
MinVersion=10.0.22000
CloseApplications=yes
CloseApplicationsFilter=*.exe,*.dll
RestartIfNeededByRun=yes
OutputDir=..\dist
OutputBaseFilename=MagiTranslator-AllInOne-Setup-x64
Compression=lzma2/normal
SolidCompression=yes
WizardStyle=modern
#ifdef DISK_SPAN
DiskSpanning=yes
#endif


[Languages]
Name: "japanese"; MessagesFile: "compiler:Languages\Japanese.isl"


[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"


[Files]
Source: "..\dist\MagiTranslator\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\dist\prereq\vc_redist.x64.exe"; DestDir: "{tmp}"; Flags: deleteafterinstall


[Dirs]
Name: "{app}\models"; Permissions: users-modify


[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon


[Run]
Filename: "{tmp}\vc_redist.x64.exe"; Parameters: "/install /passive /norestart"; StatusMsg: "Visual C++ ランタイムを確認中..."; Flags: waituntilterminated
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent runasoriginaluser


[UninstallDelete]
Type: files; Name: "{localappdata}\MagiTranslator\magi.log"
Type: files; Name: "{localappdata}\MagiTranslator\settings.json"
Type: dirifempty; Name: "{localappdata}\MagiTranslator"