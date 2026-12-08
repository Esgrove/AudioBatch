; Windows installer for the C++ ImageControl VST3 plugin.
; image-control-plugin/package-windows.sh builds the plugin, stages it, and compiles this script with Inno Setup 7.
; The staging directory holds the plugin as a single-file ImageControl.vst3 and licenses\THIRD-PARTY-NOTICES.txt.

#define ProductName "ImageControl"
#define ProductAppId "E9E22A0D-7462-4211-B9CF-24417468CA63"
; The VST3 folder: Common Files\VST3 for all users, or %LOCALAPPDATA%\Programs\Common\VST3 for the current user.
#define PluginDir "{autocf}\VST3"

#include RepoRoot + "\installer\windows\common.iss"

[Setup]
; Holds the uninstaller and the notices, so hosts never find them in the VST3 folder.
DefaultDirName={autopf}\{#ProductName}
DisableDirPage=yes
DisableProgramGroupPage=yes
UninstallDisplayIcon={uninstallexe}
OutputBaseFilename={#ProductName}-{#AppVersion}-x64-setup
VersionInfoDescription={#ProductName} Setup

[InstallDelete]
; A bundle folder of the same name would block the single-file plugin.
Type: filesandordirs; Name: "{#PluginDir}\ImageControl.vst3\Contents"
Type: dirifempty; Name: "{#PluginDir}\ImageControl.vst3"

[Files]
Source: "{#StageDir}\ImageControl.vst3"; DestDir: "{#PluginDir}"; Flags: ignoreversion{#SignFlags}
Source: "{#StageDir}\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion
