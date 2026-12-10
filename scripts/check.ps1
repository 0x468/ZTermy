#Requires -Version 7.0
[CmdletBinding()]
param([switch]$Native)

$ErrorActionPreference = 'Stop'
$target = 'x86_64-pc-windows-msvc'

function Invoke-Cargo([string[]]$Arguments) {
    & cargo @Arguments
    if ($LASTEXITCODE -ne 0) { throw "cargo $($Arguments -join ' ') failed ($LASTEXITCODE)" }
}

Push-Location (Join-Path $PSScriptRoot '..')
try {
    Invoke-Cargo @('fmt', '--all', '--', '--check')
    Invoke-Cargo @('clippy', '--locked', '--all-targets', '--target', $target, '--', '-D', 'warnings')
    Invoke-Cargo @('test', '--locked', '--target', $target)
    Invoke-Cargo @('build', '--locked', '--release', '--target', $target)
    if ($Native) {
        $metadata = Invoke-Cargo @('metadata', '--locked', '--format-version', '1', '--no-deps') | ConvertFrom-Json
        $package = $metadata.packages | Where-Object name -eq 'ztermy'
        $exe = Join-Path $metadata.target_directory "$target/release/ztermy.exe"
        & powershell.exe -NoLogo -NoProfile -NonInteractive -MTA -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'native-smoke.ps1') -Executable $exe -PackageVersion $package.version
        if ($LASTEXITCODE -ne 0) { throw "Native window checks failed ($LASTEXITCODE)" }
    }
} finally {
    Pop-Location
}
