#Requires -Version 5.1
[CmdletBinding(DefaultParameterSetName='Baseline')]
param(
    [Parameter(Mandatory)][string]$Executable,
    [ValidateRange(1, 8)][int]$Pairs = 2,
    [Parameter(ParameterSetName='Baseline')][string]$BaselineExecutable,
    [Parameter(ParameterSetName='Motty')][string]$MottyExecutable,
    [string]$DesktopProbe,
    [switch]$BeforeIdle,
    [switch]$Ansi,
    [ValidateRange(1, 1000)][int]$EchoSamples = 40,
    [ValidateSet('F7','Spacebar')][string]$EchoKey = 'F7',
    [ValidateRange(10, 1000)][int]$CadenceMs,
    [ValidateRange(24, 1000)][int]$SweepHz,
    [switch]$Paced,
    [switch]$Stream,
    [ValidateRange(1, 200)][int]$StreamSamples = 12
)

$ErrorActionPreference = 'Stop'
if ($SweepHz -and !$DesktopProbe) { throw '-SweepHz requires -DesktopProbe for the previous desktop timestamp.' }
. (Join-Path $PSScriptRoot 'ui-automation.ps1')
. (Join-Path $PSScriptRoot 'terminal-input.ps1')
. (Join-Path $PSScriptRoot 'compare/pixel.ps1') -ProbePath $DesktopProbe
$workload = Join-Path $PSScriptRoot 'compare/workload.ps1'
$builds = @{ ztermy = (Resolve-Path -LiteralPath $Executable).ProviderPath }
$comparison = if ($MottyExecutable) {
    $motty = (Resolve-Path -LiteralPath $MottyExecutable).ProviderPath
    $width = 1520
    $height = 825
    'Motty'
} elseif ($BaselineExecutable) {
    $builds.baseline = (Resolve-Path -LiteralPath $BaselineExecutable).ProviderPath
    'baseline'
} else {
    $wt = (Get-Command wt.exe -CommandType Application).Source
    'WindowsTerminal'
}
$stage = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ('ztermy-compare-' + [guid]::NewGuid().ToString('N')))).FullName
$grid = $null

function Wait-NamedWindow([string]$Tag) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        $found = $element::RootElement.FindFirst($tree::Children, (Named $Tag))
        if ($found) { return $found }
        Start-Sleep -Milliseconds 40
    } while ($clock.Elapsed.TotalSeconds -lt 15)
    throw 'The dedicated Windows Terminal window did not appear.'
}

