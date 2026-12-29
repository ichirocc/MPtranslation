#define MyAppName "MagiTranslator"
#ifdef AppVer
#define MyAppVersion AppVer
#else
#define MyAppVersion "3.2.0"
#endif
#define MyAppExeName "MagiTranslator.exe"

[Setup]
AppId={{8E74A2D1-4B9E-4D1F-9E23-6B5A7C1D8F02}
AppMutex=MagiTranslator_Win_SingleInstance_8E74A2D1
AppName={#MyAppName}
AppVersion={#MyAppVersion}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.22000
CloseApplications=yes
CloseApplicationsFilter=*.exe,*.dll
RestartIfNeededByRun=yes
OutputDir=..\dist\setup
OutputBaseFilename=MagiTranslator-AllInOne-Setup-x64
Compression=lzma2/normal
SolidCompression=yes
WizardStyle=modern
AppPublisher=MagiTranslator
VersionInfoVersion={#MyAppVersion}
UninstallDisplayIcon={app}\{#MyAppExeName}
; The PLaMo Community License Agreement applies to everyone who uses the translation model; show it before installing (Article 4).
LicenseFile=licenses\PLaMo_Community_License_ja.txt
; The same picture as the exe and the Android app.
SetupIconFile=..\app-rs\magi.ico
#ifdef DISK_SPAN
DiskSpanning=yes
; Keep each file under GitHub's 2 GiB release-asset limit.
DiskSliceSize=2000000000
#endif

[Languages]
Name: "japanese"; MessagesFile: "compiler:Languages\Japanese.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "..\dist\MagiTranslator\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\dist\prereq\vc_redist.x64.exe"; DestDir: "{tmp}"; Flags: deleteafterinstall; Check: IsAdminInstallMode and NeedsVCRedist

; No "users-modify" on {app}\models: a folder every user can write, whose
; models and LoRA are loaded automatically, would let one user plant files
; that run in another (possibly administrator) user's app. When the folder is
; not writable, the app downloads to %LOCALAPPDATA%\MagiTranslator\models.
[InstallDelete]
; Versions up to 3.0 were a .NET app: remove its exe, runtime and DLLs before
; the new files are copied (the models folder is kept).
Type: files; Name: "{app}\MagiTranslator.Win.*"
Type: files; Name: "{app}\*.dll"
Type: files; Name: "{app}\*.json"
Type: files; Name: "{app}\*.pdb"
; The second Whisper decoder (with past) of 3.1 and earlier is not used any more.
Type: files; Name: "{app}\models\Whisper_decoder_with_past.onnx"
Type: files; Name: "{app}\models\Whisper_decoder_with_past.onnx.part"
; The first version of the Nepali speech model (the second one has its own name).
Type: files; Name: "{app}\models\Parakeet_ne_v1.zip"
Type: files; Name: "{app}\models\Parakeet_ne_v1.zip.part"
Type: filesandordirs; Name: "{app}\cs"
Type: filesandordirs; Name: "{app}\de"
Type: filesandordirs; Name: "{app}\es"
Type: filesandordirs; Name: "{app}\fr"
Type: filesandordirs; Name: "{app}\it"
Type: filesandordirs; Name: "{app}\ja"
Type: filesandordirs; Name: "{app}\ko"
Type: filesandordirs; Name: "{app}\pl"
Type: filesandordirs; Name: "{app}\pt-BR"
Type: filesandordirs; Name: "{app}\ru"
Type: filesandordirs; Name: "{app}\tr"
Type: filesandordirs; Name: "{app}\zh-Hans"
Type: filesandordirs; Name: "{app}\zh-Hant"

[Dirs]
Name: "{app}\models"

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{group}\{#MyAppName} 速さの測定"; Filename: "{app}\{#MyAppExeName}"; Parameters: "--bench"; Comment: "このパソコンでの翻訳と聞き取りの速さを測ります（5 分ほど）"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{tmp}\vc_redist.x64.exe"; Parameters: "/install /passive /norestart"; StatusMsg: "Visual C++ ランタイムを確認中..."; Flags: waituntilterminated; Check: IsAdminInstallMode and NeedsVCRedist
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent runasoriginaluser
; The app found a new version at its start and ran this setup silently (app-rs/src/update.rs): start it again.
Filename: "{app}\{#MyAppExeName}"; Flags: nowait runasoriginaluser; Check: StartAfterUpdate

[UninstallDelete]
; Models downloaded after installation (several GB) are removed as well.
Type: filesandordirs; Name: "{app}\models"
Type: filesandordirs; Name: "{localappdata}\MagiTranslator\models"
Type: files; Name: "{localappdata}\MagiTranslator\magi.log"
Type: files; Name: "{localappdata}\MagiTranslator\speed_check.txt"
Type: files; Name: "{localappdata}\MagiTranslator\magi.log.1"
Type: files; Name: "{localappdata}\MagiTranslator\settings.json"
; What was said and the words the user added hold people's names: they do not stay behind.
Type: filesandordirs; Name: "{localappdata}\MagiTranslator\logs"
Type: filesandordirs; Name: "{localappdata}\MagiTranslator\words"
Type: dirifempty; Name: "{localappdata}\MagiTranslator"

[Code]
function IsProcessorFeaturePresent(Feature: Cardinal): Boolean;
  external 'IsProcessorFeaturePresent@kernel32.dll stdcall';

const
  PF_AVX2_INSTRUCTIONS_AVAILABLE = 40;

function InitializeSetup: Boolean;
begin
  Result := True;
  // The app picks AVX2 code at run time and has portable code for other
  // CPUs (some Celeron / Pentium models that run Windows 11): it runs there,
  // only more slowly, so this is a notice, not a refusal.
  if not IsProcessorFeaturePresent(PF_AVX2_INSTRUCTIONS_AVAILABLE) then
    SuppressibleMsgBox('このPCのCPUは AVX2 に対応していないため、翻訳と音声認識が遅くなります。' + #13#10 +
      '（推奨: Intel 第4世代 Core 以降、または AMD Ryzen 以降）',
      mbInformation, MB_OK, IDOK);
end;

function StartAfterUpdate: Boolean;
begin
  Result := ExpandConstant('{param:MAGISTART|0}') = '1';
end;

function NeedsVCRedist: Boolean;
var
  Installed: Cardinal;
begin
  Result := True;
  if RegQueryDWordValue(HKLM, 'SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64', 'Installed', Installed) then
  begin
    if Installed = 1 then
      Result := False;
  end;
end;