; Inno Setup script for Interlude.
; Build with scripts\build.ps1, which builds the app, downloads the WebView2
; bootstrapper into installer\redist\ and passes AppVersion. To build by hand:
;   "C:\Program Files (x86)\Inno Setup 6\ISCC.exe" /DAppVersion=0.1.0 installer\setup.iss

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#define AppName "Interlude"
#define AppPublisher "FIM District Escanaba Event"
#define AppExe "interlude.exe"
#define RunKey "Software\Microsoft\Windows\CurrentVersion\Run"
#define FirewallRule "Interlude (mixer discovery)"
#define WebView2Bootstrapper "MicrosoftEdgeWebview2Setup.exe"
#define WebView2ClientKey "SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"

[Setup]
; Never change AppId: it is how upgrades find the existing installation. It is
; Interlude's own; never reuse Volunteer Check-In's.
AppId={{3C720A0B-2C20-4F92-A6DD-2F1675CF9403}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
DefaultDirName={autopf}\{#AppPublisher}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
; Program Files and the all-users startup entry (HKLM Run) need administrator rights.
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=Interlude-Setup-{#AppVersion}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
UninstallDisplayName={#AppName}
UninstallDisplayIcon={app}\{#AppExe}
SetupIconFile=..\app\icons\icon.ico
; PrepareToInstall closes Interlude itself (for every signed-in user), so skip
; Restart Manager's "close these applications?" page.
CloseApplications=no

[Files]
Source: "..\app\target\release\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
; Microsoft's Evergreen bootstrapper. Only extracted, and run, when the
; WebView2 runtime is missing (see PrepareToInstall).
Source: "redist\{#WebView2Bootstrapper}"; Flags: dontcopy

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"

[Registry]
; Start Interlude in the tray when any user signs in.
Root: HKLM; Subkey: "{#RunKey}"; ValueType: string; ValueName: "{#AppName}"; \
  ValueData: """{app}\{#AppExe}"" --minimized"; Flags: uninsdeletevalue

[Run]
; As the signed-in user, not the administrator who ran setup: Interlude controls
; that user's audio sessions.
Filename: "{app}\{#AppExe}"; Description: "Launch {#AppName}"; \
  Flags: nowait postinstall skipifsilent runasoriginaluser

[UninstallRun]
; Runs before any files are removed. See CloseInterlude for why /F is fine.
Filename: "{sys}\taskkill.exe"; Parameters: "/IM {#AppExe} /F"; Flags: runhidden; RunOnceId: "CloseInterlude"
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""{#FirewallRule}"""; \
  Flags: runhidden; RunOnceId: "RemoveFirewallRule"

[Code]
{ Ends every running Interlude (all users) so its exe can be replaced. A forced
  kill skips Interlude's own shutdown (which restores ducked apps), which is
  fine: the next start restores anything left ducked from the database. }
procedure CloseInterlude();
var
  ResultCode: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/IM {#AppExe} /F', '', SW_HIDE,
    ewWaitUntilTerminated, ResultCode);
end;

{ The Evergreen WebView2 runtime registers its version as "pv" under the
  EdgeUpdate client key: per machine (either registry view) or per user. }
function WebView2Version(): String;
var
  Version: String;
begin
  Result := '';
  if RegQueryStringValue(HKLM32, '{#WebView2ClientKey}', 'pv', Version) or
     RegQueryStringValue(HKLM64, '{#WebView2ClientKey}', 'pv', Version) or
     RegQueryStringValue(HKCU, '{#WebView2ClientKey}', 'pv', Version) then
    if (Version <> '') and (Version <> '0.0.0.0') then
      Result := Version;
end;

{ Installs the WebView2 runtime with the bundled bootstrapper, which downloads
  it from Microsoft. Returns an error message, or '' when it's installed. }
function InstallWebView2(): String;
var
  ResultCode: Integer;
begin
  Result := '';
  if WebView2Version() <> '' then
    exit;

  WizardForm.PreparingLabel.Caption := 'Installing the Microsoft Edge WebView2 Runtime...';
  WizardForm.PreparingLabel.Visible := True;
  ExtractTemporaryFile('{#WebView2Bootstrapper}');
  if not Exec(ExpandConstant('{tmp}\{#WebView2Bootstrapper}'), '/silent /install', '',
       SW_HIDE, ewWaitUntilTerminated, ResultCode) then
    ResultCode := -1;
  WizardForm.PreparingLabel.Visible := False;

  if WebView2Version() = '' then
    Result := '{#AppName} needs the Microsoft Edge WebView2 Runtime, and it could not be ' +
      'installed (code ' + IntToStr(ResultCode) + '). The installer downloads it from ' +
      'Microsoft, so check the internet connection and run setup again, or install it from ' +
      'https://developer.microsoft.com/microsoft-edge/webview2/ first.';
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  CloseInterlude();
  Result := InstallWebView2();
end;

{ The database, ads and log live in the data folder under the install folder.
  Interlude runs as whichever user is signed in, so every user may change it.
  SIDs, not names, so this works on any Windows language. }
procedure PrepareDataDir();
var
  DataDir: String;
  ResultCode: Integer;
begin
  DataDir := ExpandConstant('{app}\data');
  ForceDirectories(DataDir);
  { SYSTEM and Administrators: full control. BUILTIN\Users: modify. }
  Exec(ExpandConstant('{sys}\icacls.exe'),
    '"' + DataDir + '" /inheritance:r /grant:r *S-1-5-18:(OI)(CI)F *S-1-5-32-544:(OI)(CI)F ' +
    '*S-1-5-32-545:(OI)(CI)M',
    '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Exec(ExpandConstant('{sys}\icacls.exe'), '"' + DataDir + '\*" /reset /T /C /Q',
    '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
end;

{ Mixer Discover broadcasts /xinfo, and the mixer answers from its own
  address. Windows Firewall doesn't count that as a reply to the broadcast and
  drops it, so allow inbound UDP from port 10024 for Interlude. Connecting to
  a typed address works without this. Deleted first so upgrades don't add it
  twice. }
procedure AllowMixerDiscovery();
var
  ResultCode: Integer;
begin
  Exec(ExpandConstant('{sys}\netsh.exe'),
    'advfirewall firewall delete rule name="{#FirewallRule}"',
    '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Exec(ExpandConstant('{sys}\netsh.exe'),
    'advfirewall firewall add rule name="{#FirewallRule}" dir=in action=allow ' +
    'program="' + ExpandConstant('{app}\{#AppExe}') + '" protocol=UDP remoteport=10024 ' +
    'profile=any enable=yes',
    '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
  begin
    PrepareDataDir();
    AllowMixerDiscovery();
  end;
end;

{ Uninstalling removes only what setup installed, so the data folder (and the
  ads in it) stays. The app sits under a publisher folder shared with other
  apps, such as Volunteer Check-In; remove that folder too once it's empty.
  RemoveDir leaves it alone if anything else is still in it. }
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RemoveDir(ExpandConstant('{autopf}\{#AppPublisher}'));
end;
