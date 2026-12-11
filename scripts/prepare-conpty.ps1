#Requires -Version 7.0
[CmdletBinding()]
param([string]$Destination, [string]$ConPtyPackage)

$ErrorActionPreference = 'Stop'
if (!$Destination) {
    $manifest = Join-Path $PSScriptRoot '../Cargo.toml'
    $metadata = & cargo metadata --manifest-path $manifest --locked --no-deps --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE) { throw 'Cannot locate the Cargo target directory.' }
    $Destination = Join-Path $metadata.target_directory 'x86_64-pc-windows-msvc/release'
}
$directory = [IO.Directory]::CreateDirectory($ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Destination)).FullName
$version = '1.25.261109001'
$packageHash = '3D77F535DF848E44225C2A8912AC844FECB23F3057732B639F3034B587496F09'
$payload = [ordered]@{
    'runtimes/win-x64/native/conpty.dll' = 'E971856F89748DC3B458125E9AFDD79B5E9574A7C937676116D3CBBD3B71F492'
    'build/native/runtimes/x64/OpenConsole.exe' = 'B17E48B07EF153B420F0A6E178BACD31FB4C3390E21AE746586213FC0719A775'
}
if ($ConPtyPackage) {
    $ConPtyPackage = (Resolve-Path -LiteralPath $ConPtyPackage).ProviderPath
}

$mutex = [Threading.Mutex]::new($false, 'Local\ztermy-conpty-setup')
try { $null = $mutex.WaitOne() } catch [Threading.AbandonedMutexException] {}
try {
    $needed = @(foreach ($member in $payload.Keys) {
        $path = Join-Path $directory ([IO.Path]::GetFileName($member))
        if (![IO.File]::Exists($path) -or (Get-FileHash -LiteralPath $path).Hash -ne $payload[$member]) { $member }
    })
    if (!$needed.Count -and !$ConPtyPackage) { return $version }

    $stage = [IO.Directory]::CreateDirectory((Join-Path $directory ('.conpty-' + [guid]::NewGuid()))).FullName
    try {
        if (!$ConPtyPackage) {
            $id = 'microsoft.windows.console.conpty'
            $ConPtyPackage = Join-Path $stage 'conpty.nupkg'
            Invoke-WebRequest -Uri "https://api.nuget.org/v3-flatcontainer/$id/$version/$id.$version.nupkg" -OutFile $ConPtyPackage
        }
        if ((Get-FileHash -LiteralPath $ConPtyPackage).Hash -ne $packageHash) { throw "Unexpected SHA-256 for ConPTY $version." }
        if (!$needed.Count) { return $version }
        $zip = [IO.Compression.ZipFile]::OpenRead($ConPtyPackage)
        try {
            foreach ($member in $needed) {
                $staged = Join-Path $stage ([IO.Path]::GetFileName($member))
                [IO.Compression.ZipFileExtensions]::ExtractToFile($zip.GetEntry($member), $staged)
            }
        } finally { $zip.Dispose() }

        $installed = @()
        try {
            foreach ($member in $needed) {
                $name = [IO.Path]::GetFileName($member)
                $staged = Join-Path $stage $name
                $path = Join-Path $directory $name
                if ([IO.File]::Exists($path)) { [IO.File]::Replace($staged, $path, "$staged.bak") }
                else { [IO.File]::Move($staged, $path) }
                $installed += $name
            }
        } catch {
            foreach ($name in $installed) {
                $path = Join-Path $directory $name
                $backup = Join-Path $stage "$name.bak"
                if ([IO.File]::Exists($backup)) { [IO.File]::Move($backup, $path, $true) }
                else { [IO.File]::Delete($path) }
            }
            throw
        }
        foreach ($name in $installed) { [IO.File]::Delete((Join-Path $stage "$name.bak")) }
        $version
    } finally {
        $created = Get-Item -LiteralPath $stage
        if ($created.Parent.FullName -eq $directory -and $created.Name.StartsWith('.conpty-') -and
            ![IO.Directory]::GetFiles($created.FullName, '*.bak').Length) {
            Remove-Item -LiteralPath $created.FullName -Recurse -Force
        }
    }
} finally {
    $mutex.ReleaseMutex()
    $mutex.Dispose()
}
