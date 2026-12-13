function Edit-SessionName {
    [TerminalWindowInput]::Chord($handle, [int[]](17,16,82))
    Wait-For {
        $field = Find-Control '标签页名称' ([System.Windows.Automation.ControlType]::Edit)
        if ($field -and $field.Current.HasKeyboardFocus) { $field }
    } 'focused inline tab name'
}

function Open-TabMenu([string]$Name) {
    Invoke-ControlRightClick (Find-Tab $Name)
    $null = Wait-For { Find-Control '重命名标签页' ([System.Windows.Automation.ControlType]::MenuItem) } 'tab context menu'
}

function Invoke-TabMenuItem([string]$Name, [string]$Item) {
    Open-TabMenu $Name
    Click-VisibleControl (Wait-For { Find-Control $Item ([System.Windows.Automation.ControlType]::MenuItem) } "tab command $Item")
}

function Wait-VisibleTabs([string[]]$Names) {
    # UIA also returns tabs scrolled behind the toolbar buttons.
    $null = Wait-For {
        $left = $window.Current.BoundingRectangle.Left
        $right = (Find-Button '查找终端内容').Current.BoundingRectangle.Left
        foreach ($name in $Names) {
            $r = (Find-Tab $name).Current.BoundingRectangle
            if (!$r -or $r.Width -le 0 -or $r.Left -lt $left -or $r.Right -gt $right) { return }
            $left = $r.Right
        }
        $true
    } "fully visible tabs in order: $($Names -join ', ')"
}

function Close-AdjacentTabs([string]$First, [string]$Second) {
    $r = (Find-Tab $First).Current.BoundingRectangle
    [TerminalWindowInput]::MovePointer($handle, [int]($r.Left + $r.Width / 2), [int]($r.Top + $r.Height / 2))
    $button = Wait-For { Find-Button "关闭 $First" } 'background close button'
    Assert-VisibleControl $button
    $pos = $button.Current.BoundingRectangle
    $x = [int]($pos.Left + $pos.Width / 2)
    $y = [int]($pos.Top + $pos.Height / 2)
    [TerminalWindowInput]::MovePointer($handle, $x, $y)
    [TerminalWindowInput]::LeftButton($true)
    try {
        # A slight movement during the press must not activate or drag the tab.
        $x++
        [TerminalWindowInput]::MovePointer($handle, $x, $y)
        Start-Sleep -Milliseconds 100
    } finally { [TerminalWindowInput]::LeftButton($false) }
    $null = Wait-For {
        $next = (Find-Button "关闭 $Second").Current.BoundingRectangle
        $next -and $next.Contains($x, $y)
    } 'next close button under the stationary pointer'
    [TerminalWindowInput]::LeftButton($true)
    [TerminalWindowInput]::LeftButton($false)
    $null = Wait-For { !(Find-Tab $Second) -and !(Find-Tab $First) } 'both background tabs closed'
    [TerminalWindowInput]::MovePointer($handle, $x, ($y + 100))
}

