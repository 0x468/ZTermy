#Requires -Version 5.1
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Executable, [switch]$Measure)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')
. (Join-Path $PSScriptRoot 'terminal-input.ps1')
. (Join-Path $PSScriptRoot 'split-input.ps1')
. (Join-Path $PSScriptRoot 'terminal-find.ps1')

function Measure-HistoryFind {
    $closed = Measure-IdleProcess $process
    Invoke-Button '查找终端内容'
    $field = Wait-FindField
    $edit = $field.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
    $queries = @(
        @{ name = 'one_match'; query = 'TRACE-8000'; status = '1 / 1' },
        @{ name = 'every_row'; query = 'TRACE-'; status = '8000 / 8000' },
        @{ name = 'type_suffix'; suffix = '4000'; status = '1 / 1' },
        @{ name = 'no_match'; query = 'only-in-another-log'; status = '无匹配' })
    foreach ($query in $queries) { $query.times = [Collections.Generic.List[double]]::new() }
    foreach ($iteration in 0..20) {
        foreach ($query in $queries) {
            $ready = Named $query.status
            $clock = [Diagnostics.Stopwatch]::StartNew()
            if ($query.suffix) {
                [TerminalWindowInput]::Key($handle, 0x23, 0x4F)
                [TerminalWindowInput]::Text($handle, $query.suffix)
            } else {
                $edit.SetValue($query.query)
            }
            while (!$window.FindFirst($tree::Descendants, $ready)) {
                if ($clock.Elapsed.TotalSeconds -ge 5) { throw "Search did not reach $($query.status)" }
                [Threading.Thread]::Sleep(1)
            }
            if ($iteration) { $query.times.Add([math]::Round($clock.Elapsed.TotalMilliseconds, 2)) }
            if ($query.suffix) { $null = Wait-Text '(?m)^TRACE-4000\b' }
        }
    }
    foreach ($query in $queries) {
        Get-SampleStats '8000_rows' $query.name $query.times.ToArray() | ConvertTo-Json -Compress
    }
    $edit.SetValue('TRACE-')
    $null = Wait-For { $next = Find-Button '下一个匹配'; $next -and $next.Current.IsEnabled } 'populated search index'
    $opened = Measure-IdleProcess $process
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    $after = Measure-IdleProcess $process
    [pscustomobject]@{ before = $closed; open = $opened; after = $after } | ConvertTo-Json -Depth 3 -Compress
    Send-Line 'echo SEARCH-MEASURE-%PROCESSOR_ARCHITECTURE%'
    $null = Wait-Text '(?m)^SEARCH-MEASURE-AMD64\s*$'
}

function Get-HistoryBar {
    $bar = Wait-For { Find-Control '终端历史位置' ([System.Windows.Automation.ControlType]::Slider) } 'terminal history position'
    $bar.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern)
}

function Test-HistoryReview {
    [TerminalWindowInput]::Text($handle, 'echo DRAFT-')
    $null = Wait-Text 'echo DRAFT-\s*$'
    $bar = Find-Control '终端历史位置' ([System.Windows.Automation.ControlType]::Slider)
    $r = $bar.Current.BoundingRectangle
    $x = [int]($r.Left + $r.Width / 2)
    $middle = [int]($r.Top + $r.Height / 2)
    [TerminalWindowInput]::MovePointer($handle, $x, [int]($r.Bottom - $r.Width))
    [TerminalWindowInput]::LeftButton($true)
    try {
        [TerminalWindowInput]::MovePointer($handle, $x, $middle)
        $line = Wait-Text '\ATRACE-([345]\d{3})\b'
    } finally { [TerminalWindowInput]::LeftButton($false) }
    [TerminalWindowInput]::Chord($handle, @(17,16,36))
    $null = Wait-Text '(?m)^FIND-EARLY Signal\[42\]\s*$'
    [TerminalWindowInput]::Chord($handle, @(17,16,34))
    $page = Wait-Text '\ATRACE-(\d+)\b'
    [TerminalWindowInput]::Chord($handle, @(17,16,33))
    $null = Wait-Text '(?m)^FIND-EARLY Signal\[42\]\s*$'
    [TerminalWindowInput]::Chord($handle, @(17,16,35))
    $null = Wait-Text 'echo DRAFT-\s*$'
    [TerminalWindowInput]::Chord($handle, @(17,16,36))
    $null = Wait-Text '(?m)^FIND-EARLY Signal\[42\]\s*$'
    Send-Line '%PROCESSOR_ARCHITECTURE%'
    $null = Wait-Text "(?m)^DRAFT-AMD64\s+^$cmdPrompt\z"
    "PASS scrollbar drag reached TRACE-$($line.Groups[1]), keyboard paged to TRACE-$($page.Groups[1]) and resumed the CMD draft"
}

