#Requires -Version 5.1
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [switch]$Measure,
    [switch]$MeasureIdle,
    [uint32]$ResourceCycles,
    [string]$Pager
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')

. (Join-Path $PSScriptRoot 'terminal-input.ps1')
. (Join-Path $PSScriptRoot 'terminal-find.ps1')
. (Join-Path $PSScriptRoot 'session-tab-window.ps1')

function Switch-Tab([string]$Name) {
    (Find-Tab $Name).GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).Select()
    Wait-Tab $Name
}

function Write-IdleSample([string]$Scenario) {
    $metrics = Measure-IdleProcess $process -Steady
    $metrics['scenario'] = $Scenario
    $metrics | ConvertTo-Json -Compress
}

function Test-MinimizedOutput {
    $name = 'Local\ztermy-output-' + [guid]::NewGuid().ToString('N')
    $gate = [Threading.EventWaitHandle]::new($false, [Threading.EventResetMode]::ManualReset, $name)
    try {
        # Only the shell resets the event, after writing more than the 16 x 32 KiB receive queue.
        Send-Line (('$g=[Threading.EventWaitHandle]::OpenExisting(''{0}''); ' -f $name) +
            '"READY-$PID"; $null=$g.WaitOne(); ' +
            '1..16384 | ForEach-Object { [Console]::WriteLine("LOG-$_-" + ("01234567"*8)) }; "DONE-$PID"; ' +
            '$null=$g.Reset(); $g.Dispose()')
        $shell = (Wait-Text '(?m)^READY-(\d+)\s*$').Groups[1].Value
        $native = $window.GetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern)
        $native.SetWindowVisualState([System.Windows.Automation.WindowVisualState]::Minimized)
        $null = Wait-For { $native.Current.WindowVisualState -eq 'Minimized' } 'minimized shell'
        Write-IdleSample 'minimized'
        $null = $gate.Set()
        $null = Wait-For { !$gate.WaitOne(0) } 'PowerShell finishing output while minimized'
        if ($native.Current.WindowVisualState -ne 'Minimized') { throw 'Restored before output finished' }
        $native.SetWindowVisualState([System.Windows.Automation.WindowVisualState]::Normal)
        $null = Wait-For { [TerminalWindowInput]::GetForegroundWindow() -eq $handle } 'restored shell'
        $null = Wait-Text "(?m)^LOG-16384-(?:01234567){8}\s+DONE-$shell\s*$"
        Write-Output 'PASS PowerShell finished 16,384 lines while minimized and restored the last line'
    } finally { $gate.Dispose() }
}

function Wait-PromptRows([int]$Rows, [switch]$Fewer) {
    $null = Wait-For {
        $screen = Read-Terminal
        if ($screen -notmatch '>\s*$') { return }
        $count = ($screen -split "\n").Length
        if ($Fewer) { $count -lt $Rows } else { $count -eq $Rows }
    } "resized terminal with the prompt on the last row (reference $Rows)"
}

function Assert-OutputHistory([int]$LastLine) {
    $area = $window.FindFirst($tree::Descendants, (Named '终端')).Current.BoundingRectangle
    $x = [int]($area.Left + $area.Width / 2)
    $y = [int]($area.Top + $area.Height / 2)
    $next = $LastLine
    while ($next -gt 0) {
        $screen = Wait-For {
            $page = Read-Terminal
            if ($page -match "(?m)^TAIL-$next\r?$") { $page }
        } "history contains line $next"
        $lines = [regex]::Matches($screen, '(?m)^TAIL-(\d+)\r?$')
        $first = [int]$lines[0].Groups[1].Value
        for ($i = 0; $i -lt $lines.Count; $i++) {
            $number = [int]$lines[$i].Groups[1].Value
            if ($number -ne ($first + $i)) { throw "Nonconsecutive history at line $number" }
        }
        $next = $first - 1
        if ($next -gt 0) {
            [TerminalWindowInput]::Pointer($handle, 0x020A, $x, $y, (3000 -shl 16))
        }
    }
    Write-Output "PASS $LastLine consecutive lines in scrollback after cmd.exe exited"
}

function Wait-MeasuredText([Diagnostics.Stopwatch]$Clock, [string]$Pattern) {
    do {
        if ((Read-Terminal) -match $Pattern) { return [math]::Round($Clock.Elapsed.TotalMilliseconds, 2) }
        if ($Clock.Elapsed.TotalSeconds -gt 5) { throw "Missing measured result $Pattern" }
        [Threading.Thread]::Sleep(2)
    } while ($true)
}