function Test-TabLayout {
    $frame = $window.Current.BoundingRectangle
    foreach ($number in 4, 5) {
        [TerminalWindowInput]::Chord($handle, @(17,16,68))
        Wait-Tab "PowerShell · $number"
        $null = Wait-Text '>\s*$'
    }
    $tabs = @('新建连接', 'PowerShell', 'PowerShell · 2', 'PowerShell · 3', 'PowerShell · 4', 'PowerShell · 5')
    Wait-VisibleTabs $tabs

    Open-TabMenu 'PowerShell'
    [TerminalWindowInput]::PressKeys($handle, @(40,13))
    Set-Field '标签页名称' '待撤销'
    $scale = [TerminalWindowInput]::GetDpiForWindow($handle) / 96
    [TerminalWindowInput]::Resize($handle, [int](470 * $scale), [int](510 * $scale))
    $null = Wait-For { $window.Current.BoundingRectangle.Width -lt $frame.Width } 'narrow tab strip'
    Wait-VisibleTabs 'PowerShell'
    $editor = Find-Control '标签页名称' ([System.Windows.Automation.ControlType]::Edit)
    Assert-VisibleControl $editor
    if (!$editor.Current.HasKeyboardFocus) { throw 'Resizing lost the background tab editor' }
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    Wait-Tab 'PowerShell · 5'
    Wait-VisibleTabs @('PowerShell · 4', 'PowerShell · 5')

    $tail = (Find-Tab 'PowerShell · 5').Current.BoundingRectangle
    $x = $tail.Left + $tail.Width / 2
    $y = $tail.Top + $tail.Height / 2
    [TerminalWindowInput]::MovePointer($handle, $x, $y)
    [TerminalWindowInput]::Pointer($handle, 0x020A, $x, $y, (120 -shl 16))
    $null = Wait-For {
        (Find-Tab 'PowerShell · 5').Current.BoundingRectangle.Left -gt $tail.Left
    } 'wheel revealed earlier tabs without a click'
    Wait-Tab 'PowerShell · 5'
    [TerminalWindowInput]::Pointer($handle, 0x020A, $x, $y, (-120 -shl 16))
    $null = Wait-For {
        [Math]::Abs((Find-Tab 'PowerShell · 5').Current.BoundingRectangle.Left - $tail.Left) -le 1
    } 'reverse wheel restored the end of the strip'
    Wait-Tab 'PowerShell · 5'
    Focus-Terminal

    [TerminalWindowInput]::Chord($handle, @(17,16,114))
    $field = Wait-FindField
    Assert-VisibleControl $field
    $null = Wait-For {
        $close = (Find-Button '关闭标签页').Current.BoundingRectangle
        $close.Left -gt $window.Current.BoundingRectangle.Left -and
            $close.Bottom -le $field.Current.BoundingRectangle.Top
    } 'active tab close button above the floating search'
    Wait-VisibleTabs @('PowerShell · 4', 'PowerShell · 5')
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal

    # Resize with the current task away from either end of the scroll range.
    foreach ($number in 4, 3, 2) {
        [TerminalWindowInput]::Chord($handle, @(17,16,9))
        Wait-Tab "PowerShell · $number"
    }
    [TerminalWindowInput]::Chord($handle, @(17,9))
    Wait-Tab 'PowerShell · 3'
    Wait-VisibleTabs $tabs[2..3]
    [TerminalWindowInput]::Resize($handle, [int](566 * $scale), $frame.Height)
    Wait-VisibleTabs $tabs[2..4]
    [TerminalWindowInput]::Resize($handle, $frame.Width, $frame.Height)
    Wait-VisibleTabs $tabs

    $r = (Find-Tab 'PowerShell · 4').Current.BoundingRectangle
    Close-AdjacentTabs 'PowerShell · 4' 'PowerShell · 5'
    Wait-Tab 'PowerShell · 3'
    $null = Wait-For { (Find-Tab 'PowerShell · 3').Current.BoundingRectangle.Width -gt $r.Width } 'tab width restored on pointer exit'
    Wait-VisibleTabs $tabs[0..3]
    Focus-Terminal
    Write-Output 'PASS six tabs, background rename, scrolling without selection, narrow search and two background closes at the same point'
}

function Test-TabReorder {
    $background = (Find-Tab 'PowerShell · 2').Current.BoundingRectangle
    $active = (Find-Tab 'PowerShell · 3').Current.BoundingRectangle
    $y = [int]($background.Top + $background.Height / 2)
    [TerminalWindowInput]::MovePointer($handle, [int]($background.Left + $background.Width / 2), $y)
    [TerminalWindowInput]::LeftButton($true)
    try {
        foreach ($x in ($background.Left + $background.Width * 0.65), $active.Left, ($active.Left + $active.Width * 0.7)) {
            [TerminalWindowInput]::MovePointer($handle, [int]$x, $y)
            Start-Sleep -Milliseconds 25
        }
    } finally {
        [TerminalWindowInput]::LeftButton($false)
    }
    $null = Wait-For {
        (Find-Tab 'PowerShell · 3').Current.BoundingRectangle.Left -lt (Find-Tab 'PowerShell · 2').Current.BoundingRectangle.Left
    } 'background tab dropped after the active tab'
    Wait-Tab 'PowerShell · 3'
    Focus-Terminal
    [TerminalWindowInput]::Chord($handle, @(17,18,16,39))
    $null = Wait-For {
        (Find-Tab 'PowerShell · 2').Current.BoundingRectangle.Left -lt (Find-Tab 'PowerShell · 3').Current.BoundingRectangle.Left
    } 'Ctrl+Alt+Shift+Right moved the active tab back'
    Wait-Tab 'PowerShell · 3'
    Focus-Terminal
}

