#Requires -Version 5.1
$ErrorActionPreference = 'Stop'
$inputs = 'C:\ztermy-input'
$results = 'C:\ztermy-result'
$program = Join-Path $env:LOCALAPPDATA 'Programs\ztermy'
$exe = Join-Path $program 'ztermy.exe'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'ztermy.lnk'
$hostsDirectory = Join-Path $env:LOCALAPPDATA 'ztermy\hosts'
$pin = Join-Path $hostsDirectory ('ab' * 32)
$catalog = Join-Path $env:LOCALAPPDATA 'ztermy\connections.json'
$installed = New-Object -ComObject WindowsInstaller.Installer
$report = [ordered]@{ steps = [ordered]@{} }

function Read-MsiProperty([string]$Path, [string]$Name) {
    $db = $installed.OpenDatabase($Path, 0)
    $view = $db.OpenView("SELECT Value FROM Property WHERE Property = '$Name'")
    $null = $view.Execute()
    $value = $view.Fetch().StringData(1)
    $null = $view.Close()
    $value
}

function Invoke-Installer([string]$Step, [string]$Action, [string]$Product, [int]$Expected = 0) {
    $log = Join-Path $env:TEMP "$Step.log"
    $args = "$Action `"$Product`" /qn /norestart /l*v `"$log`""
    $proc = [Diagnostics.Process]::Start('msiexec.exe', $args)
    $proc.WaitForExit()
    Copy-Item -LiteralPath $log -Destination $results
    $report.steps[$Step] = $proc.ExitCode
    if ($proc.ExitCode -ne $Expected) { throw "$Step returned $($proc.ExitCode), expected $Expected (see $Step.log)" }
}

function Confirm-Installation([string]$Code, [string]$ExpectedHash) {
    if ($installed.ProductState($Code) -ne 5) { throw "Missing Windows Installer registration for $Code" }
    $perUser = @($installed.ProductsEx($Code, '', 2) | ForEach-Object { $_.InstallProperty('ProductName') })
    if ($perUser -notcontains 'ztermy') { throw 'The product is not registered for the current user' }
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
    if ($link.TargetPath -ne $exe) { throw "Unexpected Start menu target: $($link.TargetPath)" }
    if ((Get-FileHash -LiteralPath $exe).Hash -ne $ExpectedHash) { throw 'Installed executable hash changed' }
    Confirm-UserData
}

function Confirm-UserData {
    if ((Get-FileHash -LiteralPath $pin).Hash -ne $pinHash) { throw 'Saved host fingerprint changed' }
    if ((Get-FileHash -LiteralPath $catalog).Hash -ne $catalogHash) { throw 'Saved connections changed' }
}

function Read-MsiConsoleVersion([string]$Path) {
    $db = $installed.OpenDatabase($Path, 0)
    $view = $db.OpenView('SELECT `Version` FROM `File` WHERE `File` = ''ConPty''')
    $null = $view.Execute()
    $record = $view.Fetch()
    if ($record) { $record.StringData(1) }
    $null = $view.Close()
}

