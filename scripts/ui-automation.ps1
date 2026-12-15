Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$tree = [System.Windows.Automation.TreeScope]
$element = [System.Windows.Automation.AutomationElement]

function Remove-TestWindowState([string]$DataDirectory, [switch]$RemoveDirectory) {
    if (![IO.Directory]::Exists($DataDirectory)) { return }
    [IO.File]::Delete((Join-Path $DataDirectory 'window.json'))
    # Keep unexpected files visible as test failures.
    if ($RemoveDirectory) { [IO.Directory]::Delete($DataDirectory) }
}

function Named([string]$Name) {
    [System.Windows.Automation.PropertyCondition]::new($element::NameProperty, $Name)
}

function Wait-For([scriptblock]$Read, [string]$Description, [int]$Seconds = 12) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $interval = if ($Seconds -gt 20) { 250 } else { 40 }
    do {
        if ($process.HasExited) { throw "Application exited before $Description (code $($process.ExitCode))" }
        $result = & $Read
        if ($result) { return $result }
        Start-Sleep -Milliseconds $interval
    } while ($timer.Elapsed.TotalSeconds -lt $Seconds)
    $process.Refresh()
    throw "Timed out waiting for $Description (window '$($process.MainWindowTitle)', handle $($process.MainWindowHandle), responding $($process.Responding))"
}

function Button-Condition([string]$Name) {
    $role = [System.Windows.Automation.PropertyCondition]::new(
        $element::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
    [System.Windows.Automation.AndCondition]::new((Named $Name), $role)
}

function Wait-ForSshWindow {
    $ready = Button-Condition '连接'
    Wait-For {
        $process.Refresh()
        if ($process.MainWindowHandle -eq [IntPtr]::Zero) { return }
        $candidate = $element::FromHandle($process.MainWindowHandle)
        if ($candidate.Current.Name -eq 'ztermy' -and $candidate.FindFirst($tree::Descendants, $ready)) { $candidate }
    } 'an application window with its SSH form'
}

function Find-Control([string]$Name, [System.Windows.Automation.ControlType]$Type) {
    $role = [System.Windows.Automation.PropertyCondition]::new($element::ControlTypeProperty, $Type)
    $window.FindFirst($tree::Descendants, [System.Windows.Automation.AndCondition]::new((Named $Name), $role))
}

function Select-TabItem([string]$Name) {
    $select = Wait-For {
        $tab = Find-Control $Name ([System.Windows.Automation.ControlType]::TabItem)
        $pattern = $null
        if ($tab -and $tab.Current.IsEnabled -and
            $tab.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$pattern)) { $pattern }
    } "selectable tab $Name"
    $select.Select()
}

function Read-Field([string]$Name) {
    $field = Find-Control $Name ([System.Windows.Automation.ControlType]::Edit)
    $pattern = $null
    if ($field -and $field.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pattern)) {
        $pattern.Current.Value
    }
}

function Set-Field([string]$Name, [string]$Value) {
    $field = Wait-For { Find-Control $Name ([System.Windows.Automation.ControlType]::Edit) } "input $Name"
    $pattern = $null
    if (-not $field.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pattern)) {
        throw "Input '$Name' does not expose UI Automation ValuePattern"
    }
    $pattern.SetValue($Value)
}

function Find-Button([string]$Name) {
    $window.FindFirst($tree::Descendants, (Button-Condition $Name))
}

function Invoke-Button([string]$Name) {
    $invoke = Wait-For {
        $candidate = Find-Button $Name
        $pattern = $null
        if ($candidate -and $candidate.Current.IsEnabled -and -not $candidate.Current.IsOffscreen -and
            $candidate.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) { $pattern }
    } "$Name (visible and invokable)"
    $invoke.Invoke()
}

function Measure-IdleProcess([Diagnostics.Process]$TargetProcess, [switch]$Steady) {
    if ($Steady -and -not ('IdleCycles' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
public static class IdleCycles {
    [DllImport("kernel32.dll", SetLastError=true)]
    static extern bool QueryProcessCycleTime(IntPtr process, out ulong cycles);
    public static ulong Read(IntPtr process) {
        ulong cycles;
        if (!QueryProcessCycleTime(process, out cycles)) throw new Win32Exception();
        return cycles;
    }
}
'@
    }
    # Let the focused input reach its steady caret before the long sample.
    Start-Sleep -Milliseconds $(if ($Steady) { 6000 } else { 900 })
    $TargetProcess.Refresh()
    if ($Steady) { $cycles = [IdleCycles]::Read($TargetProcess.Handle) }
    $cpu = $TargetProcess.TotalProcessorTime
    $idle = [Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Seconds $(if ($Steady) { 16 } else { 3 })
    $TargetProcess.Refresh()
    $idle.Stop()
    $metrics = [ordered]@{
        private_mib = [math]::Round($TargetProcess.PrivateMemorySize64 / 1MB, 2)
        working_set_mib = [math]::Round($TargetProcess.WorkingSet64 / 1MB, 2)
        handles = $TargetProcess.HandleCount
        idle_cpu_one_core_pct = [math]::Round(100 * ($TargetProcess.TotalProcessorTime - $cpu).TotalSeconds / $idle.Elapsed.TotalSeconds, 2)
    }
    if ($Steady) {
        $delta = [IdleCycles]::Read($TargetProcess.Handle) - $cycles
        $metrics['million_cycles_per_second'] = [math]::Round($delta / 1e6 / $idle.Elapsed.TotalSeconds, 2)
    }
    $metrics
}

function Get-SampleStats([string]$Scenario, [string]$Action, [double[]]$Samples) {
    $ordered = @($Samples | Sort-Object)
    $middle = ($ordered.Count - 1) / 2
    [pscustomobject]@{
        scenario = $Scenario
        action = $Action
        samples_ms = $Samples
        p50_ms = [math]::Round(($ordered[[int][math]::Floor($middle)] + $ordered[[int][math]::Ceiling($middle)]) / 2, 2)
        p95_ms = $ordered[[int][math]::Ceiling(0.95 * $ordered.Count) - 1]
    }
}