function Test-LocalTabTargets([string]$Original) {
    Select-Shell 'PowerShell' 'PowerShell · 2'
    $null = Wait-Text '>\s*$'
    Send-Line '"BACKGROUND-$PID"'
    $pid2 = (Wait-Text '(?m)^BACKGROUND-(\d+)\s*$').Groups[1].Value
    $background = [Diagnostics.Process]::GetProcessById([int]$pid2)
    try {
        $null = $background.Handle
        [TerminalWindowInput]::Chord($handle, @(17,16,68))
        Wait-Tab 'PowerShell · 3'
        $null = Wait-Text '>\s*$'
        Test-TabLayout
        [TerminalWindowInput]::Text($handle, '"DRAFT-')
        $null = Wait-Text 'DRAFT-\s*$'
        Test-TabReorder
        $r = (Find-Tab 'PowerShell · 2').Current.BoundingRectangle
        [TerminalWindowInput]::MovePointer($handle, [int]($r.Left + $r.Width / 2), [int]($r.Top + $r.Height / 2))
        Click-VisibleButton '关闭 PowerShell · 2'
        $null = Wait-For { !(Find-Tab 'PowerShell · 2') } 'second shell closed by its own button'
        if (!$background.WaitForExit(5000)) { throw 'Background close left its process running' }
    } finally { $background.Dispose() }
    Wait-Tab 'PowerShell · 3'
    Focus-Terminal
    Send-Line '$PID"'
    $pid3 = (Wait-Text '(?m)^DRAFT-(\d+)\s*$').Groups[1].Value
    if ($pid3 -in $Original, $pid2) { throw 'Closing the middle tab redirected input' }
    if ($window.Current.Name -ne 'PowerShell · 3 — ztermy') { throw 'Active tab was renumbered' }

    Select-Shell 'PowerShell' 'PowerShell · 4'
    $null = Wait-Text '>\s*$'
    Select-TabItem 'PowerShell · 3'
    Wait-Tab 'PowerShell · 3'
    $r = (Find-Tab 'PowerShell · 4').Current.BoundingRectangle
    $x = [int]($r.Left + $r.Width / 2)
    $y = [int]($r.Top + $r.Height / 2)
    [TerminalWindowInput]::Pointer($handle, 0x0207, $x, $y, 16)
    [TerminalWindowInput]::Pointer($handle, 0x0208, $x, $y, 0)
    $null = Wait-For { !(Find-Tab 'PowerShell · 4') } 'middle click closed the fourth shell'
    Wait-Tab 'PowerShell · 3'
    Focus-Terminal
    [TerminalWindowInput]::Chord($handle, @(17,16,80))
    $null = Wait-TabSwitcher
    $null = Wait-For { Find-Control 'PowerShell · 3' ([System.Windows.Automation.ControlType]::ListItem) } 'stable switcher number'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    Select-TabItem 'PowerShell'
    Wait-Tab 'PowerShell'
    [TerminalWindowInput]::Chord($handle, @(17,16,114))
    $null = Wait-FindField
    Invoke-TabMenuItem 'PowerShell · 3' '关闭全部标签页'
    Invoke-Button '取消'
    $null = Wait-For { !(Find-Button '全部关闭') -and (Find-Tab '新建连接') -and (Find-Tab 'PowerShell · 3') } 'cancelled close all'
    $null = Wait-FindField
    Invoke-TabMenuItem 'PowerShell · 3' '关闭标签页'
    $null = Wait-For { !(Find-Tab 'PowerShell · 3') } 'context menu closed the inactive shell'
    $null = Wait-FindField
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    Send-Line '"RETURN-$PID"'
    $null = Wait-Text "(?m)^RETURN-$Original\s*$"

    foreach ($number in 2..4) {
        Invoke-Button '新建标签页'
        Wait-Tab "新建连接 · $number"
    }
    Switch-Tab '新建连接'
    Invoke-TabMenuItem '新建连接 · 2' '关闭右侧标签页'
    Invoke-Button '全部关闭'
    $null = Wait-For {
        !(Find-Tab '新建连接 · 3') -and !(Find-Tab '新建连接 · 4') -and (Find-Tab '新建连接 · 2') -and (Find-Tab 'PowerShell')
    } 'only tabs to the right of the background target closed'
    Wait-Tab '新建连接'
    Invoke-TabMenuItem '新建连接 · 2' '关闭标签页'
    $null = Wait-For { !(Find-Tab '新建连接 · 2') } 'closed second form from tab menu'
    $null = Wait-For {
        (Find-Control '主机' ([System.Windows.Automation.ControlType]::Edit)).Current.HasKeyboardFocus
    } 'original connection field focus'
    Switch-Tab 'PowerShell'
    Focus-Terminal
    Write-Output 'PASS numbered tabs, drag and keyboard reorder, targeted close by button, middle click and menu, active draft, process, search and form focus'
}