function Start-InstalledTerminal([switch]$RunShell, [string]$ConsoleVersion, [switch]$Appearance, [switch]$Reader) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $start = [Diagnostics.ProcessStartInfo]::new($shortcut)
    $start.UseShellExecute = $true
    $start.WindowStyle = 'Normal'
    $process = [Diagnostics.Process]::Start($start)
    try {
        $window = Wait-For {
            $process.Refresh()
            if ($process.MainWindowTitle -eq 'ztermy') {
                $element::FromHandle($process.MainWindowHandle)
            }
        } 'the installed terminal window'
        $connect = Button-Condition '连接'
        $null = Wait-For { $window.FindFirst($tree::Descendants, $connect) } 'the SSH form'
        $ready = [math]::Round($clock.Elapsed.TotalMilliseconds, 1)
        $process.Refresh()
        $runtime = $process.Modules | Where-Object ModuleName -eq 'vcruntime140.dll'
        if ($runtime.FileName -ne (Join-Path $program 'vcruntime140.dll')) { throw 'Terminal did not load its packaged VC runtime' }
        if ($RunShell) {
            $handle = [IntPtr]$window.Current.NativeWindowHandle
            Select-Shell '命令提示符'
            $null = Wait-Text '>\s*$'
            Send-Line 'echo LOCAL-%PROCESSOR_ARCHITECTURE%'
            $null = Wait-Text '(?m)^LOCAL-AMD64\s*$'
            if ($Appearance) { $report.appearance = Test-InstalledAppearance }
            if ($Reader) {
                $report.announcements = Test-ReaderFind
                $report.menu = Test-ReaderProfiles
            }
            if ($ConsoleVersion) {
                $process.Refresh()
                $dll = $process.Modules | Where-Object ModuleName -eq 'conpty.dll'
                if ($dll.FileName -ne (Join-Path $program 'conpty.dll')) { throw 'Local shell did not load the installed ConPTY DLL' }
                $console = Get-Process -Name OpenConsole -ErrorAction SilentlyContinue | Where-Object Path -eq (Join-Path $program 'OpenConsole.exe')
                if (!$console) { throw 'Local shell did not start the installed console host' }
                foreach ($version in $dll.FileVersionInfo, $console.MainModule.FileVersionInfo) {
                    $numeric = $version.FileMajorPart, $version.FileMinorPart, $version.FileBuildPart, $version.FilePrivatePart -join '.'
                    if ($numeric -ne $ConsoleVersion) { throw "Unexpected running ConPTY version: $numeric" }
                }
                $report.console_version = $dll.FileVersionInfo.ProductVersion
            }
        }
        if (!$process.CloseMainWindow()) { throw 'Installed terminal rejected the Windows close request' }
        if (!$process.WaitForExit(5000)) { throw 'Installed terminal stayed open after the close request' }
        if ($process.ExitCode -ne 0) { throw "Installed terminal exited with code '$($process.ExitCode)'" }
        $ready
    } finally {
        if (!$process.HasExited) { $process.Kill(); $process.WaitForExit() }
        $process.Dispose()
    }
}

