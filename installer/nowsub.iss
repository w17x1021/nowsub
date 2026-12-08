#ifndef Version
  #error Pass Version from scripts/package-install.ps1
#endif
#ifndef PayloadDir
  #error Pass PayloadDir from scripts/package-install.ps1
#endif
#ifndef OutputDir
  #error Pass OutputDir from scripts/package-install.ps1
#endif

[Setup]
AppId={{B2B5B1F8-43C8-4923-A0DE-1A6426FB9A5B}
AppName=NowSub！
AppVersion={#Version}
AppPublisher=NowSub！
AppPublisherURL=https://nowsub.magiconch.com/
AppUpdatesURL=https://nowsub.magiconch.com/updates/
VersionInfoVersion={#Version}.0
VersionInfoProductVersion={#Version}
VersionInfoProductTextVersion={#Version}
VersionInfoDescription=NowSub！ Setup
DefaultDirName={localappdata}\NowSub\runtime
DefaultGroupName=NowSub
SetupIconFile=..\desktop\assets\nowsub.ico
UninstallDisplayIcon={app}\nowsub.exe
PrivilegesRequired=lowest
MinVersion=10.0.17763
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableDirPage=yes
DisableProgramGroupPage=yes
CloseApplications=yes
RestartApplications=no
ChangesAssociations=yes
WizardStyle=modern
LanguageDetectionMethod=uilanguage
ShowLanguageDialog=no
Compression=lzma2/fast
CompressionThreads=1
LZMANumBlockThreads=1
SolidCompression=yes
OutputDir={#OutputDir}
OutputBaseFilename=NowSub-v{#Version}-setup

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "zh_CN"; MessagesFile: "languages\ChineseSimplified.isl"
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"
Name: "ko"; MessagesFile: "compiler:Languages\Korean.isl"

[Files]
Source: "{#PayloadDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\NowSub！"; Filename: "{app}\nowsub.exe"; WorkingDir: "{app}"

[InstallDelete]
Type: files; Name: "{group}\NowSub.lnk"

[Run]
Filename: "{app}\nowsub.exe"; Parameters: "--show-settings"; WorkingDir: "{app}"; Flags: nowait postinstall skipifsilent
Filename: "{app}\nowsub.exe"; Parameters: "--show-settings"; WorkingDir: "{app}"; Flags: nowait; Check: IsAppUpdate

[Registry]
Root: HKCU; Subkey: "Software\Classes\.nowsub"; ValueType: string; ValueName: ""; ValueData: "NowSub.Skin"; Flags: createvalueifdoesntexist uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\Classes\.nowsub\OpenWithProgids"; ValueType: string; ValueName: "NowSub.Skin"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\Classes\NowSub.Skin"; ValueType: string; ValueName: ""; ValueData: "NowSub！字幕皮肤"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\NowSub.Skin\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\nowsub.exe"" --import-skin ""%1"""

[Code]
var
  UpdateTarget: String;

function OpenProcess(DesiredAccess: LongWord; InheritHandle: Boolean; ProcessId: LongWord): THandle;
  external 'OpenProcess@kernel32.dll stdcall';
function WaitForSingleObject(Handle: THandle; Milliseconds: LongWord): LongWord;
  external 'WaitForSingleObject@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): Boolean;
  external 'CloseHandle@kernel32.dll stdcall';

function IsAppUpdate: Boolean;
begin
  Result := ExpandConstant('{param:UPDATEPID|}') <> '';
end;

function InitializeSetup: Boolean;
var
  Pid: Integer;
  Process: THandle;
begin
  Result := True;
  if not IsAppUpdate then
    Exit;
  Pid := StrToIntDef(ExpandConstant('{param:UPDATEPID|}'), 0);
  Result := Pid > 0;
  if not Result then
    Exit;
  Process := OpenProcess($00100000, False, Pid);
  if Process <> 0 then begin
    Result := WaitForSingleObject(Process, 60000) = 0;
    CloseHandle(Process);
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if IsAppUpdate then
    UpdateTarget := ExpandConstant('{app}\nowsub.exe');
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    UpdateTarget := '';
end;

procedure DeinitializeSetup;
var
  Code: Integer;
begin
  if (UpdateTarget <> '') and FileExists(UpdateTarget) then
    if not Exec(UpdateTarget, '--show-settings', ExtractFileDir(UpdateTarget), SW_SHOWNORMAL, ewNoWait, Code) then
      Log(Format('Could not reopen NowSub (%d).', [Code]));
end;
