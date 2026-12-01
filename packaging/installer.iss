; Talk To Me installer (Inno Setup 6). Built by .github/workflows/build-windows.yml:
;   iscc /DAppVersion=1.0.6 packaging\installer.iss          -> dist\TalkToMe-Setup.exe       (small: app only, ~80 MB)
;   iscc /DAppVersion=1.0.6 /DFull packaging\installer.iss   -> dist\TalkToMe-Setup-Full.exe  (adds the NVIDIA GPU libraries)
; The small one is also published as TalkToMe-Update.exe, which the app's updater downloads.
; With the small installer, the app gets the GPU libraries (NVIDIA computers only) and speech models on first
; start: only the pinned files in components.json, over HTTPS, each SHA-256 checked. For no downloads at all,
; put "cuda" and "models" folders (made by TalkToMe.exe --prepare-offline) next to either installer.
;
; Per-user by default: installs into %LOCALAPPDATA%\Programs\TalkToMe with no admin rights and no UAC prompt.
; IT can install for all users instead with /ALLUSERS (Program Files; the app then leaves updates to IT).
; Silent: TalkToMe-Setup.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART [/TASKS="startup"] [/LAUNCH]
; Nothing here runs PowerShell, Python, pip or a script host.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\dist\TalkToMe"
#endif
#ifndef CudaDir
  #define CudaDir "..\build\cuda"
#endif
#ifdef Full
  #define OutName "TalkToMe-Setup-Full"
#else
  #define OutName "TalkToMe-Setup"
#endif

[Setup]
AppId={{8E1B6A52-6C1D-4F7E-9C59-2B7A3E0F4D11}
AppName=Talk To Me
AppVersion={#AppVersion}
AppVerName=Talk To Me {#AppVersion}
AppPublisher=Talk To Me
AppPublisherURL=https://github.com/matmaterablocks/talk-to-me
AppSupportURL=https://github.com/matmaterablocks/talk-to-me
VersionInfoVersion={#AppVersion}
VersionInfoDescription=Talk To Me installer
DefaultDirName={autopf}\TalkToMe
DefaultGroupName=Talk To Me
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir=..\dist
OutputBaseFilename={#OutName}
SetupIconFile=..\talktome.ico
UninstallDisplayIcon={app}\TalkToMe.exe
UninstallDisplayName=Talk To Me
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=no
SetupLogging=yes

[Tasks]
Name: "startup"; Description: "Start Talk To Me when I sign in"
Name: "desktopicon"; Description: "Add a Desktop shortcut"

[InstallDelete]
; Start each version from a clean program folder (the GPU libraries in "cuda" are kept).
Type: filesandordirs; Name: "{app}\_internal"
; Shortcuts left by the older script-based install (%USERPROFILE%\TalkToMe); recreated below if chosen.
Type: files; Name: "{userstartup}\Talk To Me.lnk"
Type: files; Name: "{userdesktop}\Talk To Me.lnk"
Type: files; Name: "{userprograms}\Talk To Me.lnk"

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
#ifdef Full
; NVIDIA cuBLAS and cuDNN (the pinned, verified files from components.json), only on computers with an NVIDIA driver.
Source: "{#CudaDir}\*"; DestDir: "{app}\cuda"; Flags: ignoreversion; Check: HasNvidiaDriver
#endif
; Offline install: a "cuda" folder placed next to the installer (from TalkToMe.exe --prepare-offline) is copied in,
; so the app doesn't download the GPU libraries.
Source: "{src}\cuda\*.dll"; DestDir: "{app}\cuda"; Flags: external skipifsourcedoesntexist ignoreversion; Check: HasNvidiaDriver
; Offline install: a "models" folder placed next to TalkToMe-Setup.exe is copied to the user's model folder,
; so the app never needs to download speech models.
Source: "{src}\models\*"; DestDir: "{localappdata}\TalkToMe\models"; Flags: external recursesubdirs createallsubdirs skipifsourcedoesntexist onlyifdoesntexist uninsneveruninstall

[Icons]
Name: "{autoprograms}\Talk To Me"; Filename: "{app}\TalkToMe.exe"; Comment: "Start or restart Talk To Me (push-to-talk dictation)"
Name: "{autodesktop}\Talk To Me"; Filename: "{app}\TalkToMe.exe"; Comment: "Start or restart Talk To Me (push-to-talk dictation)"; Tasks: desktopicon
Name: "{autostartup}\Talk To Me"; Filename: "{app}\TalkToMe.exe"; Comment: "Starts Talk To Me at sign-in"; Tasks: startup

[Run]
Filename: "{app}\TalkToMe.exe"; Description: "Start Talk To Me now"; Flags: nowait postinstall skipifsilent
Filename: "{app}\TalkToMe.exe"; Flags: nowait; Check: LaunchWhenSilent

[UninstallDelete]
Type: files; Name: "{app}\.write-test"
Type: dirifempty; Name: "{app}"

[Code]
const
  MutexName = 'Global\TalkToMe_single_instance';
  QuitEventName = 'Global\TalkToMe_quit';

function OpenEventW(Access: Cardinal; Inherit: Boolean; Name: String): THandle;
  external 'OpenEventW@kernel32.dll stdcall';
function SetEvent(Handle: THandle): Boolean;
  external 'SetEvent@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): Boolean;
  external 'CloseHandle@kernel32.dll stdcall';

function HasNvidiaDriver: Boolean;
begin
  Result := FileExists(ExpandConstant('{sys}\nvcuda.dll'));
end;

function HasSwitch(Name: String): Boolean;
begin
  Result := Pos('/' + Name, UpperCase(GetCmdTail)) > 0;
end;

function LaunchWhenSilent: Boolean;
begin
  Result := WizardSilent and HasSwitch('LAUNCH');
end;

{ Asks a running Talk To Me to close (the same signal as opening it twice), then force-closes it if needed. }
procedure StopTalkToMe;
var
  Ev: THandle;
  I, Rc: Integer;
begin
  for I := 1 to 40 do begin
    if not CheckForMutexes(MutexName) then Exit;
    Ev := OpenEventW($0002, False, QuitEventName);
    if Ev <> 0 then begin
      SetEvent(Ev);
      CloseHandle(Ev);
    end;
    Sleep(250);
  end;
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM TalkToMe.exe', '', SW_HIDE, ewWaitUntilTerminated, Rc);
  Sleep(500);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopTalkToMe;
  Result := '';
end;

function InitializeUninstall: Boolean;
begin
  StopTalkToMe;
  Result := True;
end;

{ Settings, word lists, training clips and models are per user in %LOCALAPPDATA%\TalkToMe. Asked when
  uninstalling by hand; a silent uninstall keeps them unless /PURGE is given. }
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Data: String;
begin
  if CurUninstallStep <> usPostUninstall then Exit;
  Data := ExpandConstant('{localappdata}\TalkToMe');
  if not DirExists(Data) then Exit;
  if UninstallSilent then begin
    if HasSwitch('PURGE') then DelTree(Data, True, True, True);
  end else if MsgBox('Also delete your Talk To Me settings, word lists, voice-training clips and downloaded speech models?'
                     + #13#10#13#10 + Data, mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
    DelTree(Data, True, True, True);
end;