function Measure-Frames([string]$Name, [string]$Action, [int]$Key, [bool]$Dedicated,
    [int]$Warmup = 10, [int]$Count = 40, [int]$PauseMs = 0, [int]$IntervalMs = 0, [switch]$Sweep) {
    $hz = [Diagnostics.Stopwatch]::Frequency
    $samples = [Collections.Generic.List[double]]::new()
    $lower = [Collections.Generic.List[double]]::new()
    if ($DesktopProbe) {
        $readback = [Collections.Generic.List[double]]::new()
        $delivery = [Collections.Generic.List[double]]::new()
        $copy = [Collections.Generic.List[double]]::new()
        $afterHit = [Collections.Generic.List[double]]::new()
        $stale = 0
        $updates = [Collections.Generic.List[int]]::new()
    }
    if ($Sweep) { $period = $hz / $SweepHz }
    if ($IntervalMs -or $Sweep) {
        $slip = [Collections.Generic.List[double]]::new()
        $origin = [Diagnostics.Stopwatch]::GetTimestamp()
    }
    $colors = @(0xC99326, 0x246FD1) # COLORREF for the two workload frames
    # Every group starts on blue. An odd sample count needs the opposite warmup parity.
    $Warmup += ($Warmup + $Count) % 2
    $cpu = $null
    foreach ($i in 1..($Warmup + $Count)) {
        if ($i -eq ($Warmup + 1)) {
            $consoleProcess.Refresh()
            $consoleCpu = $consoleProcess.TotalProcessorTime
            if ($Dedicated) { $process.Refresh(); $cpu = $process.TotalProcessorTime }
        }
        if ($PauseMs) { Start-Sleep -Milliseconds $PauseMs }
        if ($DesktopProbe) { $previous = $pixel.LastHit }
        if ($IntervalMs) {
            # Anchor to one clock. Waiting from the previous readback changes the typing rhythm.
            $target = $origin + [long]($i * $IntervalMs * $hz / 1000)
            $pixel.WaitUntil($target)
        } elseif ($Sweep -and $i -gt 1) {
            # Allow two refreshes for readback. Visit all eleven offsets in a
            # non-monotonic order so clock drift does not favor the last slot.
            $target = $previous + [long]((2 + (($i * 5) % 11) / 11) * $period)
            $pixel.WaitUntil($target)
        }
        $startTime = [Diagnostics.Stopwatch]::GetTimestamp()
        [TerminalWindowInput]::PressKeys($handle, $Key)
        $bounds = $pixel.WaitFor($colors[$i % 2], $startTime)
        if ($i -eq 1) { $first = [math]::Round($bounds[1], 2) }
        if ($IntervalMs -or ($Sweep -and $i -gt 1)) {
            $late = ($startTime - $target) * 1000 / $hz
            if ($IntervalMs -and $late -ge $IntervalMs) { throw "$Name missed a full $IntervalMs ms interval at key $i." }
            if ($Sweep -and $startTime - $target -ge $period) { throw "$Name missed a full refresh at key $i." }
            if ($i -gt $Warmup) { $slip.Add([math]::Round($late, 3)) }
        }
        if ($i -gt $Warmup) {
            $lower.Add([math]::Round($bounds[0], 2))
            $samples.Add([math]::Round($bounds[1], 2))
            if ($DesktopProbe) {
                $afterHit.Add([math]::Round(($startTime - $previous) * 1000 / $hz, 3))
                $readback.Add([math]::Round($bounds[2], 2))
                $updates.Add($bounds[3])
                $delivery.Add([math]::Round($bounds[4], 3))
                $copy.Add([math]::Round($bounds[5], 3))
                $stale += [int]$bounds[6]
            }
        }
    }
    $result = Get-SampleStats $Name $Action $samples.ToArray()
    $bounds = Get-SampleStats $Name $Action $lower.ToArray()
    $result | Add-Member -NotePropertyName lower_ms -NotePropertyValue $bounds.samples_ms
    $result | Add-Member -NotePropertyName p50_lower_ms -NotePropertyValue $bounds.p50_ms
    $result | Add-Member -NotePropertyName p95_lower_ms -NotePropertyValue $bounds.p95_ms
    $result | Add-Member -NotePropertyName first_ms -NotePropertyValue $first
    if ($DesktopProbe) {
        $result | Add-Member -NotePropertyName dispatch_after_hit_ms -NotePropertyValue $afterHit.ToArray()
        $result | Add-Member -NotePropertyName readback_ms -NotePropertyValue $readback.ToArray()
        $result | Add-Member -NotePropertyName frame_delivery_ms -NotePropertyValue $delivery.ToArray()
        $result | Add-Member -NotePropertyName pixel_copy_ms -NotePropertyValue $copy.ToArray()
        $result | Add-Member -NotePropertyName skipped_old_frames -NotePropertyValue $stale
        $result | Add-Member -NotePropertyName desktop_updates -NotePropertyValue $updates.ToArray()
    }
    if ($IntervalMs) { $result | Add-Member -NotePropertyName interval_ms -NotePropertyValue $IntervalMs }
    if ($Sweep) { $result | Add-Member -NotePropertyName sweep_hz -NotePropertyValue $SweepHz }
    if ($IntervalMs -or $Sweep) {
        $result | Add-Member -NotePropertyName dispatch_lag_ms -NotePropertyValue $slip.ToArray()
    }
    $consoleProcess.Refresh()
    $result | Add-Member -NotePropertyName console_cpu_ms -NotePropertyValue ([math]::Round(($consoleProcess.TotalProcessorTime - $consoleCpu).TotalMilliseconds, 2))
    if ($Dedicated) {
        $process.Refresh()
        $result | Add-Member -NotePropertyName process_cpu_ms -NotePropertyValue ([math]::Round(($process.TotalProcessorTime - $cpu).TotalMilliseconds, 2))
    }
    $result
}

