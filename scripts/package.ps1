#Requires -Version 7.0
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateScript({
        $_.Major -le 255 -and $_.Minor -le 255 -and $_.Build -ge 0 -and $_.Build -le 65535 -and $_.Revision -eq -1
    })][version]$PackageVersion,
    [string]$OutputDirectory = 'dist',
    [string]$Wixl = 'wixl',
    [string]$CargoAbout = 'cargo-about',
    [string]$ConPtyPackage
)

$ErrorActionPreference = 'Stop'
$target = 'x86_64-pc-windows-msvc'
$root = (Get-Item -LiteralPath $PSScriptRoot).Parent.FullName
$resources = Join-Path $root 'packaging/windows'
$output = [IO.Directory]::CreateDirectory($ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)).FullName
$name = "ztermy-$PackageVersion-windows-x64.msi"
$package = Join-Path $output $name
if ([IO.File]::Exists($package)) { throw "Package already exists: $package. Use -OutputDirectory for a separate rebuild." }
$wix = (Get-Command $Wixl -CommandType Application).Source
$about = (Get-Command $CargoAbout -CommandType Application).Source
if ($ConPtyPackage) { $ConPtyPackage = (Resolve-Path -LiteralPath $ConPtyPackage).ProviderPath }
if ((& $wix --version) -ne '0.106' -or (& $about --version) -ne 'cargo-about 0.9.3') {
    throw 'Packaging requires wixl 0.106 and cargo-about 0.9.3.'
}
$stage = [IO.Directory]::CreateDirectory((Join-Path $output ("ztermy-msi-" + [guid]::NewGuid()))).FullName
Push-Location $root
try {
    & cargo build --locked --release --features bundled-conpty --target $target
    if ($LASTEXITCODE) { throw 'Release build failed.' }
    $json = & cargo metadata --locked --format-version 1 --filter-platform $target
    if ($LASTEXITCODE) { throw 'Cannot resolve the locked package metadata.' }
    $metadata = $json | ConvertFrom-Json
    $executable = Join-Path $metadata.target_directory "$target/release/ztermy.exe"

    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
    $installation = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -format json -utf8 | ConvertFrom-Json
    $vs = $installation.installationPath
    $distribution = if ($installation.catalog.productLineVersion -eq '18') {
        'https://learn.microsoft.com/visualstudio/releases/2026/redistribution'
    } else { 'https://learn.microsoft.com/cpp/windows/redistributing-visual-cpp-files' }
    $redist = (Get-Content -LiteralPath (Join-Path $vs 'VC/Auxiliary/Build/Microsoft.VCRedistVersion.default.txt') -Raw).Trim()
    $runtime = Get-Item -Path (Join-Path $vs "VC/Redist/MSVC/$redist/x64/Microsoft.VC*.CRT/vcruntime140.dll")
    Copy-Item -LiteralPath $runtime.FullName -Destination $stage
    Copy-Item -LiteralPath $executable -Destination (Join-Path $stage 'ztermy.exe')
    Copy-Item -LiteralPath (Join-Path $resources 'ztermy.wxs') -Destination $stage
    $conptyVersion = '1.25.261109001'
    $packageId = 'microsoft.windows.console.conpty'
    if (!$ConPtyPackage) {
        $ConPtyPackage = Join-Path $stage 'conpty.nupkg'
        Invoke-WebRequest -Uri "https://api.nuget.org/v3-flatcontainer/$packageId/$conptyVersion/$packageId.$conptyVersion.nupkg" -OutFile $ConPtyPackage
    }
    if ((Get-FileHash -LiteralPath $ConPtyPackage).Hash -ne '3D77F535DF848E44225C2A8912AC844FECB23F3057732B639F3034B587496F09') {
        throw "Unexpected SHA-256 for Microsoft.Windows.Console.ConPTY $conptyVersion."
    }
    $zip = [IO.Compression.ZipFile]::OpenRead($ConPtyPackage)
    try {
        foreach ($entry in 'runtimes/win-x64/native/conpty.dll', 'build/native/runtimes/x64/OpenConsole.exe') {
            $destination = Join-Path $stage ([IO.Path]::GetFileName($entry))
            [IO.Compression.ZipFileExtensions]::ExtractToFile($zip.GetEntry($entry), $destination)
        }
    } finally { $zip.Dispose() }
    $sysroot = & rustc --print sysroot
    Copy-Item -LiteralPath (Join-Path $sysroot 'share/doc/rust/COPYRIGHT-library.html') -Destination (Join-Path $stage 'RUST-STDLIB-NOTICES.html')

    $notices = Join-Path $stage 'THIRD-PARTY-NOTICES.txt'
    & $about generate --frozen --fail --config "$resources/about.toml" --output-file $notices "$resources/notices.hbs"
    if ($LASTEXITCODE) { throw 'Third-party notice generation failed.' }
    $assets = $metadata.packages | Where-Object name -eq 'gpui-kit-assets'
    $lucide = Join-Path (Split-Path -LiteralPath $assets.manifest_path) 'LICENSE-LUCIDE'
    $crypto = $metadata.packages | Where-Object name -eq 'aws-lc-sys'
    $cryptoNotices = Join-Path (Split-Path -LiteralPath $crypto.manifest_path) 'LICENSE'
    Add-Content -LiteralPath $notices -Value @(
        "AWS-LC native code ($($crypto.version))", (Get-Content -LiteralPath $cryptoNotices -Raw),
        'Lucide icons', (Get-Content -LiteralPath $lucide -Raw),
        "Microsoft.Windows.Console.ConPTY $conptyVersion", (Get-Content -LiteralPath (Join-Path $resources 'conpty/LICENSE') -Raw),
        (Get-Content -LiteralPath (Join-Path $resources 'conpty/NOTICE.md') -Raw),
        "Microsoft Visual C++ Runtime $($runtime.VersionInfo.FileVersion)", $runtime.VersionInfo.LegalCopyright,
        $distribution
    ) -Encoding utf8

    $file = (Get-Item -LiteralPath $executable).VersionInfo
    $fileVersion = $file.FileMajorPart, $file.FileMinorPart, $file.FileBuildPart, $file.FilePrivatePart -join '.'
    Set-Location -LiteralPath $stage
    $conptyFile = (Get-Item -LiteralPath (Join-Path $stage 'conpty.dll')).VersionInfo
    $conptyFileVersion = $conptyFile.FileMajorPart, $conptyFile.FileMinorPart, $conptyFile.FileBuildPart, $conptyFile.FilePrivatePart -join '.'
    & $wix -a x64 -D "PackageVersion=$PackageVersion" -D "FileVersion=$fileVersion" -D "RuntimeVersion=$($runtime.VersionInfo.FileVersion)" -D "ConPtyVersion=$conptyFileVersion" -o $name ztermy.wxs
    if ($LASTEXITCODE) { throw 'MSI compilation failed.' }
    [IO.File]::Move((Join-Path $stage $name), $package)
    Get-FileHash -LiteralPath $package
} finally {
    Pop-Location
    $created = (Get-Item -LiteralPath $stage)
    if ($created.Parent.FullName -eq $output -and $created.Name.StartsWith('ztermy-msi-')) {
        Remove-Item -LiteralPath $created.FullName -Recurse -Force
    }
}
