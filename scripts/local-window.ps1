#Requires -Version 5.1
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [switch]$Measure,
    [switch]$MeasureIdle,
    [ValidateSet('Paced', 'Saturated')][string]$MeasureTabs,
    [uint32]$ResourceCycles,
    [string]$Pager
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')

. (Join-Path $PSScriptRoot 'terminal-input.ps1')
. (Join-Path $PSScriptRoot 'terminal-find.ps1')
. (Join-Path $PSScriptRoot 'session-tab-window.ps1')
. (Join-Path $PSScriptRoot 'terminal-load.ps1')

function Switch-Tab([string]$Name) {
    (Find-Tab $Name).GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).Select()
    Wait-Tab $Name
}

function Test-NaturalTabs {
    $frame = $window.Current.BoundingRectangle
    $scale = [TerminalWindowInput]::GetDpiForWindow($handle) / 96
    [TerminalWindowInput]::Resize($handle, [int](1280 * $scale), $frame.Height)
    $long = 'operations@192.0.2.185:2222'
    Invoke-Button '新建标签页'
    Wait-Tab '新建连接 · 2'
    $null = Edit-SessionName
    Set-Field '标签页名称' $long
    [TerminalWindowInput]::PressKeys($handle, 13)
    Wait-Tab $long
    Invoke-Button '新建标签页'
    Wait-Tab '新建连接 · 3'
    Switch-Tab 'PowerShell'
    $tabs = @('新建连接', 'PowerShell', $long, '新建连接 · 3')
    Wait-VisibleTabs $tabs
    $wide = (Find-Tab $long).Current.BoundingRectangle.Width
    $short = (Find-Tab '新建连接 · 3').Current.BoundingRectangle.Width
    if ($wide -le 210 * $scale -or $wide -le $short) { throw "Long task clipped despite free space ($wide, $short)" }
    [TerminalWindowInput]::Resize($handle, [int](720 * $scale), $frame.Height)
    $null = Wait-For {
        $narrow = (Find-Tab $long).Current.BoundingRectangle.Width
        $narrow -gt 0 -and $narrow -lt ($wide - 1)
    } 'long tab contracted in the narrow layout'
    Wait-VisibleTabs $tabs
    [TerminalWindowInput]::Resize($handle, [int](900 * $scale), $frame.Height)
    $null = Wait-For {
        [Math]::Abs((Find-Tab $long).Current.BoundingRectangle.Width - $wide) -le 1
    } 'short tabs yielded spare space to the account without pointer input'
    Wait-VisibleTabs $tabs
    Close-AdjacentTabs $long '新建连接 · 3'
    Wait-Tab 'PowerShell'
    Focus-Terminal
    [TerminalWindowInput]::Resize($handle, $frame.Width, $frame.Height)
    Write-Output 'PASS wide account label and stationary close across different tab widths'
}

function Write-IdleSample([string]$Scenario) {
    $metrics = Measure-IdleProcess $process -Steady
    $metrics['scenario'] = $Scenario
    $metrics | ConvertTo-Json -Compress
}

function Test-IdleOutput {
    . (Join-Path $PSScriptRoot 'compare/pixel.ps1')
    $name = 'Local\ztermy-output-' + [guid]::NewGuid().ToString('N')
    $gate = [Threading.EventWaitHandle]::new($false, [Threading.EventResetMode]::ManualReset, $name)
    $pixel = [TerminalPixel]::new($handle)
    try {
        # Wake the UI with PTY output alone, then write more than the 16 x 32 KiB queue while minimized.
        Send-Line (('$g=[Threading.EventWaitHandle]::OpenExisting(''{0}''); ' -f $name) +
            '"READY-$PID"; $null=$g.WaitOne(); ' +
            '$null=$g.Reset(); $e=[char]27; [Console]::Write("$e[48;2;38;147;201m"+' +
            '(" "*([Console]::WindowWidth*[Console]::WindowHeight))+"$e[0m"); $null=$g.WaitOne(); ' +
            '1..16384 | ForEach-Object { [Console]::WriteLine("LOG-$_-" + ("01234567"*8)) }; "DONE-$PID"; ' +
            '$null=$g.Reset(); $g.Dispose()')
        $shell = (Wait-Text '(?m)^READY-(\d+)\s*$').Groups[1].Value
        Write-IdleSample 'shell'
        $startTime = [Diagnostics.Stopwatch]::GetTimestamp()
        $null = $gate.Set()
        $wake = $pixel.WaitFor(0xC99326, $startTime)
        Write-Output ('PASS idle shell output reached the display within {0:F2} ms without keyboard input' -f $wake[1])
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
    } finally {
        $pixel.Dispose()
        $gate.Dispose()
    }
}

