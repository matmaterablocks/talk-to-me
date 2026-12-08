; Talk To Me installer (Inno Setup 6), for the Rust app (2.0 and later). Built by .github/workflows/build-rust.yml:
;   iscc /DAppVersion=2.0.0 packaging\installer.iss   -> dist\TalkToMe-Setup.exe
; The same file is published as TalkToMe-Update.exe: that's what installed copies (this app, and the Python app
; it replaces) download and run silently to update themselves.
;
; It installs over the Python app (same AppId, same folder, same TalkToMe.exe name and shortcuts), removes the
; Python program files, and leaves each user's data in %LOCALAPPDATA%\TalkToMe, where the app picks up the old
; settings, word list and fixes on first start.
;
; Per-user by default: %LOCALAPPDATA%\Programs\TalkToMe, no admin rights, no UAC prompt.
; IT can install for all users instead with /ALLUSERS (Program Files; the app then leaves updates to IT).
; Silent: TalkToMe-Setup.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART [/TASKS="startup"] [/LAUNCH]
; Offline: put a "models" folder holding ggml-small.en-q8_0.bin (and ggml-large-v3-turbo-q5_0.bin) next to
; TalkToMe-Setup.exe and it's copied in, so the app never downloads speech models.
; Nothing here runs PowerShell, Python, or a script host.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\dist\app"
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
OutputBaseFilename=TalkToMe-Setup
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
; The Python app's program files (about 1 GB with the NVIDIA libraries). Its settings, word lists and voice
; training clips are in %LOCALAPPDATA%\TalkToMe and stay; its speech models there are removed by the app once
; the new ones are in place.
Type: filesandordirs; Name: "{app}\_internal"
Type: filesandordirs; Name: "{app}\cuda"
Type: filesandordirs; Name: "{app}\previous-version"
Type: files; Name: "{app}\components.txt"
Type: files; Name: "{app}\VERSION"
; Shortcuts left by the older script-based install (%USERPROFILE%\TalkToMe); recreated below if chosen.
Type: files; Name: "{userstartup}\Talk To Me.lnk"
Type: files; Name: "{userdesktop}\Talk To Me.lnk"
Type: files; Name: "{userprograms}\Talk To Me.lnk"

[Files]
; Vulkan runs on any graphics card (NVIDIA, AMD, Intel) through its normal driver, which brings vulkan-1.dll.
; A PC without it (no graphics driver, some virtual machines) gets the CPU build, which the Vulkan one can't
; fall back to because Windows wouldn't start it.
Source: "{#SourceDir}\vulkan\TalkToMe.exe"; DestDir: "{app}"; Flags: ignoreversion; Check: HasVulkan
Source: "{#SourceDir}\cpu\TalkToMe.exe"; DestDir: "{app}"; Flags: ignoreversion; Check: not HasVulkan
; Offline install: speech models placed next to TalkToMe-Setup.exe.
Source: "{src}\models\ggml-*.bin"; DestDir: "{localappdata}\TalkToMe\models"; Flags: external skipifsourcedoesntexist onlyifdoesntexist uninsneveruninstall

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
  { The same names in the Rust app and the Python app it replaces, so either one is closed. }
  MutexName = 'Global\TalkToMe_single_instance';
  QuitEventName = 'Global\TalkToMe_quit';

function OpenEventW(Access: Cardinal; Inherit: Boolean; Name: String): THandle;
  external 'OpenEventW@kernel32.dll stdcall';
function SetEvent(Handle: THandle): Boolean;
  external 'SetEvent@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): Boolean;
  external 'CloseHandle@kernel32.dll stdcall';

function HasVulkan: Boolean;
begin
  Result := FileExists(ExpandConstant('{sys}\vulkan-1.dll'));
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
  end else if MsgBox('Also delete your Talk To Me settings, word lists and downloaded speech models?'
                     + #13#10#13#10 + Data, mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
    DelTree(Data, True, True, True);
end;
