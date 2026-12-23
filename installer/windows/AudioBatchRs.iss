; Windows installer for the Rust AudioBatchRs application and its audiobatch-rs CLI.
; cargo xtask package builds the binaries, stages them, and compiles this script with Inno Setup 7.

#define ProductName "AudioBatchRs"
#define ProductAppId "BF5F8D2C-5062-4683-BD66-57C381FE6353"
#define GuiExeName "AudioBatchRs.exe"
#define CliName "audiobatch-rs"

#include RepoRoot + "\installer\windows\application.iss"
