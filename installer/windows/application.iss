; Windows installer layout shared by the C++ AudioBatch and the Rust AudioBatchRs applications,
; with the same Application and Command-Line Tool choices as their macOS installers.
; The product script defines ProductName, ProductAppId, GuiExeName, and CliName before including this file.
; The staging directory holds:
;   <GuiExeName>                     the GUI, installed into {app}
;   <CliName>.exe                    the CLI, installed into {app}\bin, which is added to PATH
;   licenses\                        the license notices, installed with either component
;   completions\<CliName>.ps1, .bash the shell completion scripts of the CLI
; The CLI lives in its own bin folder because Windows file names are case-insensitive,
; so AudioBatch.exe and audiobatch.exe cannot share a folder, and only the CLI belongs on PATH.

#ifndef GuiExeName
  #error The product script must define GuiExeName before including application.iss
#endif
#ifndef CliName
  #error The product script must define CliName before including application.iss
#endif

#include "common.iss"

[Setup]
DefaultDirName={autopf}\{#ProductName}
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\{#GuiExeName}
OutputBaseFilename={#ProductName}-{#AppVersion}-x64-setup
VersionInfoDescription={#ProductName} Setup
; Broadcasts the PATH change, so newly started terminals find the CLI.
ChangesEnvironment=yes

[Types]
Name: "full"; Description: "Application and command-line tool"
Name: "app"; Description: "Application only"
Name: "cli"; Description: "Command-line tool only"
Name: "custom"; Description: "Custom installation"; Flags: iscustom

[Components]
Name: "app"; Description: "{#ProductName} application"; Types: full app custom
Name: "cli"; Description: "{#CliName} command-line tool, added to PATH"; Types: full cli custom

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; \
  Components: app; Flags: unchecked
Name: "shellcompletions"; Description: "Install PowerShell and Git Bash completions for the current user"; \
  GroupDescription: "Command-line tool:"; Components: cli; Flags: unchecked

[InstallDelete]
; Removes the files of a component that an upgrade deselects.
Type: files; Name: "{app}\{#GuiExeName}"; Components: not app
Type: filesandordirs; Name: "{app}\bin"; Components: not cli
Type: filesandordirs; Name: "{app}\completions"; Components: not cli

[Files]
Source: "{#StageDir}\{#GuiExeName}"; DestDir: "{app}"; Components: app; Flags: ignoreversion{#SignFlags}
Source: "{#StageDir}\{#CliName}.exe"; DestDir: "{app}\bin"; Components: cli; Flags: ignoreversion{#SignFlags}
Source: "{#StageDir}\licenses\*"; DestDir: "{app}\licenses"; Components: app or cli; \
  Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#StageDir}\completions\*"; DestDir: "{app}\completions"; Components: cli; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#ProductName}"; Filename: "{app}\{#GuiExeName}"; Components: app
Name: "{autodesktop}\{#ProductName}"; Filename: "{app}\{#GuiExeName}"; Components: app; Tasks: desktopicon

[Run]
; The completions go into the home folder of the user who started Setup, not of the elevated administrator.
Filename: "{app}\bin\{#CliName}.exe"; Parameters: "completion powershell --install"; Tasks: shellcompletions; \
  StatusMsg: "Installing PowerShell completions..."; Flags: runasoriginaluser runhidden
Filename: "{app}\bin\{#CliName}.exe"; Parameters: "completion bash --install"; Tasks: shellcompletions; \
  StatusMsg: "Installing Git Bash completions..."; Flags: runasoriginaluser runhidden
Filename: "{app}\{#GuiExeName}"; Description: "{cm:LaunchProgram,{#StringChange(ProductName, '&', '&&')}}"; \
  Components: app; Flags: postinstall nowait skipifsilent

[Code]
const
  SystemEnvironmentKey = 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment';
  UserEnvironmentKey = 'Environment';

// The machine environment for an all-users install, or the user environment for a current-user install.
function EnvironmentRootKey: Integer;
begin
  if IsAdminInstallMode then
    Result := HKEY_LOCAL_MACHINE
  else
    Result := HKEY_CURRENT_USER;
end;

function EnvironmentSubkey: String;
begin
  if IsAdminInstallMode then
    Result := SystemEnvironmentKey
  else
    Result := UserEnvironmentKey;
end;

function IsSamePathEntry(const Entry, Directory: String): Boolean;
begin
  Result := CompareText(RemoveBackslashUnlessRoot(Trim(Entry)), RemoveBackslashUnlessRoot(Directory)) = 0;
end;

// Adds the CLI folder to the end of PATH, or removes every entry of it, leaving other entries unchanged.
procedure UpdateCliPath(const Add: Boolean);
var
  Directory, Paths, UpdatedPaths: String;
  Entries: TArrayOfString;
  Index: Integer;
  Found: Boolean;
begin
  Directory := ExpandConstant('{app}\bin');
  if not RegQueryStringValue(EnvironmentRootKey, EnvironmentSubkey, 'Path', Paths) then
    Paths := '';
  Entries := StringSplit(Paths, [';'], stExcludeEmpty);
  UpdatedPaths := '';
  Found := False;
  for Index := 0 to GetArrayLength(Entries) - 1 do
  begin
    if IsSamePathEntry(Entries[Index], Directory) then
    begin
      Found := True;
      if not Add then
        Continue;
    end;
    if UpdatedPaths <> '' then
      UpdatedPaths := UpdatedPaths + ';';
    UpdatedPaths := UpdatedPaths + Entries[Index];
  end;
  if Found = Add then
    Exit;
  if Add then
  begin
    if UpdatedPaths <> '' then
      UpdatedPaths := UpdatedPaths + ';';
    UpdatedPaths := UpdatedPaths + Directory;
  end;
  // An expandable string keeps references such as %USERPROFILE% in the other entries intact.
  if RegWriteExpandStringValue(EnvironmentRootKey, EnvironmentSubkey, 'Path', UpdatedPaths) then
    Log('Updated PATH: ' + UpdatedPaths)
  else
    Log('Could not update PATH');
end;

<event('CurStepChanged')>
procedure UpdateCliPathAfterInstall(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    UpdateCliPath(WizardIsComponentSelected('cli'));
end;

<event('CurUninstallStepChanged')>
procedure RemoveCliPathOnUninstall(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    UpdateCliPath(False);
end;
