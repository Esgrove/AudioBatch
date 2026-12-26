; Windows installer for the ImageControl RS VST3 and CLAP plugins, with the shared plugin layout in plugin.iss.
; Its AppId differs from the C++ version's, so both versions install, upgrade, and uninstall on their own.

#define ProductName "ImageControl RS"
#define ProductAppId "45CC028E-9F05-415D-B664-8890E2700869"
#define PackageName "ImageControlRS"
#define PluginFile "ImageControl RS.vst3"
#define ClapFile "ImageControl RS.clap"

#include SourcePath + "plugin.iss"