function Test-NarrowFind {
    $frame = $window.Current.BoundingRectangle
    $terminal = $window.FindFirst($tree::Descendants, (Named '终端'))
    $original = $terminal.Current.BoundingRectangle
    $scale = [TerminalWindowInput]::GetDpiForWindow($handle) / 96
    [TerminalWindowInput]::Resize($handle, [int](470 * $scale), $frame.Height)
    $null = Wait-For { $terminal.Current.BoundingRectangle.Width -lt $original.Width } 'narrow terminal'
    Click-VisibleButton '查找终端内容'
    $field = Wait-FindField
    [TerminalWindowInput]::Text($handle, 'TRACE-')
    Wait-FindCount '8000 / 8000'
    # Both ends of the floating bar must stay within the resized terminal.
    $viewport = $terminal.Current.BoundingRectangle
    $inputBox = $field.Current.BoundingRectangle
    $grip = $window.FindFirst($tree::Descendants, (Named '移动查找栏')).Current.BoundingRectangle
    $close = (Find-Button '关闭查找').Current.BoundingRectangle
    if ($inputBox.Width -lt 72 * $scale -or !$viewport.Contains($grip) -or !$viewport.Contains($close)) {
        throw "Narrow search clipped the query or escaped the viewport ($inputBox, $grip, $close in $viewport)"
    }
    Click-VisibleButton '上一个匹配'
    Wait-FindCount '7999 / 8000'
    Click-VisibleButton '下一个匹配'
    Wait-FindCount '8000 / 8000'
    $bar = Get-HistoryBar
    $bar.SetValue(4000)
    $held = (Wait-Text '\ATRACE-[34]\d{3}\b').Value
    [TerminalWindowInput]::Resize($handle, $frame.Width, $frame.Height)
    $null = Wait-For { $terminal.Current.BoundingRectangle -eq $original } 'terminal restored while reading'
    # A stale viewport can look correct until the delayed search refresh runs.
    Start-Sleep -Milliseconds 300
    if ((Read-Terminal) -notmatch "(?m)^$held\b") { throw "Restoring the window left $held to reveal the match" }
    [TerminalWindowInput]::PressKeys($handle, 13)
    Wait-FindCount '1 / 8000'
    $null = Wait-Text '(?m)^TRACE-1\b'
    Click-VisibleButton '上一个匹配'
    Wait-FindCount '8000 / 8000'
    $null = Wait-Text '(?m)^TRACE-8000\b'
    Click-VisibleButton '关闭查找'
    Focus-Terminal
    "PASS narrow four-digit count, held $held during resize, then wrapped both ways and resumed the terminal"
}

