#Requires -Version 5.1
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [switch]$Measure,
    [uint32]$ResourceCycles
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')

Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;

public static class LocalWindowInput {
    [DllImport("user32.dll", SetLastError=true)]
    static extern bool PostMessageW(IntPtr hwnd, uint message, IntPtr key, IntPtr data);
    [DllImport("user32.dll", SetLastError=true)]
    static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int w, int h, uint flags);

    static void Post(IntPtr hwnd, uint message, int key, int data) {
        if (!PostMessageW(hwnd, message, (IntPtr)key, (IntPtr)data))
            throw new Win32Exception();
    }
    public static void Text(IntPtr hwnd, string text) {
        foreach (char unit in text) Post(hwnd, 0x0102, unit, 1);
    }
    public static void Enter(IntPtr hwnd) {
        Key(hwnd, 13, 0x1C);
    }
    public static void Key(IntPtr hwnd, int key, int scan) {
        int data = (scan << 16) | 1;
        Post(hwnd, 0x0100, key, data);
        Post(hwnd, 0x0101, key, data | unchecked((int)0xC0000000));
    }
    public static void Resize(IntPtr hwnd, int width, int height) {
        if (!SetWindowPos(hwnd, IntPtr.Zero, 0, 0, width, height, 0x0016))
            throw new Win32Exception();
    }
}
'@

function Read-Terminal {
    $document = $window.FindFirst($tree::Descendants, (Named '终端'))
    if ($document) {
        $document.GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty)
    }
}

function Wait-Text([string]$Pattern) {
    Wait-For {
        $match = [regex]::Match([string](Read-Terminal), $Pattern)
        if ($match.Success) { $match }
    } "terminal output matching $Pattern"
}

function Send-Line([string]$Text) {
    [LocalWindowInput]::Text($handle, $Text)
    [LocalWindowInput]::Enter($handle)
}

function Find-Tab([string]$Name) {
    $type = [System.Windows.Automation.PropertyCondition]::new($element::ControlTypeProperty, [System.Windows.Automation.ControlType]::TabItem)
    $window.FindFirst($tree::Descendants, [System.Windows.Automation.AndCondition]::new($type, (Named $Name)))
}

function Wait-Tab([string]$Name) {
    $null = Wait-For {
        $tab = Find-Tab $Name
        $tab -and $tab.GetCurrentPropertyValue([System.Windows.Automation.SelectionItemPattern]::IsSelectedProperty)
    } "selected $Name tab"
}

function Switch-Tab([string]$Name) {
    (Find-Tab $Name).GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).Select()
    Wait-Tab $Name
}

function Select-Shell([string]$Name) {
    Invoke-Button '选择终端类型'
    $type = [System.Windows.Automation.PropertyCondition]::new($element::ControlTypeProperty, [System.Windows.Automation.ControlType]::MenuItem)
    $null = Wait-For { $window.FindFirst($tree::Descendants, [System.Windows.Automation.AndCondition]::new($type, (Named $Name))) } "menu item $Name"
    [LocalWindowInput]::Key($handle, 0x28, 0x50)
    if ($Name -eq '命令提示符') { [LocalWindowInput]::Key($handle, 0x28, 0x50) }
    [LocalWindowInput]::Enter($handle)
    Wait-Tab $Name
}

function Wait-MeasuredText([Diagnostics.Stopwatch]$Clock, [string]$Pattern) {
    do {
        if ((Read-Terminal) -match $Pattern) { return [math]::Round($Clock.Elapsed.TotalMilliseconds, 2) }
        if ($Clock.Elapsed.TotalSeconds -gt 5) { throw "Missing measured result $Pattern" }
        [Threading.Thread]::Sleep(2)
    } while ($true)
}

function Get-SampleStats([string]$Scenario, [string]$Action, [double[]]$Samples) {
    $ordered = @($samples | Sort-Object)
    [pscustomobject]@{
        scenario = $Scenario
        action = $Action
        samples_ms = $samples
        p50_ms = [math]::Round(($ordered[19] + $ordered[20]) / 2, 2)
        p95_ms = $ordered[37]
    }
}

function Measure-Echo([string]$Scenario, [string]$Prefix) {
    $typed = [Collections.Generic.List[double]]::new()
    $submitted = [Collections.Generic.List[double]]::new()
    foreach ($index in 1..50) {
        $sequence = "$Prefix-" + $index.ToString('D2')
        $marker = "$sequence-42"
        $command = "'$sequence-{0}' -f 42"
        $pending = $command.Substring(0, $command.Length - 1)
        [LocalWindowInput]::Text($handle, $pending)
        $null = Wait-For {
            $screen = [string](Read-Terminal)
            $screen.Contains($pending) -and -not $screen.Contains($command)
        } "prepared command $sequence"
        $keyPattern = [regex]::Escape($command)
        $resultPattern = "(?m)^$marker\s*$"
        $key = $command.Substring($command.Length - 1)
        $clock = [Diagnostics.Stopwatch]::StartNew()
        [LocalWindowInput]::Text($handle, $key)
        $character = Wait-MeasuredText $clock $keyPattern
        $clock.Restart()
        [LocalWindowInput]::Enter($handle)
        $result = Wait-MeasuredText $clock $resultPattern
        if ($index -gt 10) {
            $typed.Add($character)
            $submitted.Add($result)
        }
    }
    Get-SampleStats $Scenario 'character' $typed.ToArray()
    Get-SampleStats $Scenario 'command' $submitted.ToArray()
}

