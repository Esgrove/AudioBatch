; Windows installer for the MS Control RS VST3 and CLAP plugins, with the shared plugin layout in plugin.iss.
; Its AppId differs from the C++ version's, so both versions install, upgrade, and uninstall on their own.

#define ProductName "MS Control RS"
#define ProductAppId "A645957D-E4C3-41CB-B17A-CF7FE8956EF5"
#define PackageName "MSControlRS"
#define PluginFile "MS Control RS.vst3"
#define ClapFile "MS Control RS.clap"

#include SourcePath + "plugin.iss"