function Test-TabSwitcher {
    [TerminalWindowInput]::Chord($handle, @(17,16,80))
    $null = Wait-TabSwitcher
    [TerminalWindowInput]::TypeAndConfirm($handle, 'signal[42]')
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '没有匹配的标签页')) } 'no match for text only in history'
    [TerminalWindowInput]::PressKeys($handle, @(27,27))
    $null = Wait-FindField

    $rect = (Find-Button '切换标签页').Current.BoundingRectangle
    $x = [int]($rect.Left + $rect.Width / 2)
    $y = [int]($rect.Top + $rect.Height / 2)
    [TerminalWindowInput]::Pointer($handle,0x0201,$x,$y,1)
    [TerminalWindowInput]::Pointer($handle,0x0202,$x,$y,0)
    $null = Wait-TabSwitcher
    [TerminalWindowInput]::PressKeys($handle,27)
    $null = Wait-FindField
    Wait-FindCount '2 / 2'

    [TerminalWindowInput]::Chord($handle, @(17,16,80))
    $null = Wait-TabSwitcher
    [TerminalWindowInput]::TypeAndConfirm($handle, 'PwSh')
    Wait-Tab 'PowerShell'
    Focus-Terminal
    Send-Line "'SWITCH-' + 'READY'"
    $null = Wait-Text '(?m)^SWITCH-READY\s*$'
    [TerminalWindowInput]::Chord($handle, @(17,16,80))
    $null = Wait-TabSwitcher
    [TerminalWindowInput]::TypeAndConfirm($handle, '找不到的会话')
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '没有匹配的标签页')) } 'empty results before clearing'
    [TerminalWindowInput]::PressKeys($handle, @(27,38,13))
    Wait-Tab '命令提示符'
    $null = Wait-FindField
    Wait-FindCount '2 / 2'

    [TerminalWindowInput]::Chord($handle, @(17,16,80))
    $null = Wait-TabSwitcher
    [TerminalWindowInput]::TypeAndConfirm($handle, 'cmd pwsh')
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '没有匹配的标签页')) } 'empty results before replacement'
    [TerminalWindowInput]::Chord($handle, @(17,65))
    [TerminalWindowInput]::TypeAndConfirm($handle, '  PwSh  shell ')
    Wait-Tab 'PowerShell'
    Focus-Terminal
    [TerminalWindowInput]::Chord($handle, @(17,16,80))
    $null = Wait-TabSwitcher
    [TerminalWindowInput]::PressKeys($handle, @(38,13))
    $null = Wait-FindField
    Wait-FindCount '2 / 2'
    'PASS tab search excludes terminal output, confirms immediately and navigates from the active Shell after clearing'
}

function Test-TabSwitcherDuringLogin {
    $server = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    $server.Start()
    try {
        $port = $server.LocalEndpoint.Port
        [TerminalWindowInput]::Resize($handle, 455, 420)
        Invoke-Button '新建标签页'
        Set-Field '主机' '127.0.0.1'
        Set-Field '端口' "$port"
        Set-Field '用户名' 'tab-test'
        $field = Find-Control '密码' ([System.Windows.Automation.ControlType]::Edit)
        $field.SetFocus()
        $null = Wait-For { $field.Current.HasKeyboardFocus } 'test login input'
        [TerminalWindowInput]::Text($handle, 'unused')
        Click-VisibleButton '连接'
        $null = Wait-For { $server.Pending() } 'loopback connection'
        Invoke-Button '新建标签页'
        Wait-Tab '新建连接 · 3'
        Invoke-Button '关闭标签页'
        Wait-Tab "tab-test@127.0.0.1:$port"
        [TerminalWindowInput]::Chord($handle, @(17,16,80))
        $null = Wait-TabSwitcher
        [TerminalWindowInput]::Text($handle, "127.0.0.1:$port")
        $null = Wait-For {
            Find-Control "tab-test@127.0.0.1:$port" ([System.Windows.Automation.ControlType]::ListItem)
        } 'connecting session in tab search'
        $server.AcceptTcpClient().Dispose()
        $null = Wait-For { Find-Button '连接' } 'login failure'
        $null = Wait-TabSwitcher
        [TerminalWindowInput]::PressKeys($handle, @(27,27))
        $null = Wait-For {
            (Find-Control '密码' ([System.Windows.Automation.ControlType]::Edit)).Current.HasKeyboardFocus
        } 'login retry input after dismissal'
        Wait-Tab '新建连接 · 2'
        Click-VisibleButton '连接'
        $null = Wait-For { $server.Pending() } 'retry after a failed handshake'
        $null = Wait-For { (Find-Button '取消').Current.HasKeyboardFocus } 'keyboard cancellation while connecting'
        [TerminalWindowInput]::Enter($handle)
        $null = Wait-For { Find-Button '连接' } 'return to login after cancellation'
        Wait-Tab '新建连接 · 2'
        'PASS tab number survives failed login and cancellation, search keeps focus, retry fits the minimum window'
    } finally { $server.Stop() }
}