function Measure-Window {
    $results = @(Measure-Echo 'idle' 'ZIDLE')
    Select-Shell '命令提示符'
    $null = Wait-Text '>\s*$'
    Send-Line 'for /L %n in (1,1,1000000) do @echo LOAD-%n'
    $first = Wait-Text '(?m)^LOAD-(\d+)\s*$'
    Switch-Tab 'PowerShell'
    $results += @(Measure-Echo 'other_tab_writing' 'ZBUSY')
    Switch-Tab '命令提示符'
    $last = Wait-Text '(?m)^LOAD-(\d+)\s*$'
    if ([int]$last.Groups[1].Value -le [int]$first.Groups[1].Value -or (Read-Terminal) -match '>\s*$') {
        throw 'The other tab did not sustain output throughout sampling'
    }
    Write-Output "Concurrent output advanced from $($first.Value.Trim()) to $($last.Value.Trim())"
    Invoke-Button '关闭标签页'
    Wait-Tab 'PowerShell'
    foreach ($result in $results) { $result | ConvertTo-Json -Compress }
    if ($results | Where-Object { $_.p95_ms -gt 50 }) { throw 'Input P95 exceeded the 50 ms budget on this machine' }
}

function Measure-ClosedTabs {
    for ($iteration = 1; $iteration -le $ResourceCycles + 5; $iteration++) {
        Select-Shell 'PowerShell'
        $null = Wait-Text '>\s*$'
        Send-Line ("[Console]::Write(('x' * 64 + [Environment]::NewLine) * 512); 'CYCLE-$iteration-{0}' -f " + '$PID')
        $result = Wait-Text "(?m)^CYCLE-$iteration-(\d+)\s*$"
        $shell = [Diagnostics.Process]::GetProcessById([int]$result.Groups[1].Value)
        try {
            $null = $shell.Handle
            Invoke-Button '关闭标签页'
            if (-not $shell.WaitForExit(5000)) { throw "Shell from cycle $iteration did not exit" }
        } finally {
            $shell.Dispose()
        }
        $null = Wait-For { Find-Button '连接' } 'original connection form'
        $cycles = $iteration - 5
        if ($cycles -ge 0 -and (($cycles % 10) -eq 0 -or $cycles -eq $ResourceCycles)) {
            $metrics = Measure-IdleProcess $process
            $metrics['closed_tabs'] = $cycles
            $metrics | ConvertTo-Json -Compress
        }
    }
}

