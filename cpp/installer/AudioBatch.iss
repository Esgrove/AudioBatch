; Windows installer for the C++ AudioBatch application and its audiobatch CLI.
; cpp/package-windows.sh builds the binaries, stages them, and compiles this script with Inno Setup 7.

#define ProductName "AudioBatch"
#define ProductAppId "F533A91C-630A-47DE-9AD2-CA1077584FE9"
#define GuiExeName "AudioBatch.exe"
#define CliName "audiobatch"

#include RepoRoot + "\installer\windows\application.iss"