function Test-LiveFind {
    $producer = Join-Path $stage 'live.ps1'
    $signal = 'Local\ztermy-find-' + [guid]::NewGuid().ToString('N')
    $gate = [Threading.EventWaitHandle]::new($false, [Threading.EventResetMode]::AutoReset, $signal)
    try {
        [IO.File]::WriteAllLines($producer, @(
            'param($signal)', '$gate = [Threading.EventWaitHandle]::OpenExisting($signal)',
            "'LIVE-ORIGINAL watch[7]'", '1..180 | ForEach-Object { "BEFORE-$_" }', "'LIVE-WAIT'",
            'if (!$gate.WaitOne(30000)) { return }', '1..80 | ForEach-Object { "APPEND-$_" }',
            'if (!$gate.WaitOne(30000)) { return }', "'LIVE-NEXT-A watch[7]'", "'LIVE-NEXT-B watch[7]'",
            '1..150 | ForEach-Object { "AFTER-$_" }', "'LIVE-DONE'", '$gate.Dispose()'))
        Send-Line ("& '" + $producer.Replace("'", "''") + "' '$signal'")
        $null = Wait-Text '(?m)^LIVE-WAIT\s*$'
        $range = Get-HistoryBar
        $maximum = $range.Current.Maximum
        $target = [math]::Floor($maximum / 2)
        $range.SetValue($target)
        $null = Wait-For { $range.Current.Value -eq $target } 'requested history position'
        $held = (Wait-Text '\ABEFORE-\d+').Value
        $null = $gate.Set()
        $null = Wait-For { $range.Current.Maximum -ge $maximum + 80 } 'new history while reading older output'
        if ((Read-Terminal) -notmatch "\A$held\b") { throw "New output moved the view away from $held" }
        [TerminalWindowInput]::Chord($handle, @(17,16,35))
        $null = Wait-Text '(?m)^APPEND-80\s*$'
        Invoke-Button '查找终端内容'
        $null = Wait-FindField
        Set-Field '查找终端内容' 'watch[7]'
        Wait-FindCount '1 / 1'
        $null = Wait-Text '(?m)^LIVE-ORIGINAL watch\[7\]\s*$'
        $null = $gate.Set()
        Wait-FindCount '1 / 3'
        $null = Wait-Text '(?m)^LIVE-ORIGINAL watch\[7\]\s*$'
        [TerminalWindowInput]::PressKeys($handle, 13)
        Wait-FindCount '2 / 3'
        $null = Wait-Text '(?m)^LIVE-NEXT-A watch\[7\]\s*$'
        [TerminalWindowInput]::Resize($handle, 580, 510)
        $null = Wait-For { $window.Current.BoundingRectangle.Width -lt 640 } 'narrow search window'
        # Navigate once after reflow so a pre-resize status cannot satisfy the check.
        [TerminalWindowInput]::PressKeys($handle, 13)
        Wait-FindCount '3 / 3'
        $null = Wait-Text '(?m)^LIVE-NEXT-B watch\[7\]\s*$'
        [TerminalWindowInput]::PressKeys($handle, 27)
        Focus-Terminal
        Send-Line "'FIND-' + 'REOPENED'"
        $null = Wait-Text '(?m)^FIND-REOPENED\s*$'
        [TerminalWindowInput]::Chord($handle, @(17,16,114))
        $null = Wait-FindField
        Set-Field '查找终端内容' 'FIND-REOPENED'
        Wait-FindCount '1 / 1'
        [TerminalWindowInput]::PressKeys($handle, 27)
        Focus-Terminal
        'PASS selected result during live output, reflow and reopening search after new output'
    } finally { $gate.Dispose() }
}