function Measure-Grid([string]$Name, [scriptblock]$Resize, [int]$FewerThan) {
    # Let PSReadLine start editing on the old grid before the prompt moves.
    [TerminalWindowInput]::Text($handle, "'$Name-")
    $prompt = "> '$Name-"
    $null = Wait-Text $prompt
    & $Resize
    if ($FewerThan) {
        $null = Wait-For {
            $screen = Read-Terminal
            $screen -match $prompt -and ($screen -split "\n").Length -lt $FewerThan
        } "draft in a grid shorter than $FewerThan rows"
    }
    Send-Line "{0}x{1}' -f [Console]::WindowWidth,[Console]::WindowHeight"
    Wait-Text "(?m)^$Name-(\d+)x(\d+)\s*$"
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
$children = [Collections.Generic.List[Diagnostics.Process]]::new()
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
    if ($MeasureTabs) {
        Measure-TabLoad
        return
    }
    if ($MeasureIdle) {
        Test-IdleOutput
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
    Test-NaturalTabs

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
    $resized = Measure-Grid 'RESIZED' -FewerThan $initial.Groups[2].Value -Resize {
        $rect = $window.Current.BoundingRectangle
        [TerminalWindowInput]::Resize($handle, [int]($rect.Width - 180), [int]($rect.Height - 110))
    }
    if ((Read-Terminal) -notmatch ('(?m)^' + [regex]::Escape($initial.Value.Trim()) + '\r?$')) {
        throw 'Resizing and typing overwrote the previous command output'
    }
    if ([int]$resized.Groups[1].Value -ge [int]$initial.Groups[1].Value -or
        [int]$resized.Groups[2].Value -ge [int]$initial.Groups[2].Value) { throw 'Native PTY dimensions did not follow the window' }

    $zoomed = Measure-Grid 'FONT' -FewerThan $resized.Groups[2].Value -Resize {
        [TerminalWindowInput]::Chord($handle, [int[]](17,187))
    }
    if ([int]$zoomed.Groups[1].Value -ge [int]$resized.Groups[1].Value -or
        [int]$zoomed.Groups[2].Value -ge [int]$resized.Groups[2].Value) { throw 'Ctrl+= did not enlarge the active ConPTY text grid' }
    # ConPTY can leave blank rows below the prompt when the grid grows.
    $reset = Measure-Grid 'RESET' { [TerminalWindowInput]::Chord($handle, [int[]](17,48)) }
    if ($reset.Groups[1].Value -ne $resized.Groups[1].Value -or
        $reset.Groups[2].Value -ne $resized.Groups[2].Value) { throw 'Ctrl+0 did not restore the ConPTY grid' }

    if ($Measure) { Measure-Window }
    Send-Line '$p = Start-Process (Get-Process -Id $PID).Path -ArgumentList "-NoProfile -NonInteractive -Command Start-Sleep 90" -NoNewWindow -PassThru; "TREE-{0}-{1}" -f $PID,$p.Id'
    $ids = Wait-Text '(?m)^TREE-(\d+)-(\d+)\s*$'
    foreach ($group in $ids.Groups[1..2]) {
        $children.Add([Diagnostics.Process]::GetProcessById([int]$group.Value))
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