function Read-ShellIdentity {
    Send-Line 'printf "SHELL-%s %s %s %s %s\n" ID "$SSH_CLIENT" "$(tty)" "$TERM" "$(locale charmap)"'
    Wait-Text '(?m)^SHELL-ID (\S+ \d+ \d+) (\S+) (\S+ \S+)\s*$'
}

function Test-SecondTerminal([string]$Title, [switch]$FromMenu) {
    $first = Read-ShellIdentity
    [TerminalWindowInput]::Chord($handle, @(17,16,114))
    $null = Wait-FindField
    [TerminalWindowInput]::Text($handle,'SHELL-ID')
    Wait-FindCount '1 / 1'
    Open-TabMenu $Title
    [TerminalWindowInput]::PressKeys($handle,27)
    $null = Wait-FindField
    if ($FromMenu) {
        Select-Shell '命令提示符'
        $null = Wait-Text '>\s*$'
        Open-TabMenu $Title
        [TerminalWindowInput]::PressKeys($handle, @(40,40,13))
    } else {
        [TerminalWindowInput]::Chord($handle, @(17,16,68))
    }
    $null = Wait-For { Find-Button '远端文件' } 'second SSH shell'
    Wait-Tab "$Title · 2"
    Focus-Terminal
    if ($FromMenu) {
        [TerminalWindowInput]::Chord($handle, @(17,18,16,39))
        $null = Wait-For {
            (Find-Tab "$Title · 2").Current.BoundingRectangle.Left -gt (Find-Tab '命令提示符').Current.BoundingRectangle.Left
        } 'duplicate moved past CMD before returning to its SSH opener'
    }
    $second = Read-ShellIdentity
    if ($second.Groups[1].Value -ne $first.Groups[1].Value -or
        $second.Groups[2].Value -eq $first.Groups[2].Value -or
        $second.Groups[3].Value -ne $first.Groups[3].Value) {
        throw 'Expected a distinct PTY on the same SSH connection with the same terminal options'
    }
    Invoke-Button '关闭标签页'
    $null = Wait-FindField
    Wait-FindCount '1 / 1'
    [TerminalWindowInput]::PressKeys($handle,27)
    Focus-Terminal
    if ($FromMenu) {
        Select-TabItem '命令提示符'
        Wait-Tab '命令提示符'
        Invoke-Button '关闭标签页'
        Wait-Tab $Title
        Focus-Terminal
    }
    Send-Line 'printf "STILL-HERE-%s\n" "$(tty)"'
    $null = Wait-Text ('(?m)^STILL-HERE-' + [regex]::Escape($first.Groups[2].Value) + '\s*$')
    Write-Output "PASS distinct SSH PTYs, same connection and terminal options, search focus restored (menu=$FromMenu)"
}

