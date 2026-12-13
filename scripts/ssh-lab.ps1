#Requires -Version 7.0
[CmdletBinding()]
param([switch]$Native, [switch]$SilentLink, [switch]$Vim, [switch]$Saved, [switch]$MeasureTransfer, [string]$ConPtyPackage)
$ErrorActionPreference = 'Stop'
$lab = Join-Path $PSScriptRoot '../.local/ssh-lab'
$fixture = Get-Content -LiteralPath (Join-Path $lab 'settings.json') -Raw | ConvertFrom-Json
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).ProviderPath
$buildProfile = if ($MeasureTransfer) { 'release' } else { 'test' }
$build = & cargo test --profile $buildProfile --manifest-path (Join-Path $root 'Cargo.toml') --locked --target x86_64-pc-windows-msvc --test ssh_live --no-run --message-format=json
if ($LASTEXITCODE -ne 0) { throw 'Building SSH lab test failed' }
$exe = $build | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object { $_.target.name -eq 'ssh_live' -and $_.executable } | Select-Object -Last 1 -ExpandProperty executable
$start = [Diagnostics.ProcessStartInfo]::new($exe)
$start.WorkingDirectory = $root
$start.UseShellExecute = $false
$start.ArgumentList.Add('--ignored')
if ($MeasureTransfer) {
    $start.ArgumentList.Add('--nocapture')
    $start.Environment['ZTERMY_LAB_MEASURE_TRANSFER'] = '1'
}
$credential = Import-Clixml -LiteralPath (Join-Path $lab 'password.clixml')
$start.Environment['ZTERMY_LAB_HOST'] = $fixture.host
$start.Environment['ZTERMY_LAB_PORT'] = [string]$fixture.port
$start.Environment['ZTERMY_LAB_PASSWORD_USER'] = $fixture.password_user
$start.Environment['ZTERMY_LAB_PASSWORD'] = $credential.GetNetworkCredential().Password
$start.Environment['ZTERMY_LAB_KEY_USER'] = $fixture.key_user
$start.Environment['ZTERMY_LAB_KEY'] = $fixture.private_key
$start.Environment['ZTERMY_LAB_KNOWN_HOSTS'] = (Resolve-Path -LiteralPath (Join-Path $lab 'known_hosts')).ProviderPath
$run = [Diagnostics.Process]::Start($start)
try {
    $run.WaitForExit()
    if ($run.ExitCode -ne 0) { throw "SSH lab check failed ($($run.ExitCode))" }
} finally {
    $run.Dispose()
    $null = $start.Environment.Remove('ZTERMY_LAB_PASSWORD')
}

if ($Native -or $SilentLink -or $Vim -or $Saved) {
    & cargo build --manifest-path (Join-Path $root 'Cargo.toml') --locked --features bundled-conpty --target x86_64-pc-windows-msvc --release
    if ($LASTEXITCODE -ne 0) { throw 'Building native SSH client failed' }
    $metadata = & cargo metadata --manifest-path (Join-Path $root 'Cargo.toml') --no-deps --locked --format-version 1 | ConvertFrom-Json
    $release = Join-Path $metadata.target_directory 'x86_64-pc-windows-msvc/release/ztermy.exe'
    $null = & (Join-Path $PSScriptRoot 'prepare-conpty.ps1') -Destination (Split-Path -LiteralPath $release) -ConPtyPackage $ConPtyPackage
    $shellArgs = @('-NoLogo', '-NoProfile', '-NonInteractive', '-MTA', '-ExecutionPolicy', 'Bypass')
    if ($Native -or $SilentLink -or $Vim) {
        $windowArgs = @('-File', (Join-Path $PSScriptRoot 'ssh-window.ps1'), '-Executable', $release, '-Lab', $lab)
        if ($SilentLink) { $windowArgs += '-SilentLink' }
        if ($Vim) { $windowArgs += '-Vim' }
        & powershell.exe @shellArgs @windowArgs
        if ($LASTEXITCODE -ne 0) { throw 'SSH window verification failed' }
        & powershell.exe @shellArgs -File (Join-Path $PSScriptRoot 'ssh-split-window.ps1') -Executable $release -Lab $lab
        if ($LASTEXITCODE -ne 0) { throw 'SSH split verification failed' }
    }
    if ($Saved) {
        & powershell.exe @shellArgs -File (Join-Path $PSScriptRoot 'ssh-saved-window.ps1') -Executable $release -Lab $lab
        if ($LASTEXITCODE -ne 0) { throw 'Saved SSH window verification failed' }
        & powershell.exe @shellArgs -File (Join-Path $PSScriptRoot 'ssh-history-window.ps1') -Executable $release -Lab $lab
        if ($LASTEXITCODE -ne 0) { throw 'Offline SSH workspace verification failed' }
    }
}
