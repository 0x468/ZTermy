[CmdletBinding()]
param(
    [Parameter(Mandatory)][string] $QtBin,
    [string] $BuildTree = 'build/msvc-dynamic-debug'
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$build = (Resolve-Path -LiteralPath (Join-Path $repo $BuildTree)).Path
$tests = Join-Path $repo 'tests/qml'
$runner = Join-Path $QtBin 'qmltestrunner.exe'
$scratch = New-Item -ItemType Directory -Path (Join-Path $build ('sftp-qml-test-' + [guid]::NewGuid().ToString('N')))
Copy-Item -LiteralPath (Join-Path $build 'Ztermy') -Destination $scratch.FullName -Recurse
$module = Join-Path $scratch.FullName 'Ztermy'
$qmldir = Join-Path $module 'qmldir'

# An external Quick Test process does not have the app's embedded QML resources
# or native divider observer. Use the built module's filesystem copies instead.
Copy-Item -LiteralPath (Join-Path $module 'src/ui/qml/LocalFilesPane.qml') -Destination $module
Copy-Item -LiteralPath (Join-Path $tests 'FixtureSplitHandleObserver.qml') -Destination $module
Copy-Item -LiteralPath (Join-Path $tests 'FixtureSftpFileClipboard.qml') -Destination $module
Copy-Item -LiteralPath (Join-Path $tests 'FixtureSftpInternalClipboard.qml') -Destination $module
$manifest = Get-Content -LiteralPath $qmldir | Where-Object { $_ -notmatch '^prefer ' }
$manifest = $manifest -replace '^LocalFilesPane 1\.0 src/ui/qml/LocalFilesPane\.qml$', 'LocalFilesPane 1.0 LocalFilesPane.qml'
Set-Content -LiteralPath $qmldir -Value ($manifest + 'SplitHandleObserver 1.0 FixtureSplitHandleObserver.qml' + 'SftpFileClipboard 1.0 FixtureSftpFileClipboard.qml' + 'singleton SftpInternalClipboard 1.0 FixtureSftpInternalClipboard.qml') -Encoding utf8

$oldPlatform = $env:QT_QPA_PLATFORM
$oldBackend = $env:QT_QUICK_BACKEND
try {
    $env:QT_QPA_PLATFORM = 'offscreen'
    $env:QT_QUICK_BACKEND = 'software'
    $log = Join-Path $scratch.FullName 'qml-test.log'
    $process = Start-Process -FilePath $runner -ArgumentList "-import `"$($scratch.FullName)`" -input `"$tests`" -o `"$log,txt`"" -WindowStyle Hidden -PassThru -Wait
    Get-Content -LiteralPath $log
    exit $process.ExitCode
}
finally {
    $env:QT_QPA_PLATFORM = $oldPlatform
    $env:QT_QUICK_BACKEND = $oldBackend
}
