; Windows installer layout shared by the C++ and Rust versions of the ImageControl and MS Control plugins.
; Each product script defines ProductName, ProductAppId, PackageName, and PluginFile before including this file,
; and ClapFile when the plugin also has a CLAP.
; PackageName is the setup file name stem, and PluginFile and ClapFile the installed single-file plugin names.
; cargo xtask package builds the plugin, stages it, and compiles the product script with Inno Setup 7.
; Besides the defines of common.iss, it passes these:
;   IncludeVst3    defined when the installer has the VST3
;   IncludeClap    defined when the installer has the CLAP
;   PackageSuffix  the text after the version in the setup file name, for an installer with only some formats
; The staging directory holds the included plugin files, licenses\THIRD-PARTY-NOTICES.txt,
; and the page of the user guide in guide\.

#ifndef PackageName
  #error The product script must define PackageName before including plugin.iss
#endif
#ifndef PluginFile
  #error The product script must define PluginFile before including plugin.iss
#endif
#ifndef PackageSuffix
  #define PackageSuffix ""
#endif
#ifndef IncludeVst3
  #ifndef IncludeClap
    #error Define IncludeVst3, IncludeClap, or both, such as with ISCC -dIncludeVst3
  #endif
#endif
#ifdef IncludeClap
  #ifndef ClapFile
    #error The product script must define ClapFile to include the CLAP
  #endif
#endif

; The user chooses between the formats only when the installer has both.
#define Vst3Component ""
#define ClapComponent ""
#ifdef IncludeVst3
  #ifdef IncludeClap
    #define FormatChoice
    #define Vst3Component "Components: vst3; "
    #define ClapComponent "Components: clap; "
  #endif
#endif

; The plugin folders: Common Files\VST3 and Common Files\CLAP for all users,
; or the same folders in %LOCALAPPDATA%\Programs\Common for the current user.
#define PluginDir "{autocf}\VST3"
#define ClapDir "{autocf}\CLAP"

#include RepoRoot + "\installer\windows\common.iss"

[Setup]
; Holds the uninstaller, the user guide, and the notices, so hosts never find them in the plugin folders.
DefaultDirName={autopf}\{#ProductName}
DisableDirPage=yes
DisableProgramGroupPage=yes
UninstallDisplayIcon={uninstallexe}
OutputBaseFilename={#PackageName}-{#AppVersion}{#PackageSuffix}-x64-setup
VersionInfoDescription={#ProductName} Setup

#ifdef FormatChoice
[Types]
Name: "full"; Description: "VST3 and CLAP"
Name: "custom"; Description: "Custom installation"; Flags: iscustom

[Components]
Name: "vst3"; Description: "{#ProductName} VST3"; Types: full custom
Name: "clap"; Description: "{#ProductName} CLAP"; Types: full custom
#endif

[InstallDelete]
#ifdef FormatChoice
; Removes the format that an upgrade deselects.
Type: files; Name: "{#PluginDir}\{#PluginFile}"; Components: not vst3
Type: files; Name: "{#ClapDir}\{#ClapFile}"; Components: not clap
#endif
#ifdef IncludeVst3
; A bundle folder of the same name would block the single-file plugin.
Type: filesandordirs; Name: "{#PluginDir}\{#PluginFile}\Contents"
Type: dirifempty; Name: "{#PluginDir}\{#PluginFile}"
#endif

[Files]
#ifdef IncludeVst3
Source: "{#StageDir}\{#PluginFile}"; DestDir: "{#PluginDir}"; {#Vst3Component}Flags: ignoreversion{#SignFlags}
#endif
#ifdef IncludeClap
Source: "{#StageDir}\{#ClapFile}"; DestDir: "{#ClapDir}"; {#ClapComponent}Flags: ignoreversion{#SignFlags}
#endif
Source: "{#StageDir}\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "{#StageDir}\guide\*"; DestDir: "{app}"; Flags: ignoreversion
