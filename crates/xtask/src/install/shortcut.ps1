# Creates a Start Menu shortcut. The environment names the application and the shortcut.
$ErrorActionPreference = 'Stop'
[IO.Directory]::CreateDirectory((Split-Path -Parent $env:SHORTCUT_PATH)) | Out-Null
$shell = New-Object -ComObject WScript.Shell
$shortcut = $shell.CreateShortcut($env:SHORTCUT_PATH)
$shortcut.TargetPath = $env:SHORTCUT_TARGET
$shortcut.WorkingDirectory = Split-Path -Parent $env:SHORTCUT_TARGET
$shortcut.IconLocation = $env:SHORTCUT_TARGET
$shortcut.Save()