function Compare-Window([string]$Name) {
    $tag = 'ZT-' + [guid]::NewGuid().ToString('N')
    $ready = Join-Path $stage "$tag.json"
    $command = 'powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -File "' + $workload + '" -ReadyFile "' + $ready + '"'
    $key = [int][ConsoleKey]$EchoKey
    $command += " -EchoKey $EchoKey"
    if ($Ansi) { $command += ' -Ansi' }
    $window = $null
    $process = $null
    $consoleProcess = $null
    $pixel = $null
    $profileDir = $null
    $dedicated = $true
    try {
        $existingConsoles = @(Get-Process -Name OpenConsole, conhost -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Id)
        if ($builds.ContainsKey($Name)) {
            $start = [Diagnostics.ProcessStartInfo]::new($builds[$Name])
            $start.UseShellExecute = $false
            $start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $stage
            $start.EnvironmentVariables['ZTERMY_TEST_ISOLATED_SHELLS'] = '1'
            $start.EnvironmentVariables['PROMPT'] = 'ZT$G'
            $process = [Diagnostics.Process]::Start($start)
            $window = Wait-ForSshWindow
            $handle = [IntPtr]$window.Current.NativeWindowHandle
            if ($MottyExecutable) {
                # Resize the outer window by the client-area delta.
                $frame = $window.Current.BoundingRectangle
                $size = [TerminalPixel]::ClientSize($handle).Split('x')
                [TerminalWindowInput]::Resize($handle, ($width + $frame.Width - $size[0]), ($height + $frame.Height - $size[1]))
            }
            Select-Shell '命令提示符'
            $null = Wait-Text '(?m)^ZT>\s*$'
            Send-Line $command
        } elseif ($Name -eq 'Motty') {
            $profileDir = Join-Path $stage $tag
            $OutputEncoding = [Text.UTF8Encoding]::new($false)
            $command | & python -I (Join-Path $PSScriptRoot 'compare/motty-profile.py') $profileDir $env:ComSpec $width $height
            if ($LASTEXITCODE) { throw 'Cannot create the isolated Motty profile' }
            $start = [Diagnostics.ProcessStartInfo]::new($motty)
            $start.UseShellExecute = $false
            $start.EnvironmentVariables['MOTTY_DATA_DIR'] = $profileDir
            $start.Arguments = "--local-shell=$env:ComSpec"
            $process = [Diagnostics.Process]::Start($start)
            $handle = Wait-For {
                $process.Refresh()
                if ($process.MainWindowHandle -ne [IntPtr]::Zero) { $process.MainWindowHandle }
            } 'isolated Motty window'
        } else {
            $existing = @(Get-Process -Name WindowsTerminal -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Id)
            $start = [Diagnostics.ProcessStartInfo]::new($wt)
            $start.UseShellExecute = $false
            $start.Arguments = "-w new --size $grid new-tab --title $tag --suppressApplicationTitle cmd.exe /D /C $command"
            [Diagnostics.Process]::Start($start).Dispose()
            $window = Wait-NamedWindow $tag
            $handle = [IntPtr]$window.Current.NativeWindowHandle
            $process = [Diagnostics.Process]::GetProcessById($window.Current.ProcessId)
            $dedicated = $process.Id -notin $existing
        }
        $null = Wait-For { [IO.File]::Exists($ready) } 'identical console workload initialized'
        $info = [IO.File]::ReadAllText($ready) | ConvertFrom-Json
        $actualGrid = "$($info.columns),$($info.rows)"
        $client = [TerminalPixel]::ClientSize($handle)
        if ($MottyExecutable -and $client -ne "${width}x$height") { throw "Unexpected $Name client size $client" }
        if ($script:grid -and $script:grid -ne $actualGrid) { throw "Expected grid $grid, got $actualGrid" }
        $script:grid = $actualGrid
        $pixel = [TerminalPixel]::new($handle)
        # The initial tile can predate the probe. Subsequent frames must follow the key.
        $null = $pixel.WaitFor(0xC99326, 0)
        $hostFilter = "ParentProcessId = $($process.Id) AND (Name = 'OpenConsole.exe' OR Name = 'conhost.exe')"
        $hosts = @(Get-CimInstance Win32_Process -Filter $hostFilter -Property ProcessId | Where-Object { $_.ProcessId -notin $existingConsoles })
        if ($hosts.Count -ne 1) { throw "Expected one new console host for $Name, found $($hosts.Count)." }
        $consoleProcess = [Diagnostics.Process]::GetProcessById($hosts[0].ProcessId)
        if ($BeforeIdle) {
            $early = Measure-Frames $Name 'key_to_tile_before_idle' $key $dedicated -Count $EchoSamples
        }
        $idle = if ($dedicated) {
            Measure-IdleProcess $process
        } else {
            # A shared Windows Terminal still needs the same settling and idle intervals.
            Start-Sleep -Milliseconds 3900
        }
        $consoleProcess.Refresh()
        $console = [ordered]@{
            name = $consoleProcess.ProcessName; version = $consoleProcess.MainModule.FileVersionInfo.ProductVersion
            private_mib = [math]::Round($consoleProcess.PrivateMemorySize64 / 1MB, 2)
            working_set_mib = [math]::Round($consoleProcess.WorkingSet64 / 1MB, 2)
        }
        $echo = Measure-Frames $Name 'key_to_tile' $key $dedicated -Count $EchoSamples
        if ($SweepHz) {
            Start-Sleep -Milliseconds 3900
            $sweep = Measure-Frames $Name 'key_to_tile_sweep' $key $dedicated -Sweep -Count $EchoSamples
        }
        $burst = Measure-Frames $Name '2048_lines_to_tile' 0x77 $dedicated
        $result = [ordered]@{
            terminal = $Name; version = $process.MainModule.FileVersionInfo.ProductVersion; binary_sha256 = (Get-FileHash -LiteralPath $process.MainModule.FileName).Hash
            timing = if ($DesktopProbe) { 'dxgi_desktop_update' } else { 'getpixel_return' }
            client_px = $client
            echo_key = $EchoKey
            grid = $grid; ansi = $Ansi.IsPresent; burst_bytes = $info.burst_bytes; exclusive_process = $dedicated
            idle = $idle; console_host = $console; echo = $echo; burst = $burst
        }
        if ($BeforeIdle) { $result.before_idle = $early }
        if ($SweepHz) { $result.sweep = $sweep }
        if ($CadenceMs) {
            # Give the GPU the same settling time after the burst as before continuous echo.
            Start-Sleep -Milliseconds 3900
            $result.cadence = Measure-Frames $Name 'key_to_tile_fixed_rate' $key $dedicated -IntervalMs $CadenceMs -Count $EchoSamples
        }
        if ($Paced) {
            $result.paced = Measure-Frames $Name 'key_to_tile_after_90ms' $key $dedicated -PauseMs 90
        }
        if ($Stream) {
            $result.stream_bytes = $info.stream_bytes
            $result.stream = Measure-Frames $Name '65536_lines_to_tile' 0x78 $dedicated 2 $StreamSamples
            if ($dedicated) { $result.after_stream_idle = Measure-IdleProcess $process }
        }
        [pscustomobject]$result | ConvertTo-Json -Compress -Depth 5
        [TerminalWindowInput]::PressKeys($handle, 27)
    } finally {
        if ($pixel) { $pixel.Dispose() }
        if (($builds.ContainsKey($Name) -or $profileDir) -and $process -and -not $process.HasExited) {
            if (-not $process.CloseMainWindow() -or -not $process.WaitForExit(5000)) { $process.Kill(); $process.WaitForExit() }
        } elseif ($window) {
            try {
                if ($window.Current.Name -eq $tag) {
                    $window.GetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern).Close()
                }
            } catch [System.Windows.Automation.ElementNotAvailableException] {}
        }
        if ($consoleProcess) { $consoleProcess.Dispose() }
        if ($process) { $process.Dispose() }
        if ($builds.ContainsKey($Name)) { Remove-TestWindowState $stage }
        if ($profileDir -and [IO.Directory]::Exists($profileDir)) {
            $owned = Get-Item -LiteralPath $profileDir
            if ($owned.Parent.FullName -eq $stage -and $owned.Name -eq $tag) {
                Remove-Item -LiteralPath $owned.FullName -Recurse -Force
            }
        }
        foreach ($file in @($ready, "$ready.new")) {
            if ([IO.File]::Exists($file)) { [IO.File]::Delete($file) }
        }
    }
}

try {
    foreach ($pair in 1..$Pairs) {
        $order = if ($pair % 2) { 'ztermy', $comparison } else { $comparison, 'ztermy' }
        foreach ($terminal in $order) { Compare-Window $terminal }
    }
} finally {
    [IO.Directory]::Delete($stage)
}
