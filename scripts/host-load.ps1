#Requires -Version 5.1
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [ValidateRange(2, 2147483647)][int]$Count = 10000,
    [ValidateRange(1, 2147483647)][int]$Rounds = 25
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')

function Get-HostCondition([int]$Index) {
    Button-Condition ('发布 {0:D6} · ops@node{0:D6}.example.invalid' -f $Index)
}

function Wait-HostRow($Condition, [Diagnostics.Stopwatch]$Clock) {
    do {
        $row = $window.FindFirst($tree::Descendants, $Condition)
        if ($row -and $row.Current.IsEnabled -and !$row.Current.IsOffscreen) {
            return [math]::Round($Clock.Elapsed.TotalMilliseconds, 2)
        }
        if ($process.HasExited) { throw "Window exited during host lookup ($($process.ExitCode))" }
        [Threading.Thread]::Sleep(1)
    } while ($Clock.Elapsed.TotalSeconds -lt 12)
    $line = (Get-PSCallStack)[1].ScriptLineNumber
    throw "Expected host row not ready after 12 s (host-load.ps1:$line, save button present: $([bool](Find-Button '保存更改')))"
}

function Get-WindowMemory {
    Start-Sleep -Milliseconds 500
    $process.Refresh()
    [math]::Round($process.PrivateMemorySize64 / 1MB, 2)
}

function Get-PageSelector([string]$Name) {
    $tab = Find-Control $Name ([System.Windows.Automation.ControlType]::TabItem)
    $tab.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern)
}

$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Executable).ProviderPath)
$start.UseShellExecute = $false
$start.EnvironmentVariables['ZTERMY_TEST_ISOLATED_SHELLS'] = '1'
$stage = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ('ztermy-hosts-' + [guid]::NewGuid().ToString('N')))).FullName
$start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $stage
$catalog = Join-Path $stage 'connections.json'
$process = $null
try {
    $entries = for ($i = 0; $i -lt $Count; $i++) {
        @{ name = '发布 {0:D6}' -f $i; group = '机房 {0:D4}' -f [int][math]::Floor($i / 100)
           endpoint = @{ host = 'node{0:D6}.example.invalid' -f $i; port = 22; user = 'ops' }
           auth = @{ method = 'password' }; tags = @('Linux', ('rack{0:D2}' -f ($i % 20))) }
    }
    [IO.File]::WriteAllText($catalog, (@{ version = 1; connections = $entries } | ConvertTo-Json -Depth 5 -Compress))
    $first = Get-HostCondition 0
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $process = [Diagnostics.Process]::Start($start)
    while ($process.MainWindowHandle -eq [IntPtr]::Zero) {
        if ($process.HasExited -or $clock.Elapsed.TotalSeconds -ge 12) { throw 'Host window did not open' }
        [Threading.Thread]::Sleep(1)
        $process.Refresh()
    }
    $window = $element::FromHandle($process.MainWindowHandle)
    $startup = Wait-HostRow $first $clock

    $field = Find-Control '筛选已保存的连接' ([System.Windows.Automation.ControlType]::Edit)
    $edit = $field.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
    $stride = [int][math]::Ceiling($Count / 3)
    $search = for ($i = 1; $i -le $Rounds + 3; $i++) {
        if ($i -eq 4) { $cpu = $process.TotalProcessorTime }
        $index = ($i * $stride) % $Count
        $query = '发布 #linux #rack{0:D2} node{1:D6}' -f ($index % 20), $index
        $target = Get-HostCondition $index
        $clock.Restart()
        $edit.SetValue($query)
        $elapsed = Wait-HostRow $target $clock
        if ($i -eq 1) { $firstQuery = $elapsed }
        if ($i -gt 3) { $elapsed }
    }
    $searchCpu = ($process.TotalProcessorTime - $cpu).TotalMilliseconds

    # Distinct rows make the destination observable even when the tab title is already painted.
    $last = Get-HostCondition ($Count - 1)
    $clock.Restart()
    $edit.SetValue(('node{0:D6} #Linux' -f ($Count - 1)))
    $null = Wait-HostRow $last $clock
    $baseline = Get-WindowMemory
    $open = for ($i = 0; $i -lt 5; $i++) {
        $newTab = (Find-Button '新建标签页').GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
        $clock.Restart()
        $newTab.Invoke()
        Wait-HostRow $first $clock
        $original = Get-PageSelector '新建连接'
        $clock.Restart()
        $original.Select()
        $null = Wait-HostRow $last $clock
    }
    $sixPages = Get-WindowMemory
    $cpu = $process.TotalProcessorTime
    $back = for ($i = 0; $i -lt $Rounds; $i++) {
        $second = Get-PageSelector '新建连接 · 2'
        $clock.Restart()
        $second.Select()
        $null = Wait-HostRow $first $clock
        $original = Get-PageSelector '新建连接'
        $clock.Restart()
        $original.Select()
        Wait-HostRow $last $clock
    }
    $switchCpu = ($process.TotalProcessorTime - $cpu).TotalMilliseconds
    $after = Get-WindowMemory

    $index = $Count - 1
    $renamed = Button-Condition ('更新 · ops@node{0:D6}.example.invalid' -f $index)
    Invoke-Button ('编辑 发布 {0:D6} · ops@node{0:D6}.example.invalid' -f $index)
    $null = Wait-For { Find-Button '保存更改' } 'saved host editor'
    Set-Field '连接名称' '更新'
    $clock.Restart()
    Invoke-Button '保存更改'
    $save = Wait-HostRow $renamed $clock
    Select-TabItem '新建连接 · 2'
    $clock.Restart()
    $null = Wait-HostRow $first $clock
    Set-Field '筛选已保存的连接' '更新 #linux'
    $clock.Restart()
    $null = Wait-HostRow $renamed $clock
    if (!$process.CloseMainWindow() -or !$process.WaitForExit(5000) -or $process.ExitCode -ne 0) {
        throw 'Host window did not exit cleanly'
    }
    [ordered]@{
        hosts = $Count; startup_ms = $startup; first_query_ms = $firstQuery; save_ms = $save
        one_page_mib = $baseline; six_pages_mib = $sixPages; after_switch_mib = $after
        extra_pages_mib = [math]::Round($sixPages - $baseline, 2)
        cpu_ms_per_query = [math]::Round($searchCpu / $Rounds, 2)
        cpu_ms_per_switch = [math]::Round($switchCpu / (2 * $Rounds), 2)
        search = Get-SampleStats 'hosts' 'tag_query' $search
        open = Get-SampleStats 'hosts' 'new_tab' $open
        back = Get-SampleStats 'hosts' 'return_to_filter' $back
    } | ConvertTo-Json -Depth 4 -Compress
} finally {
    if ($process) {
        if (!$process.HasExited) { $process.Kill(); $process.WaitForExit() }
        $process.Dispose()
    }
    [IO.File]::Delete($catalog)
    [IO.File]::Delete((Join-Path $stage 'connections.lock'))
    Remove-TestWindowState $stage -RemoveDirectory
}
