function Wait-MeasuredText([Diagnostics.Stopwatch]$Clock, [string]$Pattern) {
    do {
        if ((Read-Terminal) -match $Pattern) {
            return @{ ms = [math]::Round($Clock.Elapsed.TotalMilliseconds, 2); match = $Matches }
        }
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
            $typed.Add($character.ms)
            $submitted.Add($result.ms)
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

function Measure-TabRound([string]$FrontMarker, [Collections.Generic.List[double]]$Times) {
    $counts = @{}
    foreach ($slot in (2..12 + 1)) {
        $pattern = if ($slot -eq 1) { $FrontMarker } else { "(?m)^LOG-$slot-(\d+)-Z\r?$" }
        $clock = [Diagnostics.Stopwatch]::StartNew()
        [TerminalWindowInput]::Chord($handle, @(17,9))
        $frame = Wait-MeasuredText $clock $pattern
        $Times.Add($frame.ms)
        if ($slot -ne 1) {
            $counts[$slot] = @{ batch = [int]$frame.match[1]; seconds = $duration.Elapsed.TotalSeconds }
        }
    }
    $counts
}

function Write-TabUsage([string]$Scenario) {
    $sample = Measure-IdleProcess $process
    $sample['scenario'] = $Scenario
    $sample['load'] = $MeasureTabs
    $sample['cpu_one_core_pct'] = $sample.idle_cpu_one_core_pct
    $sample.Remove('idle_cpu_one_core_pct')
    $sample | ConvertTo-Json -Compress
}

function Wait-ResourceWindow([string]$Title) {
    Wait-For {
        $process.Refresh()
        if ($process.MainWindowTitle -ceq $Title -and
            [TerminalWindowInput]::GetForegroundWindow() -eq $process.MainWindowHandle) {
            $process.MainWindowHandle
        }
    } "active window $Title"
}

function Measure-ClosedTabs {
    # UIA polling retains allocations in the measured process. Only use native
    # titles and the shell's own completion marker until the last sample.
    $handle = Wait-ResourceWindow 'ztermy'
    $marker = [IO.Path]::GetTempFileName()
    try {
        $path = $marker.Replace("'", "''")
        for ($iteration = 1; $iteration -le $ResourceCycles + 5; $iteration++) {
            [TerminalWindowInput]::Chord($handle, @(17,16,32))
            [TerminalWindowInput]::PressKeys($handle, 13)
            $null = Wait-ResourceWindow 'PowerShell — ztermy'
            Send-Line ("[Console]::Write(('x' * 64 + [Environment]::NewLine) * 512); " +
                "`$p = '$path'; [IO.File]::WriteAllText(`$p, `$PID); [IO.File]::Move(`$p, `$p + '.ready')")
            $null = Wait-For { [IO.File]::Exists("$marker.ready") } "PowerShell output for cycle $iteration"
            $shell = [Diagnostics.Process]::GetProcessById([int][IO.File]::ReadAllText("$marker.ready"))
            [IO.File]::Delete("$marker.ready")
            try {
                $null = $shell.Handle
                [TerminalWindowInput]::Chord($handle, @(17,16,87))
                if (!$shell.WaitForExit(5000)) { throw "Shell from cycle $iteration did not exit" }
            } finally { $shell.Dispose() }
            $null = Wait-ResourceWindow 'ztermy'
            $cycles = $iteration - 5
            if ($cycles -ge 0 -and (($cycles % 10) -eq 0 -or $cycles -eq $ResourceCycles)) {
                $metrics = Measure-IdleProcess $process
                $metrics['closed_tabs'] = $cycles
                $metrics | ConvertTo-Json -Compress
            }
        }
    } finally {
        [IO.File]::Delete($marker)
        [IO.File]::Delete("$marker.ready")
    }
}

function Measure-TabLoad {
    Switch-Tab '新建连接'
    Invoke-Button '关闭标签页'
    Wait-Tab 'PowerShell'
    $name = 'Local\ztermy-load-' + [guid]::NewGuid().ToString('N')
    $gate = [Threading.EventWaitHandle]::new($false, [Threading.EventResetMode]::ManualReset, $name)
    try {
        # Each write contains 64 lines. Repeat the sequence number within each viewport.
        $pause = if ($MeasureTabs -eq 'Paced') { '[Threading.Thread]::Sleep(15)' }
        $worker = ('$g=[Threading.EventWaitHandle]::OpenExisting(''{0}''); ' -f $name) +
            '$nl=[Environment]::NewLine; $block=("01234567"*8+$nl)*15; $n=0; "READY-SLOT-$PID"; ' +
            '$null=$g.WaitOne(); while($g.WaitOne(0)){ $n++; [Console]::Write(($block+"LOG-SLOT-$n-Z"+$nl)*4); ' +
            $pause + ' }; "DONE-SLOT-$n-$PID"; $g.Dispose()'
        foreach ($slot in 1..12) {
            if ($slot -eq 1) {
                Send-Line '"READY-1-$PID"'
            } else {
                [TerminalWindowInput]::Chord($handle, @(17,16,68))
                $null = Wait-Text '>\s*$'
                Focus-Terminal
                Send-Line $worker.Replace('SLOT', [string]$slot)
            }
            $ready = Wait-Text "(?m)^READY-$slot-(\d+)\s*$"
            $children.Add([Diagnostics.Process]::GetProcessById([int]$ready.Groups[1].Value))
            $null = $children[-1].Handle
        }
        [TerminalWindowInput]::Chord($handle, @(17,9))
        $null = Wait-Text '(?m)^READY-1-\d+\s*$'
        Focus-Terminal
        Write-TabUsage 'tabs_idle'
        $results = @(Measure-Echo 'tabs_idle' 'BASE')
        $switches = [Collections.Generic.List[double]]::new()
        $null = $gate.Set()
        Write-TabUsage 'tabs_writing'
        $duration = [Diagnostics.Stopwatch]::StartNew()
        $before = Measure-TabRound '(?m)^BASE-50-42\s*$' $switches
        $results += @(Measure-Echo 'tabs_writing' 'BUSY')
        [TerminalWindowInput]::Text($handle, '"RESUME-')
        $null = Wait-Text 'RESUME-\s*$'
        $after = Measure-TabRound 'RESUME-\s*$' $switches
        Send-Line 'OK"'
        $null = Wait-Text '(?m)^RESUME-OK\s*$'
        $null = $gate.Reset()
        $results += Get-SampleStats 'tabs_writing' 'switch' $switches.ToArray()
        foreach ($result in $results) { $result | ConvertTo-Json -Compress }
        $rates = foreach ($slot in 2..12) {
            [TerminalWindowInput]::Chord($handle, @(17,9))
            $childId = $children[$slot - 1].Id
            $null = Wait-Text "(?m)^LOG-$slot-(\d+)-Z\r?\nDONE-$slot-\1-$childId\s*$"
            $batches = $after[$slot].batch - $before[$slot].batch
            if ($batches -le 0) { throw "No progress in background shell $slot" }
            [math]::Round(64 * $batches / ($after[$slot].seconds - $before[$slot].seconds))
        }
        $stats = $rates | Measure-Object -Sum -Minimum
        @{ lines_per_second = $stats.Sum; slowest_lines_per_second = $stats.Minimum } | ConvertTo-Json -Compress
        $process.Refresh()
        if (!$process.CloseMainWindow()) { throw 'The window rejected the close request' }
        Wait-WindowClosePrompt $children.Count
        Invoke-Button '全部关闭'
        if (!$process.WaitForExit(5000) -or $process.ExitCode -ne 0) {
            throw 'Application did not close normally'
        }
        foreach ($shell in $children) {
            if (-not $shell.WaitForExit(5000)) { throw "Shell $($shell.Id) survived window close" }
        }
        if ($results | Where-Object { $_.action -ne 'switch' -and $_.p95_ms -gt 50 }) {
            throw 'Input P95 exceeded the 50 ms budget on this machine'
        }
        Write-Output 'PASS 11 concurrent writers, foreground draft, last lines and 12 PowerShell exits'
    } finally {
        $null = $gate.Reset()
        $gate.Dispose()
    }
}
