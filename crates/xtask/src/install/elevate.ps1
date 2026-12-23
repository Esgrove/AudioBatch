# Runs the script in the environment in an elevated PowerShell, which asks the user once.
$ErrorActionPreference = 'Stop'
$encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($env:ELEVATED_SCRIPT))
$process = Start-Process powershell -Verb RunAs -Wait -PassThru -ArgumentList '-NoProfile', '-EncodedCommand', $encoded
exit $process.ExitCode
