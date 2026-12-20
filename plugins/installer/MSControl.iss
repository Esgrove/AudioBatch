; Windows installer for the C++ MS Control VST3 plugin, with the shared plugin layout in plugin.iss.
; Its AppId differs from ImageControl's, so each plugin installs, upgrades, and uninstalls on its own.

#define ProductName "MS Control"
#define ProductAppId "A2345F25-6625-4CB2-88E2-0D5A46068920"
#define PackageName "MSControl"
#define PluginFile "MS Control.vst3"

#include SourcePath + "plugin.iss"