function Measure-Echo([string]$Scenario, [string]$Prefix) {
    $typed = [Collections.Generic.List[double]]::new()
    $submitted = [Collections.Generic.List[double]]::new()
    foreach ($index in 1..50) {
        $sequence = "$Prefix-" + $index.ToString('D2')
        $marker = "$sequence-42"
        $command = "'$sequence-{0}' -f 42"
        $pending = $command.Substring(0, $command.Length - 1)
        [TerminalWindowInput]::Text($handle, $pending)
        $null = Wait-For {
            $screen = [string](Read-Terminal)
            $screen.Contains($pending) -and -not $screen.Contains($command)
        } "prepared command $sequence"
        $keyPattern = [regex]::Escape($command)
        $resultPattern = "(?m)^$marker\s*$"
        $key = $command.Substring($command.Length - 1)
        $clock = [Diagnostics.Stopwatch]::StartNew()
        [TerminalWindowInput]::Text($handle, $key)
        $character = Wait-MeasuredText $clock $keyPattern
        $clock.Restart()
        [TerminalWindowInput]::Enter($handle)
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
$start.EnvironmentVariables['ZTERMY_DATA_DIR'] = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString('N'))
$start.EnvironmentVariables['ZTERMY_TEST_ISOLATED_SHELLS'] = '1'
$start.EnvironmentVariables['PROMPT'] = '$P$G'
$start.EnvironmentVariables['TERM'] = 'dumb'
$process = [Diagnostics.Process]::Start($start)
$children = @()
try {
    $window = Wait-ForSshWindow
    $handle = [IntPtr]$window.Current.NativeWindowHandle
    if ($MeasureIdle) {
        $null = Wait-For { (Find-Control '主机' ([System.Windows.Automation.ControlType]::Edit)).Current.HasKeyboardFocus } 'focused host field'
        Write-IdleSample 'connection'
    }
    Set-Field '主机' 'draft.example.invalid'
    Invoke-Button 'PowerShell'
    Wait-Tab 'PowerShell'
    $null = Wait-Text '>\s*$'
    Switch-Tab '新建连接'
    $draft = Find-Control '主机' ([System.Windows.Automation.ControlType]::Edit)
    if ($draft.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value -ne 'draft.example.invalid') {
        throw 'Opening a local shell discarded the SSH draft'
    }
    Switch-Tab 'PowerShell'
    if ($MeasureIdle) {
        Write-IdleSample 'shell'
        Test-MinimizedOutput
    }
    Send-Line '"ORIGIN-$PID"'
    $origin = (Wait-Text '(?m)^ORIGIN-(\d+)\s*$').Groups[1].Value
    [TerminalWindowInput]::Text($handle, '"RESUME-')
    $null = Wait-Text 'RESUME-\s*$'
    [TerminalWindowInput]::Chord($handle, @(17,16,68))
    $null = Wait-Text '>\s*$'
    Focus-Terminal
    Send-Line '"SECOND-$PID"'
    $second = (Wait-Text '(?m)^SECOND-(\d+)\s*$').Groups[1].Value
    if ($second -eq $origin) { throw 'Both PowerShell tabs are using the same process' }
    Invoke-Button '关闭标签页'
    $null = Wait-Text 'RESUME-\s*$'
    Focus-Terminal
    Send-Line '$PID"'
    $null = Wait-Text "(?m)^RESUME-$origin\s*$"
    Write-Output 'PASS Ctrl+Shift+D opened a separate PowerShell and closing it restored the original draft and focus'
    Test-LocalTabTargets $origin

    if ($Pager) {
        $less = (Resolve-Path -LiteralPath $Pager).Path.Replace("'", "''")
        Send-Line "`$env:LESSHISTFILE='-'; 1..200 | % { 'PAGER-{0:d3}' -f `$_ } | & '$less' --mouse; 'PAGER-' + 'CLOSED'"
        $null = Wait-Text '(?m)^PAGER-001\s*$'
        $bounds = $window.FindFirst($tree::Descendants, (Named '终端')).Current.BoundingRectangle
        $x = [int]($bounds.Left + $bounds.Width / 2)
        $y = [int]($bounds.Top + $bounds.Height / 2)
        [TerminalWindowInput]::Pointer($handle, 0x020A, $x, $y, (-120 -shl 16))
        $null = Wait-For {
            $screen = Read-Terminal
            $screen -match '(?m)^PAGER-\d+' -and $screen -notmatch '(?m)^PAGER-001\s*$'
        } 'local less scrolling its own input'
        [TerminalWindowInput]::Text($handle, 'q')
        $null = Wait-Text '(?m)^PAGER-CLOSED\s*$'
        Write-Output 'PASS mouse wheel in local less via PowerShell and ConPTY'
    }
    # Fill the viewport so its last prompt exposes the row count before typing into a resized PTY.
    Send-Line '1..[Console]::WindowHeight; ''SIZE-{0}x{1} TERM={2}'' -f [Console]::WindowWidth,[Console]::WindowHeight,$env:TERM'
    $initial = Wait-Text '(?m)^SIZE-(\d+)x(\d+) TERM=xterm-256color\s*$'
    $rect = $window.Current.BoundingRectangle
    [TerminalWindowInput]::Resize($handle, [int]($rect.Width - 180), [int]($rect.Height - 110))
    Wait-PromptRows $initial.Groups[2].Value -Fewer
    Send-Line "'RESIZED-{0}x{1}' -f [Console]::WindowWidth,[Console]::WindowHeight"
    $resized = Wait-Text '(?m)^RESIZED-(\d+)x(\d+)\s*$'
    if ((Read-Terminal) -notmatch ('(?m)^' + [regex]::Escape($initial.Value.Trim()) + '\r?$')) {
        throw 'Resizing and typing overwrote the previous command output'
    }
    if ([int]$resized.Groups[1].Value -ge [int]$initial.Groups[1].Value -or
        [int]$resized.Groups[2].Value -ge [int]$initial.Groups[2].Value) { throw 'Native PTY dimensions did not follow the window' }

    [TerminalWindowInput]::Chord($handle, [int[]](17,187))
    Wait-PromptRows $resized.Groups[2].Value -Fewer
    Send-Line "'FONT-{0}x{1}' -f [Console]::WindowWidth,[Console]::WindowHeight"
    $zoomed = Wait-Text '(?m)^FONT-(\d+)x(\d+)\s*$'
    if ([int]$zoomed.Groups[1].Value -ge [int]$resized.Groups[1].Value -or
        [int]$zoomed.Groups[2].Value -ge [int]$resized.Groups[2].Value) { throw 'Ctrl+= did not enlarge the active ConPTY text grid' }
    [TerminalWindowInput]::Chord($handle, [int[]](17,48))
    Wait-PromptRows $resized.Groups[2].Value

    if ($Measure) { Measure-Window }
    Send-Line '$p = Start-Process (Get-Process -Id $PID).Path -ArgumentList "-NoProfile -NonInteractive -Command Start-Sleep 90" -NoNewWindow -PassThru; "TREE-{0}-{1}" -f $PID,$p.Id'
    $ids = Wait-Text '(?m)^TREE-(\d+)-(\d+)\s*$'
    foreach ($group in $ids.Groups[1..2]) {
        $children += [Diagnostics.Process]::GetProcessById([int]$group.Value)
    }

    Switch-Tab '新建连接'
    Invoke-Button '命令提示符'
    Wait-Tab '命令提示符'
    $null = Wait-Text '>\s*$'
    Send-Line '(for /L %n in (1,1,2048) do @echo TAIL-%n)&echo CMD-%PROCESSOR_ARCHITECTURE%&exit /b 29'
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named 'Shell 已退出 · 29')) } 'true cmd.exe exit code'
    Wait-Tab '命令提示符 · Shell 已退出 · 29'
    $tail = (2041..2048 | ForEach-Object { "TAIL-$_" }) -join '\r?\n'
    $null = Wait-Text "(?m)^$tail\r?\nCMD-AMD64\s*$"
    if ($Measure) { Assert-OutputHistory 2048 }
    Invoke-Button '重新打开'
    $null = Wait-For {
        $screen = Read-Terminal
        $screen -match '>\s*$' -and $screen -notmatch 'CMD-AMD64'
    } 'fresh command prompt'
    Wait-Tab '命令提示符'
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
    Invoke-Button 'PowerShell'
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
