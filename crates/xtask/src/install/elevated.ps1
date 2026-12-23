# Installs plugin files into a system folder. The caller defines $directory, $log, and $plugins with Source and Name.
# Each plugin is a transaction of its own, which keeps the previous version when its rollback fails.
# The elevated window closes on its own, so the errors go to the log file.
$ErrorActionPreference = 'Stop'
$failures = @()
[IO.Directory]::CreateDirectory($directory) | Out-Null
foreach ($plugin in $plugins) {
    $transaction = $null
    $backup = $null
    $failure = $null
    $keepBackup = $false
    $committed = $false
    $publishing = $false
    $destination = Join-Path $directory $plugin.Name
    try {
        $transaction = Join-Path $directory ('.install.' + [guid]::NewGuid().ToString('N'))
        [IO.Directory]::CreateDirectory($transaction) | Out-Null
        $staged = Join-Path $transaction $plugin.Name
        $backup = Join-Path $transaction 'previous'
        [IO.File]::Copy($plugin.Source, $staged)
        $expected = (Get-FileHash -LiteralPath $plugin.Source).Hash
        if ((Get-FileHash -LiteralPath $staged).Hash -ne $expected) { throw 'Staged copy verification failed' }
        if (Test-Path -LiteralPath $destination) {
            Move-Item -LiteralPath $destination -Destination $backup
        }
        $publishing = $true
        Move-Item -LiteralPath $staged -Destination $destination
        if ((Get-FileHash -LiteralPath $destination).Hash -ne $expected) { throw 'Published copy verification failed' }
        $committed = $true
    } catch {
        $failure = $plugin.Name + ': ' + $_.Exception.Message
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
