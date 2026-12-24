; Windows installer layout shared by the C++ ImageControl and MS Control VST3 plugins.
; Each product script defines ProductName, ProductAppId, PackageName, and PluginFile before including this file.
; PackageName is the setup file name stem, and PluginFile the installed single-file VST3 name.
; cargo xtask package builds the plugin, stages it, and compiles the product script with Inno Setup 7.
; The staging directory holds the plugin as PluginFile, licenses\THIRD-PARTY-NOTICES.txt,
; and the page of the user guide in guide\.

#ifndef PackageName
  #error The product script must define PackageName before including plugin.iss
#endif
#ifndef PluginFile
  #error The product script must define PluginFile before including plugin.iss
#endif

; The VST3 folder: Common Files\VST3 for all users, or %LOCALAPPDATA%\Programs\Common\VST3 for the current user.
#define PluginDir "{autocf}\VST3"

#include RepoRoot + "\installer\windows\common.iss"

[Setup]
; Holds the uninstaller, the user guide, and the notices, so hosts never find them in the VST3 folder.
DefaultDirName={autopf}\{#ProductName}
DisableDirPage=yes
DisableProgramGroupPage=yes
UninstallDisplayIcon={uninstallexe}
OutputBaseFilename={#PackageName}-{#AppVersion}-x64-setup
VersionInfoDescription={#ProductName} Setup

[InstallDelete]
; A bundle folder of the same name would block the single-file plugin.
Type: filesandordirs; Name: "{#PluginDir}\{#PluginFile}\Contents"
Type: dirifempty; Name: "{#PluginDir}\{#PluginFile}"

[Files]
Source: "{#StageDir}\{#PluginFile}"; DestDir: "{#PluginDir}"; Flags: ignoreversion{#SignFlags}
Source: "{#StageDir}\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "{#StageDir}\guide\*"; DestDir: "{app}"; Flags: ignoreversion
