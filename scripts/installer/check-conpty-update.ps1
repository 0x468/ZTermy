#Requires -Version 7.0
[CmdletBinding()]
param([Parameter(Mandatory)][string]$ConPtyPackage)

$ErrorActionPreference = 'Stop'
$prepare = Join-Path $PSScriptRoot '../prepare-conpty.ps1'
$temporary = [IO.Directory]::CreateTempSubdirectory('ztermy-conpty-update-')
try {
    $dll = Join-Path $temporary.FullName 'conpty.dll'
    $hostFile = Join-Path $temporary.FullName 'OpenConsole.exe'
    [IO.File]::WriteAllText($dll, 'previous DLL')
    [IO.File]::WriteAllText($hostFile, 'running host')
    $locked = [IO.File]::OpenRead($hostFile)
    try {
        $failed = $false
        try { $null = & $prepare -Destination $temporary.FullName -ConPtyPackage $ConPtyPackage }
        catch [IO.IOException] { $failed = $true }
        if (!$failed -or [IO.File]::ReadAllText($dll) -ne 'previous DLL' -or [IO.File]::ReadAllText($hostFile) -ne 'running host') {
            throw 'Updating a running host did not restore the previous pair.'
        }
    } finally { $locked.Dispose() }

    $version = & $prepare -Destination $temporary.FullName -ConPtyPackage $ConPtyPackage
    foreach ($path in $dll, $hostFile) {
        if ((Get-Item -LiteralPath $path).VersionInfo.ProductVersion -ne $version) { throw "Wrong ConPTY version in $path" }
    }
    $locked = [IO.File]::OpenRead($hostFile)
    try {
        if ((& $prepare -Destination $temporary.FullName) -ne $version) { throw 'Could not reuse the running, verified host.' }
    } finally { $locked.Dispose() }
    'PASS locked ConPTY update, pair restoration and offline reuse'
} finally {
    if ($temporary.Parent.FullName -eq [IO.Path]::GetTempPath().TrimEnd('\') -and $temporary.Name.StartsWith('ztermy-conpty-update-')) {
        Remove-Item -LiteralPath $temporary.FullName -Recurse -Force
    }
}
