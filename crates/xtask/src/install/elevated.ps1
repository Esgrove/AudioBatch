# Installs plugin files and bundles into system folders.
# The caller defines $log, and $plugins with the Source and the Destination of each plugin.
# Each plugin is a transaction of its own, which keeps the previous version when its rollback fails.
# The elevated window closes on its own, so the errors go to the log file.
$ErrorActionPreference = 'Stop'
$failures = @()
# Returns the hash of a file, or the relative path and the hash of every file in a bundle.
function Get-Fingerprint([string] $path) {
    if (![IO.Directory]::Exists($path)) { return (Get-FileHash -LiteralPath $path).Hash }
    $files = [IO.Directory]::GetFiles($path, '*', [IO.SearchOption]::AllDirectories)
    $lines = $files | ForEach-Object { $_.Substring($path.Length) + ' ' + (Get-FileHash -LiteralPath $_).Hash }
    return ($lines | Sort-Object) -join [Environment]::NewLine
}
foreach ($plugin in $plugins) {
    $transaction = $null
    $backup = $null
    $failure = $null
    $keepBackup = $false
    $committed = $false
    $publishing = $false
    $destination = $plugin.Destination
    $directory = [IO.Path]::GetDirectoryName($destination)
    $name = [IO.Path]::GetFileName($destination)
    try {
        $transaction = Join-Path $directory ('.install.' + [guid]::NewGuid().ToString('N'))
        [IO.Directory]::CreateDirectory($transaction) | Out-Null
        $staged = Join-Path $transaction $name
        $backup = Join-Path $transaction 'previous'
        Copy-Item -LiteralPath $plugin.Source -Destination $staged -Recurse
        $expected = Get-Fingerprint $plugin.Source
        if ((Get-Fingerprint $staged) -ne $expected) { throw 'Staged copy verification failed' }
        if (Test-Path -LiteralPath $destination) {
            Move-Item -LiteralPath $destination -Destination $backup
        }
        $publishing = $true
        Move-Item -LiteralPath $staged -Destination $destination
        if ((Get-Fingerprint $destination) -ne $expected) { throw 'Published copy verification failed' }
        $committed = $true
    } catch {
        $failure = $name + ': ' + $_.Exception.Message
        if (!$committed -and $backup -and (Test-Path -LiteralPath $backup)) {
            try {
                if (Test-Path -LiteralPath $destination) {
                    Remove-Item -LiteralPath $destination -Recurse -Force
                }
                Move-Item -LiteralPath $backup -Destination $destination
            } catch {
                $keepBackup = $true
                $failure += '; Recovery failed. Previous installation kept at ' + $backup + '. ' + $_.Exception.Message
            }
        } elseif ($publishing -and (Test-Path -LiteralPath $destination)) {
            try { Remove-Item -LiteralPath $destination -Recurse -Force } catch {
                $keepBackup = $true
                $failure += '; Failed to remove the incomplete installation. ' + $_.Exception.Message
            }
        }
    }
    if ($transaction -and !$keepBackup -and (Test-Path -LiteralPath $transaction)) {
        try { Remove-Item -LiteralPath $transaction -Recurse -Force } catch {
            $failure += '; Failed to delete ' + $transaction + '. ' + $_.Exception.Message
        }
    }
    if ($failure) { $failures += $failure }
}
if ($failures.Count -gt 0) {
    $failures -join [Environment]::NewLine | Out-File -LiteralPath $log -Encoding utf8
    exit 1
}