try {
    if ($env:USERNAME -ne 'WDAGUtilityAccount') { throw 'This verification requires a disposable Windows Sandbox.' }
    . (Join-Path $inputs 'ui-automation.ps1')
    . (Join-Path $inputs 'terminal-input.ps1')
    $env:ZTERMY_TEST_ISOLATED_SHELLS = '1'
    $os = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
    $report.os = "$($os.CurrentBuild).$($os.UBR)"
    $report.system_vcruntime = Test-Path "$env:SystemRoot\System32\vcruntime140.dll"
    $previous = Join-Path $env:TEMP 'previous.msi'
    $candidate = Join-Path $env:TEMP 'candidate.msi'
    Copy-Item -LiteralPath (Join-Path $inputs 'previous.msi') -Destination $previous
    Copy-Item -LiteralPath (Join-Path $inputs 'candidate.msi') -Destination $candidate
    $old = Read-MsiProperty $previous 'ProductCode'
    $new = Read-MsiProperty $candidate 'ProductCode'
    $report.previous_package = (Get-FileHash -LiteralPath $previous).Hash
    $report.candidate_package = (Get-FileHash -LiteralPath $candidate).Hash
    $report.previous_version = Read-MsiProperty $previous 'ProductVersion'
    $report.candidate_version = Read-MsiProperty $candidate 'ProductVersion'
    if ([version]$report.previous_version -ge [version]$report.candidate_version) { throw 'Expected two consecutive product generations' }

    Invoke-Installer 'install' '/i' $previous
    $report.previous_exe = (Get-FileHash -LiteralPath $exe).Hash
    $report.first_window_ms = Start-InstalledTerminal
    $null = [IO.Directory]::CreateDirectory($hostsDirectory)
    [IO.File]::WriteAllText($pin, "SHA256:47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU`n")
    $pinHash = (Get-FileHash -LiteralPath $pin).Hash
    [IO.File]::WriteAllText($catalog, '{"version":1,"connections":[{"endpoint":{"host":"saved.example.invalid","port":2222,"user":"ops"},"auth":{"method":"password"}}]}')
    $catalogHash = (Get-FileHash -LiteralPath $catalog).Hash
    Confirm-Installation $old $report.previous_exe

    $damaged = Join-Path $env:TEMP 'damaged.msi'
    Copy-Item -LiteralPath (Join-Path $inputs 'damaged.msi') -Destination $damaged
    Invoke-Installer 'damaged-upgrade' '/i' $damaged 1603
    $log = Join-Path $results 'damaged-upgrade.log'
    if (!(Select-String -LiteralPath $log -SimpleMatch 'FileRemove(,FileName=ztermy.exe,' -Quiet)) {
        throw 'The upgrade failed before removing the old executable'
    }
    Confirm-Installation $old $report.previous_exe
    if ($installed.ProductState($new) -eq 5) { throw 'Failed package is registered' }
    $report.restored_window_ms = Start-InstalledTerminal

    Invoke-Installer 'upgrade' '/i' $candidate
    $report.candidate_exe = (Get-FileHash -LiteralPath $exe).Hash
    if ($installed.ProductState($old) -eq 5) { throw 'Upgrade left the old product registered' }
    Confirm-Installation $new $report.candidate_exe
    $appearance = Test-Path -LiteralPath (Join-Path $inputs 'appearance.ps1')
    $reader = Test-Path -LiteralPath (Join-Path $inputs 'reader.ps1')
    if ($appearance -or $reader) { . (Join-Path $inputs 'terminal-find.ps1') }
    if ($appearance) {
        . (Join-Path $inputs 'appearance.ps1')
        Set-GuestAppearance $false
    }
    if ($reader) {
        . (Join-Path $inputs 'reader.ps1')
        $report.reader_version = Start-GuestReader
    }
    $report.upgraded_window_ms = Start-InstalledTerminal -RunShell -Appearance:$appearance -Reader:$reader -ConsoleVersion (Read-MsiConsoleVersion $candidate)
    if ($reader) { Start-Process -FilePath $readerExe -ArgumentList '--quit' -Wait }
    $report.product_version = (Get-Item -LiteralPath $exe).VersionInfo.ProductVersion
    $report.runtime_version = (Get-Item -LiteralPath (Join-Path $program 'vcruntime140.dll')).VersionInfo.FileVersion
    $report.notices_bytes = (Get-Item -LiteralPath (Join-Path $program 'THIRD-PARTY-NOTICES.txt')).Length
    $report.stdlib_notices_bytes = (Get-Item -LiteralPath (Join-Path $program 'RUST-STDLIB-NOTICES.html')).Length

    Invoke-Installer 'downgrade' '/i' $previous 1603
    Confirm-Installation $new $report.candidate_exe
    Invoke-Installer 'uninstall' '/x' $new
    if ((Test-Path $program) -or (Test-Path $shortcut) -or $installed.ProductState($new) -eq 5) { throw 'Uninstall left an installation entry or payload' }
    Confirm-UserData
    Invoke-Installer 'restore-archive' '/i' $previous
    Confirm-Installation $old $report.previous_exe
    $report.archive_window_ms = Start-InstalledTerminal
    Invoke-Installer 'remove-archive' '/x' $old
    Confirm-UserData
    $report.passed = $true
} catch {
    $report.passed = $false
    $report.error = "$($_.Exception.Message) (line $($_.InvocationInfo.ScriptLineNumber))"
}
$temporary = Join-Path $results 'result.tmp'
$report | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $temporary -Encoding utf8
[IO.File]::Move($temporary, (Join-Path $results 'result.json'))
