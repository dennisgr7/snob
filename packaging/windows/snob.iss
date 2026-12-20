; The desktop edition's installer for Windows, compiled by Inno Setup
; (`packaging/windows/inno.env`) from what `packaging/package.sh
; desktop-installer` staged: the desktop archive's files, for this user
; alone and without administrator rights (docs/release.md, "The Windows
; installer").
;
; Defined by package.sh: Version, Source (the staged files), Output, Name,
; Arch (`x64os` or `arm64`), Icon, Date and Time (the commit's, so two
; builds give the same bytes).

#ifndef Version
  #error package.sh defines Version, Source, Output, Name, Arch, Icon, Date and Time
#endif

[Setup]
; The identity Windows keeps the install under (`<AppId>_is1` in the
; person's uninstall list): an installer of a later version finds it and
; upgrades in place. The name `system::autostart` and the launch agent use.
AppId=dev.dennisgr7.snob
AppName=snob
AppVersion={#Version}
AppVerName=snob {#Version}
AppPublisher=dennisgr7
AppPublisherURL=https://github.com/dennisgr7/snob
AppSupportURL=https://github.com/dennisgr7/snob/issues
AppUpdatesURL=https://github.com/dennisgr7/snob/releases
; %LOCALAPPDATA%\Programs\snob: per user, where install.ps1 puts snob too,
; and where `snob update` may write.
PrivilegesRequired=lowest
DefaultDirName={autopf}\snob
DisableDirPage=yes
DisableProgramGroupPage=yes
; The x64 build is not offered to Windows on ARM, which has its own.
ArchitecturesAllowed={#Arch}
ArchitecturesInstallIn64BitMode={#Arch}
SetupArchitecture=x64
; The app, `snob` and `ffmpeg` hold their files open while they run; the
; Restart Manager closes them before their files are replaced.
CloseApplications=force
CloseApplicationsFilter=*.exe
RestartApplications=no
ChangesEnvironment=yes
SourceDir={#Source}
OutputDir={#Output}
OutputBaseFilename={#Name}
SetupIconFile={#Icon}
UninstallDisplayIcon={uninstallexe}
UninstallDisplayName=snob
WizardStyle=modern
ShowLanguageDialog=no
LanguageDetectionMethod=uilanguage
Compression=lzma2/max
SolidCompression=yes
TouchDate={#Date}
TouchTime={#Time}

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[CustomMessages]
en.TaskApp=The &desktop app
en.TaskDesktopIcon=A shortcut on the &Desktop
en.TaskStartWithWindows=Open snob when you &sign in to Windows
en.TaskPath=Use &snob from the terminal (puts it on the PATH)
es.TaskApp=La app de &escritorio
es.TaskDesktopIcon=Un acceso directo en el &escritorio
es.TaskStartWithWindows=Abrir snob al &iniciar sesión en Windows
es.TaskPath=Usar &snob desde la terminal (lo añade al PATH)

[Tasks]
Name: "app"; Description: "{cm:TaskApp}"; Flags: checkablealone
Name: "app\desktopicon"; Description: "{cm:TaskDesktopIcon}"; Flags: unchecked dontinheritcheck
Name: "app\startwithwindows"; Description: "{cm:TaskStartWithWindows}"; Flags: unchecked dontinheritcheck
Name: "path"; Description: "{cm:TaskPath}"

[Files]
Source: "*"; Excludes: "snob-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs touch
Source: "snob-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion touch; Check: WantsApp

[InstallDelete]
Type: files; Name: "{app}\snob-desktop.exe"; Check: not WantsApp
Type: files; Name: "{autoprograms}\snob.lnk"; Check: not WantsApp

[Icons]
Name: "{autoprograms}\snob"; Filename: "{app}\snob-desktop.exe"; Check: WantsApp
Name: "{autodesktop}\snob"; Filename: "{app}\snob-desktop.exe"; Tasks: app\desktopicon; Check: IsFirstInstall

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "dev.dennisgr7.snob"; ValueData: """{app}\snob-desktop.exe"" --background"; Tasks: app\startwithwindows; Check: IsFirstInstall

[Run]
Filename: "{app}\snob-desktop.exe"; Description: "{cm:LaunchProgram,snob}"; Flags: nowait postinstall skipifsilent; Check: WantsApp

[UninstallDelete]
; What an update leaves beside the programs: `snob update` (`.new`, `.old`)
; and install.ps1 (`.old-<guid>`).
Type: files; Name: "{app}\*.new"
Type: files; Name: "{app}\*.old"
Type: files; Name: "{app}\*.old-*"

[Code]
const
  Environment = 'Environment';
  Run = 'Software\Microsoft\Windows\CurrentVersion\Run';
  Approved = 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run';
  Identity = 'dev.dennisgr7.snob';
  UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\dev.dennisgr7.snob_is1';

var
  Upgrading: Boolean;
  AppDecided, AppWanted: Boolean;

function InitializeSetup: Boolean;
begin
  Upgrading := RegKeyExists(HKCU, UninstallKey);
  Result := True;
end;

function IsFirstInstall: Boolean;
begin
  Result := not Upgrading;
end;

function WantsApp: Boolean;
begin
  if AppDecided then
    Result := AppWanted
  else if Upgrading then
    Result := FileExists(ExpandConstant('{app}\snob-desktop.exe'))
  else
    Result := WizardIsTaskSelected('app');
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := Upgrading and (PageID = wpSelectTasks);
end;

function SameDir(Entry, Dir: String): Boolean;
begin
  Result := CompareText(RemoveBackslashUnlessRoot(Trim(Entry)), RemoveBackslashUnlessRoot(Dir)) = 0;
end;

{ The person's PATH without Dir, read and written unexpanded so the
  %VAR% in it keep expanding. Found is whether Dir was in it. }
function PathWithout(Path, Dir: String; var Found: Boolean): String;
var
  Entry: String;
  At: Integer;
begin
  Result := '';
  Found := False;
  Path := Path + ';';
  while Path <> '' do
  begin
    At := Pos(';', Path);
    Entry := Copy(Path, 1, At - 1);
    Delete(Path, 1, At);
    if SameDir(Entry, Dir) then
      Found := True
    else if Entry <> '' then
    begin
      if Result <> '' then
        Result := Result + ';';
      Result := Result + Entry;
    end;
  end;
end;

procedure PutOnPath;
var
  Path, Kept: String;
  Found: Boolean;
begin
  if not RegQueryStringValue(HKCU, Environment, 'Path', Path) then
    Path := '';
  Kept := PathWithout(Path, ExpandConstant('{app}'), Found);
  if Found then
    exit;
  if Kept <> '' then
    Kept := Kept + ';';
  RegWriteExpandStringValue(HKCU, Environment, 'Path', Kept + ExpandConstant('{app}'));
end;

procedure TakeOffPath;
var
  Path, Kept: String;
  Found: Boolean;
begin
  if not RegQueryStringValue(HKCU, Environment, 'Path', Path) then
    exit;
  Kept := PathWithout(Path, ExpandConstant('{app}'), Found);
  if Found then
    RegWriteExpandStringValue(HKCU, Environment, 'Path', Kept);
end;

{ "Start with the system" points at this install's app: an entry that
  starts another copy of snob is that copy's, and stays. }
procedure ForgetStartWithSystem;
var
  Command, Ours: String;
begin
  if not RegQueryStringValue(HKCU, Run, Identity, Command) then
    exit;
  Ours := '"' + AddBackslash(ExpandConstant('{app}'));
  if CompareText(Copy(Command, 1, Length(Ours)), Ours) = 0 then
  begin
    RegDeleteValue(HKCU, Run, Identity);
    RegDeleteValue(HKCU, Approved, Identity);
  end;
end;

{ The uninstaller has no Restart Manager: the copies of snob running from
  this install, and only those, are stopped before their files go. }
procedure StopWhatRunsFromHere;
var
  Dir, Script: String;
  Code: Integer;
begin
  Dir := AddBackslash(ExpandConstant('{app}'));
  StringChangeEx(Dir, '''', '''''', True);
  Script := '$d = ''' + Dir + '''; ' +
    'Get-Process -Name snob, snob-desktop, ffmpeg -ErrorAction SilentlyContinue | ' +
    'Where-Object { $_.Path -and $_.Path.StartsWith($d, [StringComparison]::OrdinalIgnoreCase) } | ' +
    'Stop-Process -Force -ErrorAction SilentlyContinue';
  Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
    '-NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "' + Script + '"',
    '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssInstall then
  begin
    AppWanted := WantsApp;
    AppDecided := True;
  end;
  if CurStep = ssPostInstall then
  begin
    if WizardIsTaskSelected('path') then
      PutOnPath;
    if not WantsApp then
      ForgetStartWithSystem;
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    StopWhatRunsFromHere;
  if CurUninstallStep = usPostUninstall then
  begin
    TakeOffPath;
    ForgetStartWithSystem;
  end;
end;
