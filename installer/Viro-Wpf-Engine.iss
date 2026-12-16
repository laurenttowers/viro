; Viro offline install engine. Distributed inside the WPF shell, not on its own.
#ifndef ReleaseVersion
  #define ReleaseVersion "0.1.0"
#endif
#ifdef PublicRelease
  #ifndef SignedBuild
    #error PublicRelease requires SignedBuild and the viroauth SignTool configuration.
  #endif
  #ifdef WpfQualityBuild
    #error PublicRelease cannot be combined with WpfQualityBuild.
  #endif
#endif
#ifdef WpfQualityBuild
  #define ProductName "Viro Options QA"
  #define ProductId "27577F7F-98D7-4B49-9C78-6881D2C5263D"
  #define OutputName "Viro-" + ReleaseVersion + "-Wpf-Engine-QA"
#else
  #define ProductName "Viro"
  #define ProductId "6DB894C5-8F25-482E-A426-0CD75EC4847C"
  #define OutputName "Viro-" + ReleaseVersion + "-Wpf-Engine"
#endif
#define StarterDir "{localappdata}\Viro\Quick Start"
#define ProjectPublisher "Viro contributors"
#define ProjectURL "https://github.com/laurenttowers/viro"

[Setup]
AppId=Viro.Genesis.{#ProductId}
AppName={#ProductName}
AppVersion={#ReleaseVersion}
AppPublisher={#ProjectPublisher}
AppPublisherURL={#ProjectURL}
AppSupportURL={#ProjectURL}/issues
AppUpdatesURL={#ProjectURL}/releases
VersionInfoCompany={#ProjectPublisher}
VersionInfoDescription={#ProductName} Windows Setup Engine
VersionInfoProductName={#ProductName}
VersionInfoVersion={#ReleaseVersion}
DefaultDirName={localappdata}\Programs\{#ProductName}
DefaultGroupName={#ProductName}
UsePreviousAppDir=yes
PrivilegesRequired=lowest
MinVersion=10.0.22000
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
SetupArchitecture=x64
DisableStartupPrompt=yes
DisableWelcomePage=yes
DisableReadyPage=yes
DisableDirPage=yes
DisableProgramGroupPage=yes
CloseApplications=no
RestartApplications=no
AlwaysRestart=no
#ifndef WpfQualityBuild
ChangesEnvironment=yes
#endif
SetupIconFile=viro.ico
UninstallDisplayName={#ProductName}
UninstallDisplayIcon={app}\viro.exe
Compression=lzma2/normal
SolidCompression=yes
OutputDir=out
OutputBaseFilename={#OutputName}
#ifdef SignedBuild
SignTool=viroauth
SignedUninstaller=yes
#endif

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Files]
#ifdef PublicRelease
Source: "{#BinDir}\viro.exe"; DestDir: "{app}"; Flags: ignoreversion signcheck
Source: "{#BinDir}\viro-mcp.exe"; DestDir: "{app}"; Flags: ignoreversion signcheck
#else
Source: "{#BinDir}\viro.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinDir}\viro-mcp.exe"; DestDir: "{app}"; Flags: ignoreversion
#endif
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#OrtDir}\LICENSE"; DestDir: "{app}\ONNXRuntime"; Flags: ignoreversion
Source: "{#OrtDir}\ThirdPartyNotices.txt"; DestDir: "{app}\ONNXRuntime"; Flags: ignoreversion
Source: "START_HERE.txt"; DestDir: "{app}"; Flags: ignoreversion

#ifndef WpfQualityBuild
[Dirs]
Name: "{#StarterDir}"; Flags: uninsneveruninstall

[Icons]
Name: "{userprograms}\Viro"; Filename: "{app}\viro.exe"; WorkingDir: "{#StarterDir}"
#endif

[Code]
const
  StateKey = 'Software\Viro\Setup\{#ProductId}';
#ifdef WpfQualityBuild
  EnvKey = 'Software\Viro\SetupQA\V5\Environment';
#else
  EnvKey = 'Environment';
#endif
  StringKind = 1;
  ExpandKind = 2;

function OpenReg(Key: LongWord; Name: String; Opt, Access: LongWord; var Handle: THandle): Longint;
  external 'RegOpenKeyExW@advapi32.dll stdcall';
function QueryReg(Handle: THandle; Name: String; Reserved: LongWord; var Kind: LongWord; Data: LongWord; var Size: LongWord): Longint;
  external 'RegQueryValueExW@advapi32.dll stdcall';
function CloseReg(Handle: THandle): Longint;
  external 'RegCloseKey@advapi32.dll stdcall';
function ExpandEnv(Source, Dest: String; Size: LongWord): LongWord;
  external 'ExpandEnvironmentStringsW@kernel32.dll stdcall';

function ReadPath(var Raw: String; var Kind: LongWord): Boolean;
var Handle: THandle; Bytes: LongWord;
begin
  Raw := '';
  Kind := 0;
  if not RegValueExists(HKCU, EnvKey, 'Path') then begin Result := True; exit; end;
  Result := False;
  if OpenReg($80000001, EnvKey, 0, 1, Handle) <> 0 then exit;
  try
    Bytes := 0;
    if QueryReg(Handle, 'Path', 0, Kind, 0, Bytes) <> 0 then exit;
    if (Kind <> StringKind) and (Kind <> ExpandKind) then exit;
    Result := RegQueryStringValue(HKCU, EnvKey, 'Path', Raw);
  finally
    CloseReg(Handle);
  end;
end;

function WritePath(Raw: String; Kind: LongWord): Boolean;
begin
  if Kind = ExpandKind then
    Result := RegWriteExpandStringValue(HKCU, EnvKey, 'Path', Raw)
  else
    Result := RegWriteStringValue(HKCU, EnvKey, 'Path', Raw);
end;

function Canon(S: String; Expand: Boolean): String;
var N: LongWord; Buffer: String;
begin
  S := Trim(S);
  if (Length(S) > 1) and (Copy(S, 1, 1) = '"') and (Copy(S, Length(S), 1) = '"') then
    S := Copy(S, 2, Length(S)-2);
  if Expand and (Pos('%', S) > 0) then begin
    SetLength(Buffer, 32768);
    N := ExpandEnv(S, Buffer, 32768);
    if (N > 0) and (N <= 32768) then S := Copy(Buffer, 1, N-1);
  end;
  StringChangeEx(S, '/', '\', True);
  while (Length(S) > 3) and (Copy(S, Length(S), 1) = '\') do
    Delete(S, Length(S), 1);
  Result := S;
end;

procedure FindToken(Raw, Wanted: String; Exact, Expand: Boolean; var Hits, First, Last: Integer);
var I, Start: Integer; Token: String; Match: Boolean;
begin
  Hits := 0; First := 0; Last := 0; Start := 1;
  for I := 1 to Length(Raw) + 1 do begin
    if Copy(Raw, I, 1) <> ';' then
      if I <= Length(Raw) then continue;
    Token := Copy(Raw, Start, I-Start);
    if Exact then Match := Token = Wanted
    else Match := CompareText(Canon(Token, Expand), Canon(Wanted, False)) = 0;
    if Match then begin
      Hits := Hits + 1; First := Start; Last := I-1;
    end;
    Start := I+1;
  end;
end;

function RemoveOwnedPath: Boolean;
var Raw, Owned: String; Kind, BaseKind: LongWord; Hits, First, Last: Integer;
begin
  Result := True;
  if not RegQueryStringValue(HKCU, StateKey, 'PathEntry', Owned) then exit;
  if Owned <> ExpandConstant('{app}') then begin Result := False; exit; end;
  if not ReadPath(Raw, Kind) then begin Result := False; exit; end;
  FindToken(Raw, Owned, True, False, Hits, First, Last);
  if Hits > 1 then begin Result := False; exit; end;
  if Hits = 1 then begin
    if First > 1 then First := First-1
    else if Last < Length(Raw) then Last := Last+1;
    Delete(Raw, First, Last-First+1);
    BaseKind := StringKind;
    RegQueryDWordValue(HKCU, StateKey, 'PathBaseKind', BaseKind);
    if (Raw = '') and (BaseKind = 0) and (Kind = StringKind) then
      Result := RegDeleteValue(HKCU, EnvKey, 'Path')
    else Result := WritePath(Raw, Kind);
  end;
  if Result then begin
    RegDeleteValue(HKCU, StateKey, 'PathEntry');
    RegDeleteValue(HKCU, StateKey, 'PathBaseKind');
  end;
end;

function SyncPath(Wanted: Boolean): Boolean;
var Raw, Dir, Updated, Owned: String; Kind: LongWord; Hits, First, Last: Integer;
begin
  if not Wanted then begin Result := RemoveOwnedPath; exit; end;
  Result := False;
  Dir := ExpandConstant('{app}');
  if (Pos(';', Dir) > 0) or (Pos('%', Dir) > 0) then exit;
  if not ReadPath(Raw, Kind) then exit;
  FindToken(Raw, Dir, False, Kind = ExpandKind, Hits, First, Last);
  if Hits > 0 then begin Result := True; exit; end;
  Updated := Dir;
  if Raw <> '' then Updated := Raw + ';' + Dir;
  if Length(Updated) >= 32767 then exit;
  if RegQueryStringValue(HKCU, StateKey, 'PathEntry', Owned) and (Owned <> Dir) then exit;
  if not RegWriteDWordValue(HKCU, StateKey, 'PathBaseKind', Kind) then exit;
  if not RegWriteStringValue(HKCU, StateKey, 'PathEntry', Dir) then exit;
  Result := WritePath(Updated, Kind);
  if not Result then begin
    RegDeleteValue(HKCU, StateKey, 'PathEntry');
    RegDeleteValue(HKCU, StateKey, 'PathBaseKind');
  end;
end;

function DesktopLink: String;
begin
#ifdef WpfQualityBuild
  Result := ExpandConstant('{app}\Viro Desktop QA.lnk');
#else
  Result := ExpandConstant('{userdesktop}\Viro.lnk');
#endif
end;

function LinkPointsToViro(Link: String): Boolean;
var Shell, Shortcut: Variant; Target: String;
begin
  Result := False;
  try
    Shell := CreateOleObject('WScript.Shell');
    Shortcut := Shell.CreateShortcut(Link);
    Target := Shortcut.TargetPath;
    Result := CompareText(Canon(Target, False), Canon(ExpandConstant('{app}\viro.exe'), False)) = 0;
  except
    Log('Could not inspect the desktop shortcut.');
  end;
end;

function SyncDesktop(Wanted: Boolean): Boolean;
var Link, Known, WorkDir: String; PreviouslyCreated: Boolean;
begin
  Link := DesktopLink;
  PreviouslyCreated := RegQueryStringValue(HKCU, StateKey, 'DesktopLink', Known) and (Known = Link);
  Result := True;
  if not Wanted then begin
    if PreviouslyCreated then begin
      if FileExists(Link) and LinkPointsToViro(Link) then Result := DeleteFile(Link);
      if Result then RegDeleteValue(HKCU, StateKey, 'DesktopLink');
    end;
    exit;
  end;
  if FileExists(Link) then begin Result := LinkPointsToViro(Link); exit; end;
#ifdef WpfQualityBuild
  WorkDir := ExpandConstant('{app}');
#else
  WorkDir := ExpandConstant('{#StarterDir}');
#endif
  Result := False;
  try
    if not RegWriteStringValue(HKCU, StateKey, 'DesktopLink', Link) then exit;
    CreateShellLink(Link, 'Viro', ExpandConstant('{app}\viro.exe'), '', WorkDir,
      ExpandConstant('{app}\viro.exe'), 0, 1);
    Result := FileExists(Link) and LinkPointsToViro(Link);
    if not Result and not FileExists(Link) then RegDeleteValue(HKCU, StateKey, 'DesktopLink');
  except
    Log('Could not create the desktop shortcut.');
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var WantPath, WantDesktop, PathOk, DesktopOk: Boolean; Warnings: LongWord;
begin
  if CurStep <> ssPostInstall then exit;
  WantPath := ExpandConstant('{param:ViroPath|0}') = '1';
  WantDesktop := ExpandConstant('{param:ViroDesktop|0}') = '1';
  PathOk := SyncPath(WantPath);
  DesktopOk := SyncDesktop(WantDesktop);
  Warnings := 0;
  if not PathOk then Warnings := Warnings + 1;
  if not DesktopOk then Warnings := Warnings + 2;
  RegWriteDWordValue(HKCU, StateKey, 'Warnings', Warnings);
  if PathOk then RegWriteDWordValue(HKCU, StateKey, 'WantPath', Ord(WantPath));
  if DesktopOk then RegWriteDWordValue(HKCU, StateKey, 'WantDesktop', Ord(WantDesktop));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep <> usUninstall then exit;
  if not RemoveOwnedPath then Log('Left PATH unchanged because Setup could not identify its entry safely.');
  if not SyncDesktop(False) then Log('Could not remove the shortcut.');
  RegDeleteValue(HKCU, StateKey, 'WantDesktop');
  RegDeleteValue(HKCU, StateKey, 'WantPath');
  RegDeleteValue(HKCU, StateKey, 'Warnings');
  RegDeleteKeyIfEmpty(HKCU, StateKey);
end;