$stage = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ('ztermy-find-' + [guid]::NewGuid().ToString('N')))).FullName
try {
    $batch = Join-Path $stage 'output.cmd'
    [IO.File]::WriteAllLines($batch, @(
        '@echo off', 'echo FIND-EARLY Signal[42]', 'for /L %%i in (1,1,8000) do echo TRACE-%%i',
        'echo FIND-LATE SIGNAL[42]', 'echo craven ravens Raven raven',
        'for /L %%i in (1,1,120) do echo TAIL-%%i', 'echo FIND-READY'))
    $start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Executable).ProviderPath)
    $start.UseShellExecute = $false
    $start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $stage
    $start.EnvironmentVariables['ZTERMY_TEST_ISOLATED_SHELLS'] = '1'
    # A 28-column prompt makes stale cells visible when a shorter line replaces it.
    $start.EnvironmentVariables['PROMPT'] = 'T-0123456789-abcdefghijklmn$G'
    $cmdPrompt = $start.EnvironmentVariables['PROMPT'].Replace('$G', '>')
    $process = [Diagnostics.Process]::Start($start)
    try {
        $window = Wait-ForSshWindow
        $handle = [IntPtr]$window.Current.NativeWindowHandle
        Select-Shell '命令提示符'
        $null = Wait-Text '>\s*$'
        Send-Line ('call "' + $batch + '"')
        $null = Wait-Text '(?m)^FIND-READY\s*$'
        if ($Measure) { Measure-HistoryFind }
        Test-HistoryReview
        Test-FloatingFind
        Test-NarrowFind
        # Start after both markers, then finish this draft after navigating the results.
        [TerminalWindowInput]::Text($handle, 'echo BACK-')
        $null = Wait-Text 'echo BACK-\s*$'
        Test-TerminalFindNavigation
        Send-Line '%PROCESSOR_ARCHITECTURE%'
        $null = Wait-Text "(?m)^BACK-AMD64\s+^$cmdPrompt\z"
        $rows = (Read-Terminal) -split '\r?\n'
        $draft = "${cmdPrompt}echo DRAFT-%PROCESSOR_ARCHITECTURE%"
        $back = "${cmdPrompt}echo BACK-%PROCESSOR_ARCHITECTURE%"
        foreach ($row in $draft, 'DRAFT-AMD64', $back, 'BACK-AMD64', $cmdPrompt) {
            if (@($rows -ceq $row).Count -ne 1) { throw "Expected exactly one intact '$row' row after resizing CMD" }
        }

        Invoke-Button '查找终端内容'
        $null = Wait-FindField
        Set-Field '查找终端内容' 'signal[42]'
        Wait-FindCount '2 / 2'
        Select-Shell 'PowerShell'
        $null = Wait-Text '>\s*$'
        if (Find-Control '查找终端内容' ([System.Windows.Automation.ControlType]::Edit)) { throw 'Search leaked into a new tab' }
        Invoke-Button '查找终端内容'
        $null = Wait-FindField
        Set-Field '查找终端内容' 'signal[42]'
        Wait-FindCount '无匹配'
        [TerminalWindowInput]::PressKeys($handle, 27)
        Focus-Terminal
        Test-LiveFind
        [TerminalWindowInput]::Chord($handle, @(17,16,9))
        $null = Wait-FindField
        Wait-FindCount '2 / 2'
        Test-TabSwitcher
        $null = Wait-Text '(?m)^FIND-LATE SIGNAL\[42\]\s*$'
        [TerminalWindowInput]::PressKeys($handle, 27)
        Focus-Terminal
        Send-Line 'exit /b 17'
        $null = Wait-For { Find-Button '重新打开' } 'exited shell retained'
        Invoke-Button '查找终端内容'
        $null = Wait-FindField
        Set-Field '查找终端内容' 'signal[42]'
        Wait-FindCount '2 / 2'
        Invoke-Button '上一个匹配'
        $null = Wait-Text '(?m)^FIND-EARLY Signal\[42\]\s*$'
        'PASS 8,000 lines, literal search, keyboard and button navigation, focus, tab isolation, and exited shell'
        Test-TabSwitcherDuringLogin
    } finally {
        if (!$process.HasExited -and (!$process.CloseMainWindow() -or !$process.WaitForExit(5000))) {
            $process.Kill()
            $process.WaitForExit()
        }
        $process.Dispose()
    }
} finally {
    $owned = Get-Item -LiteralPath $stage
    if ($owned.Parent.FullName -eq [IO.Path]::GetTempPath().TrimEnd('\') -and $owned.Name.StartsWith('ztermy-find-')) {
        Remove-Item -LiteralPath $owned.FullName -Recurse -Force
    }
}
