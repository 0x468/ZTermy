#Requires -Version 5.1
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [switch]$Measure,
    [switch]$CompareSaved
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')

function Write-SampleConnections([int]$Count) {
    $entries = @(0..($Count - 1) | ForEach-Object {
        @{ endpoint = @{ host = ('node{0:D4}.example.invalid' -f $_); port = 22; user = 'ops' }; auth = @{ method = 'password' } }
    })
    [IO.File]::WriteAllText($catalog, (@{ version = 1; connections = $entries } | ConvertTo-Json -Depth 5))
}

function Test-ScrolledConnection {
    . (Join-Path $PSScriptRoot 'terminal-input.ps1')
    $handle = [IntPtr]$window.Current.NativeWindowHandle
    $first = Wait-For { Find-Button 'ops@node0000.example.invalid' } 'first saved row'
    $rect = $first.Current.BoundingRectangle
    $x = [int]($rect.Left + $rect.Width / 2)
    $y = [int]($rect.Top + $rect.Height / 2)
    $title = 'ops@node0029.example.invalid'
    [TerminalWindowInput]::Pointer($handle, 0x0200, $x, $y, 0)
    $null = Wait-For { [TerminalWindowInput]::Pointer($handle, 0x020A, $x, $y, (-360 -shl 16)); Find-Button $title } 'last saved row after scrolling'
    Invoke-Button $title
    $null = Wait-For { Find-Button '返回' } 'saved password prompt'
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { $row = Find-Button $title; $row -and $row.Current.HasKeyboardFocus } 'focus on original row after Escape'
    [TerminalWindowInput]::PressKeys($handle, 13)
    $null = Wait-For { Find-Button '返回' } 'same saved row opened on Enter'
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { $row = Find-Button $title; $row -and $row.Current.HasKeyboardFocus } 'saved list ready for keyboard navigation'
    foreach ($step in @(@([ConsoleKey]::Home, 0), @([ConsoleKey]::DownArrow, 1), @([ConsoleKey]::End, 29), @([ConsoleKey]::UpArrow, 28))) {
        [TerminalWindowInput]::PressKeys($handle, $step[0])
        $name = 'ops@node{0:D4}.example.invalid' -f $step[1]
        $null = Wait-For { $row = Find-Button $name; $row -and $row.Current.HasKeyboardFocus } "keyboard navigation to $name"
    }
    $before = $window.Current.BoundingRectangle
    [TerminalWindowInput]::Resize($handle, $before.Width, 420)
    $null = Wait-For {
        $row = Find-Button $name
        if ($window.Current.BoundingRectangle.Height -lt $before.Height -and $row -and $row.Current.HasKeyboardFocus) {
            $bounds = $row.Current.BoundingRectangle
            [TerminalWindowInput]::Contains($handle, $bounds.X, $bounds.Y, $bounds.Width, $bounds.Height)
        }
    } 'focused account fully visible after shrinking'
    [TerminalWindowInput]::PressKeys($handle, 13)
    $null = Wait-For { (Find-Button '返回') -and $window.FindFirst($tree::Descendants, (Named $name)) } 'open the same row after shrinking'
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { (Find-Button $name).Current.HasKeyboardFocus } 'return to the selected row'
}

$stage = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString('N')))).FullName
$testExe = Join-Path $stage 'ztermy.exe'
$catalog = Join-Path $stage 'connections.json'
try {
    if ($CompareSaved) {
        $runExe = (Resolve-Path -LiteralPath $Executable).ProviderPath
        Write-SampleConnections 1000
        $modes = for ($pair = 0; $pair -lt 5; $pair++) {
            if ($pair % 2 -eq 0) { 'empty', 'populated' } else { 'populated', 'empty' }
        }
    } else {
        Copy-Item -LiteralPath $Executable -Destination $testExe
        $runExe = $testExe
        $modes = if ($Measure) { @('sample') * 5 } else { 'workspace', 'system-close', 'saved-rows' }
    }
    foreach ($mode in $modes) {
        if ($mode -eq 'saved-rows') { Write-SampleConnections 30 }
        $start = [Diagnostics.ProcessStartInfo]::new($runExe)
        $start.UseShellExecute = $false
        $dataDirectory = if ($mode -eq 'empty') { Join-Path $stage 'empty' } else { $stage }
        $start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $dataDirectory
        $start.WorkingDirectory = $stage
        $start.CreateNoWindow = $true
        $launch = [Diagnostics.Stopwatch]::StartNew()
        $process = [Diagnostics.Process]::Start($start)
        try {
            $window = Wait-ForSshWindow
            if ($Measure -or $CompareSaved) {
                $readyMs = $launch.Elapsed.TotalMilliseconds
                if ($mode -eq 'populated') {
                    $null = Wait-For { $row = Find-Button 'ops@node0000.example.invalid'; $row -and $row.Current.IsEnabled } 'first saved connection ready'
                    $savedMs = $launch.Elapsed.TotalMilliseconds
                    $role = [System.Windows.Automation.PropertyCondition]::new($element::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
                    $rendered = @($window.FindAll($tree::Descendants, $role) | Where-Object { $_.Current.Name.StartsWith('ops@node') }).Count
                }
                $metrics = Measure-IdleProcess $process
                $metrics['ready_ms'] = [math]::Round($readyMs, 1)
                if ($CompareSaved) { $metrics['catalog'] = $mode }
                if ($mode -eq 'populated') {
                    $metrics['saved_ready_ms'] = [math]::Round($savedMs, 1)
                    $metrics['saved_rows_in_tree'] = $rendered
                }
                $metrics | ConvertTo-Json -Compress
            }
            if ($mode -eq 'workspace') {
                $null = Wait-For {
                    $field = Find-Control '主机' ([System.Windows.Automation.ControlType]::Edit)
                    $field -and $field.Current.HasKeyboardFocus
                } 'host input focused on first launch'
                Invoke-Button '连接'
                $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '请输入主机地址')) } 'validation message'
                Invoke-Button '新建标签页'
                $null = Wait-For { -not $window.FindFirst($tree::Descendants, (Named '请输入主机地址')) } 'new tab'
                Invoke-Button '关闭标签页'
                $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '请输入主机地址')) } 'original tab'
                Invoke-Button '关闭标签页'
                $null = Wait-For {
                    (Find-Button '连接') -and !$window.FindFirst($tree::Descendants, (Named '请输入主机地址'))
                } 'last tab returned to a clean home'
                if (!$process.CloseMainWindow()) { throw 'Unable to close the home window' }
            } else {
                if ($mode -eq 'saved-rows') { Test-ScrolledConnection }
                $process.Refresh()
                if (-not $process.CloseMainWindow()) { throw 'Windows rejected the close request' }
            }
            if (-not $process.WaitForExit(5000)) { throw "Application did not exit after $mode" }
            if ($process.ExitCode -ne 0) { throw "Application exited with code $($process.ExitCode)" }
            if (-not ($Measure -or $CompareSaved)) { Write-Output "PASS $mode (exit 0)" }
        } finally {
            if (-not $process.HasExited) { $process.Kill(); $process.WaitForExit() }
            $process.Dispose()
            Remove-TestWindowState $dataDirectory -RemoveDirectory:($mode -eq 'empty')
        }
    }
} finally {
    [IO.File]::Delete($testExe)
    [IO.File]::Delete($catalog)
    [IO.Directory]::Delete($stage)
}
