#Requires -Version 7.0
[CmdletBinding()]
param([switch]$Native, [switch]$Ime, [string]$ConPtyPackage)

$ErrorActionPreference = 'Stop'
$target = 'x86_64-pc-windows-msvc'

function Invoke-Cargo([string[]]$Arguments) {
    & cargo @Arguments
    if ($LASTEXITCODE -ne 0) { throw "cargo $($Arguments -join ' ') failed ($LASTEXITCODE)" }
}

Push-Location (Join-Path $PSScriptRoot '..')
try {
    & (Join-Path $PSScriptRoot 'check-source-size.ps1')
    Invoke-Cargo @('fmt', '--all', '--', '--check')
    Invoke-Cargo @('clippy', '--locked', '--all-targets', '--all-features', '--target', $target, '--', '-D', 'warnings')
    Invoke-Cargo @('test', '--locked', '--target', $target)
    Invoke-Cargo @('build', '--locked', '--release', '--features', 'bundled-conpty', '--target', $target)
    if ($Native -or $Ime) {
        $metadata = Invoke-Cargo @('metadata', '--locked', '--format-version', '1', '--no-deps') | ConvertFrom-Json
        $exe = Join-Path $metadata.target_directory "$target/release/ztermy.exe"
        $null = & (Join-Path $PSScriptRoot 'prepare-conpty.ps1') -Destination (Split-Path -LiteralPath $exe) -ConPtyPackage $ConPtyPackage
        if ($ConPtyPackage) { & (Join-Path $PSScriptRoot 'installer/check-conpty-update.ps1') -ConPtyPackage $ConPtyPackage }
        & powershell.exe -NoLogo -NoProfile -NonInteractive -MTA -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'native-smoke.ps1') -Executable $exe
        if ($LASTEXITCODE -ne 0) { throw "Native window checks failed ($LASTEXITCODE)" }
        & powershell.exe -NoLogo -NoProfile -NonInteractive -MTA -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'frame-window.ps1') -Executable $exe
        if ($LASTEXITCODE -ne 0) { throw "Window frame checks failed ($LASTEXITCODE)" }
        & powershell.exe -NoLogo -NoProfile -NonInteractive -MTA -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'multi-window.ps1') -Executable $exe
        if ($LASTEXITCODE -ne 0) { throw "Cross-window checks failed ($LASTEXITCODE)" }
        & powershell.exe -NoLogo -NoProfile -NonInteractive -MTA -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'local-window.ps1') -Executable $exe
        if ($LASTEXITCODE -ne 0) { throw "Native local shell checks failed ($LASTEXITCODE)" }
        & powershell.exe -NoLogo -NoProfile -NonInteractive -MTA -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'split-window.ps1') -Executable $exe
        if ($LASTEXITCODE -ne 0) { throw "Terminal split checks failed ($LASTEXITCODE)" }
        & powershell.exe -NoLogo -NoProfile -NonInteractive -MTA -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'settings-window.ps1') -Executable $exe
        if ($LASTEXITCODE -ne 0) { throw "Native settings checks failed ($LASTEXITCODE)" }
        & powershell.exe -NoLogo -NoProfile -NonInteractive -MTA -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'history-window.ps1') -Executable $exe
        if ($LASTEXITCODE -ne 0) { throw "Workspace restore checks failed ($LASTEXITCODE)" }
        & powershell.exe -NoLogo -NoProfile -NonInteractive -MTA -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'find-window.ps1') -Executable $exe
        if ($LASTEXITCODE -ne 0) { throw "Native terminal search failed ($LASTEXITCODE)" }
        & powershell.exe -NoLogo -NoProfile -NonInteractive -MTA -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'saved-list-window.ps1') -Executable $exe
        if ($LASTEXITCODE -ne 0) { throw "Saved connection filter checks failed ($LASTEXITCODE)" }
        & powershell.exe -NoLogo -NoProfile -NonInteractive -MTA -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'save-login-window.ps1') -Executable $exe
        if ($LASTEXITCODE -ne 0) { throw "Offline connection save checks failed ($LASTEXITCODE)" }
        & powershell.exe -NoLogo -NoProfile -NonInteractive -MTA -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'desktop-window.ps1') -Executable $exe
        if ($LASTEXITCODE -ne 0) { throw "Desktop integration checks failed ($LASTEXITCODE)" }
        if ($Ime) {
            & powershell.exe -NoLogo -NoProfile -NonInteractive -MTA -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'ime-window.ps1') -Executable $exe
            if ($LASTEXITCODE -ne 0) { throw "Native IME checks failed ($LASTEXITCODE)" }
        }
    }
} finally {
    Pop-Location
}