function Test-SessionNames([string]$SourceTitle) {
    Send-Line 'ZTERMY_TASK=build; printf "READY-%s\n" "$ZTERMY_TASK"'
    $null = Wait-Text '(?m)^READY-build\s*$'
    $name = Edit-SessionName
    $name.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).SetValue('构建')
    [TerminalWindowInput]::PressKeys($handle,13)
    Wait-Tab '构建'
    Invoke-Button '新建标签页'
    Invoke-Button $SourceTitle
    $null = Wait-For { Find-Button '远端文件' } 'second SSH connection to the same account'
    Wait-Tab "$SourceTitle · 2"
    $null = Wait-For { $window.Current.Name -ceq "$SourceTitle · 2 — ztermy" } 'second independent login number'
    Focus-Terminal
    Send-Line 'ZTERMY_TASK=logs; printf "READY-%s\n" "$ZTERMY_TASK"'
    $null = Wait-Text '(?m)^READY-logs\s*$'

    Open-TabMenu '构建'
    [TerminalWindowInput]::PressKeys($handle,[int[]](40,13))
    Set-Field '标签页名称' '构建产物'
    [TerminalWindowInput]::PressKeys($handle,13)
    $null = Wait-For { Find-Tab '构建产物' } 'background tab renamed'
    Wait-Tab "$SourceTitle · 2"
    Focus-Terminal
    Send-Line 'printf "ACTIVE-%s\n" "$ZTERMY_TASK"'
    $null = Wait-Text '(?m)^ACTIVE-logs\s*$'

    $frame = $window.Current.BoundingRectangle
    [TerminalWindowInput]::Resize($handle, 470, 510)
    $long = '服务日志 · ' + ('接口延迟与运行状态' * 5)
    $null = Edit-SessionName
    Set-Field '标签页名称' $long
    [TerminalWindowInput]::PressKeys($handle,13)
    Wait-Tab $long
    Wait-SessionStatus $SourceTitle
    $null = Wait-For { $window.Current.Name -ceq "$SourceTitle · $long — ztermy" } 'authenticated account remains first in a narrow Windows title'
    $row = (Find-Tab $long).Current.BoundingRectangle
    $button = (Find-Button '新建标签页').Current.BoundingRectangle
    if ($row.Width -gt 212 -or $row.Right -gt $button.Left) { throw 'Long tab name displaced the new tab button' }
    $null = Edit-SessionName
    Set-Field '标签页名称' '放弃这次输入'
    [TerminalWindowInput]::PressKeys($handle,27)
    Wait-Tab $long
    Select-TabItem '构建产物'
    Wait-Tab '构建产物'
    Focus-Terminal

    $account = $SourceTitle.Split('@')[0]
    [TerminalWindowInput]::Chord($handle, @(17,16,80))
    $null = Wait-TabSwitcher
    [TerminalWindowInput]::TypeAndConfirm($handle, "日志 CMD $account")
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '没有匹配的标签页')) } 'no CMD tab for the SSH task'
    $null = Wait-TabSwitcher
    if ($window.Current.Name -cne "$SourceTitle · 构建产物 — ztermy") { throw 'Enter switched tabs on an empty result' }
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { !$window.FindFirst($tree::Descendants, (Named '没有匹配的标签页')) } 'results restored after clearing'
    $null = Wait-TabSwitcher
    [TerminalWindowInput]::TypeAndConfirm($handle, "  日志 SSH   $account  ")
    Wait-Tab $long
    Focus-Terminal
    Send-Line 'printf "FILTERED-%s\n" "$ZTERMY_TASK"'
    $null = Wait-Text '(?m)^FILTERED-logs\s*$'

    [TerminalWindowInput]::Chord($handle, @(17,16,80))
    $null = Wait-TabSwitcher
    [TerminalWindowInput]::TypeAndConfirm($handle, "$account 产物")
    Wait-Tab '构建产物'
    Focus-Terminal
    Send-Line 'printf "ACTIVE-%s\n" "$ZTERMY_TASK"'
    $null = Wait-Text '(?m)^ACTIVE-build\s*$'
    Write-Output 'PASS narrow tab search by task, shell and account, empty result and immediate Enter into both SSH shells'

    Select-Shell 'PowerShell'
    $null = Wait-Text '>\s*$'
    $null = Wait-For { $window.Current.Name -ceq 'PowerShell — ztermy' } 'source of local session in the Windows title'
    Invoke-Button '关闭标签页'
    Wait-Tab $long
    Invoke-Button '关闭标签页'
    Wait-Tab '构建产物'
    $null = Edit-SessionName
    Set-Field '标签页名称' ''
    [TerminalWindowInput]::PressKeys($handle,13)
    Wait-Tab $SourceTitle
    $null = Wait-For { $window.Current.Name -ceq "$SourceTitle — ztermy" } 'default name restored'
    [TerminalWindowInput]::Resize($handle, [int]$frame.Width, [int]$frame.Height)
    Write-Output 'PASS independent names and shell input for two SSH sessions, inactive tab context menu, narrow long label, local window title, cancel and restore'
}