$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Executable).Path)
$start.UseShellExecute = $false
$start.EnvironmentVariables['ZTERMY_TEST_ISOLATED_SHELLS'] = '1'
$start.EnvironmentVariables['PROMPT'] = '$P$G'
$process = [Diagnostics.Process]::Start($start)
$children = @()
try {
    $window = Wait-ForSshWindow
    $handle = [IntPtr]$window.Current.NativeWindowHandle
    Select-Shell 'PowerShell'
    $null = Wait-Text '>\s*$'
    Send-Line "'SIZE-{0}x{1}' -f [Console]::WindowWidth,[Console]::WindowHeight"
    $initial = Wait-Text '(?m)^SIZE-(\d+)x(\d+)\s*$'
    $rect = $window.Current.BoundingRectangle
    [LocalWindowInput]::Resize($handle, [int]($rect.Width - 180), [int]($rect.Height - 110))
    $null = Wait-For { $window.Current.BoundingRectangle.Width -lt ($rect.Width - 100) } 'resized application window'
    Send-Line "'RESIZED-{0}x{1}' -f [Console]::WindowWidth,[Console]::WindowHeight"
    $resized = Wait-Text '(?m)^RESIZED-(\d+)x(\d+)\s*$'
    if ([int]$resized.Groups[1].Value -ge [int]$initial.Groups[1].Value -or
        [int]$resized.Groups[2].Value -ge [int]$initial.Groups[2].Value) { throw 'Native PTY dimensions did not follow the window' }

    if ($Measure) { Measure-Window }
    Send-Line '$p = Start-Process (Get-Process -Id $PID).Path -ArgumentList "-NoProfile -NonInteractive -Command Start-Sleep 90" -NoNewWindow -PassThru; "TREE-{0}-{1}" -f $PID,$p.Id'
    $ids = Wait-Text '(?m)^TREE-(\d+)-(\d+)\s*$'
    foreach ($group in $ids.Groups[1..2]) {
        $children += [Diagnostics.Process]::GetProcessById([int]$group.Value)
    }

    Select-Shell '命令提示符'
    $null = Wait-Text '>\s*$'
    Send-Line 'echo CMD-%PROCESSOR_ARCHITECTURE%&exit /b 29'
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named 'Shell 已退出 · 29')) } 'true cmd.exe exit code'
    $null = Wait-Text '(?m)^CMD-AMD64\s*$'
    Invoke-Button '重新打开'
    $null = Wait-For {
        $screen = Read-Terminal
        $screen -match '>\s*$' -and $screen -notmatch 'CMD-AMD64'
    } 'fresh command prompt'
    Send-Line 'echo AGAIN-%PROCESSOR_ARCHITECTURE%'
    $null = Wait-Text '(?m)^AGAIN-AMD64\s*$'
    Invoke-Button '关闭标签页'
    $null = Wait-Text '(?m)^TREE-\d+-\d+\s*$'
    Send-Line "'RETURN-{0}' -f (6*7)"
    $null = Wait-Text '(?m)^RETURN-42\s*$'
    Invoke-Button '关闭标签页'
    foreach ($child in $children) {
        if (-not $child.WaitForExit(5000)) { throw "Closing the tab left its process $($child.Id) running" }
    }
    $null = Wait-For { Find-Button '连接' } 'original SSH form'
    if ($ResourceCycles) { Measure-ClosedTabs }
    $process.Refresh()
    if (-not $process.CloseMainWindow() -or -not $process.WaitForExit(5000) -or $process.ExitCode -ne 0) {
        throw 'Application did not close normally'
    }
    Write-Output "PASS local PowerShell, cmd.exe, resize $($initial.Value.Trim()) -> $($resized.Value.Trim()), exit 29, restart, process tree cleanup"
} finally {
    if (-not $process.HasExited) { $process.Kill(); $process.WaitForExit() }
    foreach ($child in $children) {
        if (-not $child.HasExited) { $child.Kill(); $child.WaitForExit() }
        $child.Dispose()
    }
    $process.Dispose()
}

# Simulate a broken PowerShell installation on this instance's PATH.
$fixture = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ('ztermy-shell-' + [guid]::NewGuid().ToString('N')))).FullName
$brokenShell = Join-Path $fixture 'pwsh.exe'
[IO.File]::WriteAllText($brokenShell, 'Plain text test fixture.')
$start.EnvironmentVariables['PATH'] = $fixture + ';' + [Environment]::SystemDirectory
$process = [Diagnostics.Process]::Start($start)
$restored = $null
try {
    $reference = [Diagnostics.ProcessStartInfo]::new($brokenShell)
    $reference.UseShellExecute = $false
    $expectedError = try {
        [Diagnostics.Process]::Start($reference).Dispose()
        throw 'Windows unexpectedly started a plain text file'
    } catch {
        $cause = $_.Exception.GetBaseException()
        if ($cause -isnot [ComponentModel.Win32Exception]) { throw }
        $cause.NativeErrorCode
    }
    $window = Wait-ForSshWindow
    $handle = [IntPtr]$window.Current.NativeWindowHandle
    Select-Shell 'PowerShell'
    $null = Wait-For { Find-Button '重新打开' } 'recoverable launch failure'
    $type = [System.Windows.Automation.PropertyCondition]::new($element::ControlTypeProperty, [System.Windows.Automation.ControlType]::Text)
    $messages = $window.FindAll($tree::Descendants, $type) | ForEach-Object { $_.Current.Name }
    if (-not ($messages -match "无法启动本机 Shell.*os error $expectedError\b")) { throw "Missing Windows executable format error $expectedError" }

    [IO.File]::Delete($brokenShell)
    Invoke-Button '重新打开'
    $null = Wait-Text '>\s*$'
    Send-Line '"RESTORED-{0}-{1}" -f $PSVersionTable.PSVersion.Major,$PID'
    $result = Wait-Text '(?m)^RESTORED-5-(\d+)\s*$'
    $restored = [Diagnostics.Process]::GetProcessById([int]$result.Groups[1].Value)
    $process.Refresh()
    if (-not $process.CloseMainWindow() -or -not $process.WaitForExit(5000) -or $process.ExitCode -ne 0 -or
        -not $restored.WaitForExit(5000)) { throw 'Closing the window did not release the running shell' }
    Write-Output "PASS Windows error $expectedError, retry launches system Windows PowerShell, system close releases it"
} finally {
    if (-not $process.HasExited) { $process.Kill(); $process.WaitForExit() }
    $process.Dispose()
    if ($restored) {
        if (-not $restored.HasExited) { $restored.Kill(); $restored.WaitForExit() }
        $restored.Dispose()
    }
    [IO.File]::Delete($brokenShell)
    [IO.Directory]::Delete($fixture)
}
