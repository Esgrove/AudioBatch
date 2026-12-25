; Windows installer layout shared by the C++ AudioBatch and the Rust AudioBatchRs applications,
; with the same Application and Command-Line Tool choices as their macOS installers.
; The product script defines ProductName, ProductAppId, GuiExeName, and CliName before including this file.
; The staging directory holds:
;   <GuiExeName>                     the GUI, installed into {app}
;   cli\<CliName>.exe                the CLI, installed into the CLI folder described below
;   licenses\                        the license notices, installed with either component
;   guide\                           the page of the user guide, installed into {app} with either component
;   completions\<CliName>.ps1, .bash the shell completion scripts of the CLI
; The CLI lives in its own bin folder because Windows file names are case-insensitive,
; so AudioBatch.exe and audiobatch.exe cannot share a folder, and only the CLI belongs on PATH.
; A current-user install puts the CLI into %USERPROFILE%\.local\bin when PATH already lists that folder,
; the folder that cargo xtask install uses, and leaves PATH unchanged.
; Otherwise the CLI goes into {app}\bin, which is added to PATH.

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
; Its shortcuts from [Icons] would otherwise point to the deleted application.
Type: files; Name: "{autoprograms}\{#ProductName}.lnk"; Components: not app
Type: files; Name: "{autodesktop}\{#ProductName}.lnk"; Components: not app
Type: filesandordirs; Name: "{app}\bin"; Components: not cli
Type: filesandordirs; Name: "{app}\completions"; Components: not cli
; Removes the bin folder of an earlier install when the CLI moves to the user's .local\bin folder.
Type: filesandordirs; Name: "{app}\bin"; Check: CliUsesLocalBin

[Files]
Source: "{#StageDir}\{#GuiExeName}"; DestDir: "{app}"; Components: app; Flags: ignoreversion{#SignFlags}
Source: "{#StageDir}\cli\{#CliName}.exe"; DestDir: "{code:CliDirectory}"; Components: cli; \
  Flags: ignoreversion{#SignFlags}
Source: "{#StageDir}\licenses\*"; DestDir: "{app}\licenses"; Components: app or cli; \
  Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#StageDir}\guide\*"; DestDir: "{app}"; Components: app or cli; Flags: ignoreversion
Source: "{#StageDir}\completions\*"; DestDir: "{app}\completions"; Components: cli; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#ProductName}"; Filename: "{app}\{#GuiExeName}"; Components: app
Name: "{autodesktop}\{#ProductName}"; Filename: "{app}\{#GuiExeName}"; Components: app; Tasks: desktopicon

[Run]
; The completions go into the home folder of the user who started Setup, not of the elevated administrator.
Filename: "{code:CliDirectory}\{#CliName}.exe"; Parameters: "completion powershell --install"; \
  Tasks: shellcompletions; StatusMsg: "Installing PowerShell completions..."; Flags: runasoriginaluser runhidden
Filename: "{code:CliDirectory}\{#CliName}.exe"; Parameters: "completion bash --install"; Tasks: shellcompletions; \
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

// Compares a PATH entry with a folder, ignoring case, a trailing backslash, and forward slashes,
// and expanding %USERPROFILE%, so the unexpanded and expanded forms of an entry both match.
function IsSamePathEntry(const Entry, Directory: String): Boolean;
var
  Normalized: String;
begin
  Normalized := Trim(Entry);
  StringChangeEx(Normalized, '/', '\', True);
  if CompareText(Copy(Normalized, 1, Length('%USERPROFILE%')), '%USERPROFILE%') = 0 then
    Normalized := ExpandConstant('{%USERPROFILE}') + Copy(Normalized, Length('%USERPROFILE%') + 1, MaxInt);
  Result := CompareText(RemoveBackslashUnlessRoot(Normalized), RemoveBackslashUnlessRoot(Directory)) = 0;
end;

function PathListsDirectory(const RootKey: Integer; const Subkey, Directory: String): Boolean;
var
  Paths: String;
  Entries: TArrayOfString;
  Index: Integer;
begin
  Result := False;
  if not RegQueryStringValue(RootKey, Subkey, 'Path', Paths) then
    Exit;
  Entries := StringSplit(Paths, [';'], stExcludeEmpty);
  for Index := 0 to GetArrayLength(Entries) - 1 do
    if IsSamePathEntry(Entries[Index], Directory) then
    begin
      Result := True;
      Exit;
    end;
end;

function LocalBinDirectory: String;
begin
  Result := ExpandConstant('{%USERPROFILE}\.local\bin');
end;

var
  CliDirectoryResolved: Boolean;
  CliDirectoryUsesLocalBin: Boolean;

// A current-user install reuses %USERPROFILE%\.local\bin when the user or machine PATH already lists it.
// An all-users install never does, because the folder belongs to the one user who ran Setup.
function CliUsesLocalBin: Boolean;
begin
  if not CliDirectoryResolved then
  begin
    CliDirectoryUsesLocalBin := not IsAdminInstallMode and
      (PathListsDirectory(HKEY_CURRENT_USER, UserEnvironmentKey, LocalBinDirectory) or
       PathListsDirectory(HKEY_LOCAL_MACHINE, SystemEnvironmentKey, LocalBinDirectory));
    CliDirectoryResolved := True;
    if CliDirectoryUsesLocalBin then
      Log('PATH lists ' + LocalBinDirectory + ', so the CLI is installed there');
  end;
  Result := CliDirectoryUsesLocalBin;
end;

// The folder that receives the CLI, used as the scripted constant {code:CliDirectory}.
function CliDirectory(Param: String): String;
begin
  if CliUsesLocalBin then
    Result := LocalBinDirectory
  else
    Result := ExpandConstant('{app}\bin');
end;

// Remembers where the CLI went, so an upgrade can remove a copy that it moves elsewhere.
procedure RegisterPreviousData(PreviousDataKey: Integer);
var
  Directory: String;
begin
  if WizardIsComponentSelected('cli') then
    Directory := CliDirectory('')
  else
    Directory := '';
  SetPreviousData(PreviousDataKey, 'CliDirectory', Directory);
end;

// Deletes the CLI that an earlier install put into .local\bin, when this install puts it elsewhere or leaves it out.
// The {app}\bin folder is handled by [InstallDelete].
procedure RemoveMovedLocalCli;
var
  PreviousDirectory: String;
begin
  PreviousDirectory := GetPreviousData('CliDirectory', '');
  if (PreviousDirectory = '') or not IsSamePathEntry(PreviousDirectory, LocalBinDirectory) then
    Exit;
  if WizardIsComponentSelected('cli') and CliUsesLocalBin then
    Exit;
  if DeleteFile(AddBackslash(PreviousDirectory) + '{#CliName}.exe') then
    Log('Removed the CLI of the earlier install from ' + PreviousDirectory);
end;

// Adds the {app}\bin CLI folder to the end of PATH, or removes every entry of it, leaving other entries unchanged.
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
  if CurStep = ssInstall then
    RemoveMovedLocalCli;
  // The .local\bin folder is already on PATH, so only the {app}\bin folder is added.
  if CurStep = ssPostInstall then
    UpdateCliPath(WizardIsComponentSelected('cli') and not CliUsesLocalBin);
end;

<event('CurUninstallStepChanged')>
procedure RemoveCliPathOnUninstall(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    UpdateCliPath(False);
end;
