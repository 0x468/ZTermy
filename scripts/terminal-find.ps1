#Requires -Version 5.1
function Wait-FindField {
    Wait-For {
        $field = Find-Control '查找终端内容' ([System.Windows.Automation.ControlType]::Edit)
        if ($field -and $field.Current.HasKeyboardFocus) { $field }
    } 'focused terminal search input'
}

function Wait-FindCount([string]$Text) {
    try {
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named $Text)) } "search result $Text"
    } catch {
        $counts = @($window.FindAll($tree::Descendants, [System.Windows.Automation.Condition]::TrueCondition) |
            ForEach-Object { $_.Current.Name } | Where-Object { $_ -match '^(\d+ / \d+|无匹配|查找内容过长)$' })
        throw "Expected search result $Text at $($MyInvocation.ScriptName):$($MyInvocation.ScriptLineNumber), observed [$($counts -join ', ')]"
    }
}

function Test-FloatingFind {
    $terminal = $window.FindFirst($tree::Descendants, (Named '终端'))
    $viewport = $terminal.Current.BoundingRectangle
    Click-VisibleButton '查找终端内容'
    $field = Wait-FindField
    Set-Field '查找终端内容' 'raven'
    Wait-FindCount '4 / 4'
    Click-VisibleButton '区分大小写'
    Wait-FindCount '3 / 3'
    Click-VisibleButton '全字匹配'
    Wait-FindCount '1 / 1'
    Click-VisibleButton '区分大小写'
    Wait-FindCount '2 / 2'
    Click-VisibleButton '全字匹配'
    Wait-FindCount '4 / 4'

    $grip = Wait-For {
        $window.FindFirst($tree::Descendants, (Named '移动查找栏')).Current.BoundingRectangle
    } 'search drag handle'
    $x = $grip.Left + $grip.Width / 2
    $y = $grip.Top + $grip.Height / 2
    $start = $field.Current.BoundingRectangle
    Move-SplitItem $x $y ($viewport.Left + 30) ($viewport.Top + $viewport.Height / 4)
    $null = Wait-For {
        $box = $field.Current.BoundingRectangle
        $box.Left -lt $start.Left -and $box.Top -gt $start.Top -and $viewport.Contains($box)
    } 'moving the search bar horizontally and vertically inside the terminal'
    Click-VisibleButton '查找选项'
    $item = [System.Windows.Automation.ControlType]::MenuItem
    Click-VisibleControl (Wait-For { Find-Control '闲置淡化' $item } 'idle fade option')
    $null = Wait-For { !(Find-Control '闲置淡化' $item) } 'search menu dismissed'

    Click-VisibleControl $terminal
    Focus-Terminal
    [TerminalWindowInput]::Text($handle, 'echo FOCUS-')
    $null = Wait-Text 'echo FOCUS-\s*$'
    $field = Find-Control '查找终端内容' ([System.Windows.Automation.ControlType]::Edit)
    if (!$field -or $field.GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty) -cne 'raven') {
        throw 'Typing in the terminal discarded or edited the inactive search query'
    }
    Click-VisibleButton '上一个匹配'
    Wait-FindCount '3 / 4'
    $null = Wait-Text '(?m)^craven ravens Raven raven\s*$'
    Click-VisibleButton '关闭查找'
    Focus-Terminal
    Send-Line 'KEPT'
    $null = Wait-Text '(?m)^FOCUS-KEPT\s*$'
    'PASS case and whole-word toggles, movable search, idle fade menu and independent terminal draft'
}

function Test-SplitFind {
    function Wait-PaneQuery([string]$Title, [string]$Query) {
        $null = Wait-For {
            $field = Find-Control '查找终端内容' ([System.Windows.Automation.ControlType]::Edit)
            $window.Current.Name -ceq "$Title — ztermy" -and $field.Current.HasKeyboardFocus -and
                $field.GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty) -ceq $Query
        } "focused query $Query in $Title"
    }
    Invoke-Button '查找终端内容'
    $null = Wait-FindField
    [TerminalWindowInput]::Text($handle, 'READY-A-')
    Wait-FindCount '1 / 1'
    [TerminalWindowInput]::Chord($handle, @(17,18,37))
    Wait-SplitFocus 0 'PowerShell · 2'
    Invoke-Button '查找终端内容'
    $null = Wait-FindField
    [TerminalWindowInput]::Text($handle, 'READY-B-')
    Wait-FindCount '1 / 1'
    # An arrow at the outer edge must leave the query in the same pane.
    [TerminalWindowInput]::Chord($handle, @(17,18,37))
    [TerminalWindowInput]::Chord($handle, @(17,16,13))
    $null = Wait-For { Find-Button '还原窗格 PowerShell · 2' } 'zoom from the left query'
    [TerminalWindowInput]::PressKeys($handle, @(9,9,9))
    $null = Wait-For { (Find-Button '上一个匹配').Current.HasKeyboardFocus } 'previous match button focused'
    [TerminalWindowInput]::Chord($handle, @(17,18,39))
    Wait-PaneQuery 'PowerShell' 'READY-A-'
    [TerminalWindowInput]::Chord($handle, @(17,16,13))
    $null = Wait-For { Get-SplitPanes } 'restore both panes from the right query'
    [TerminalWindowInput]::Chord($handle, @(17,18,37))
    Wait-PaneQuery 'PowerShell · 2' 'READY-B-'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Wait-SplitFocus 0 'PowerShell · 2'
    [TerminalWindowInput]::Chord($handle, @(17,18,39))
    Wait-PaneQuery 'PowerShell' 'READY-A-'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Wait-SplitFocus 1 'PowerShell'
    'PASS two independent queries, keyboard pane navigation, zoom, restore and local Escape'
}

function Test-TerminalFindNavigation {
    $terminalBounds = $window.FindFirst($tree::Descendants, (Named '终端')).Current.BoundingRectangle
    # Ctrl+Shift+F may be reserved by the active IME.
    [TerminalWindowInput]::Chord($handle, @(17,16,114))
    $null = Wait-FindField
    [TerminalWindowInput]::Text($handle, 'signal[42]')
    Wait-FindCount '2 / 2'
    if (!$terminalBounds.Equals($window.FindFirst($tree::Descendants, (Named '终端')).Current.BoundingRectangle)) {
        throw 'Opening find changed the terminal viewport.'
    }
    $null = Wait-Text '(?m)^FIND-LATE SIGNAL\[42\]\s*$'
    [TerminalWindowInput]::Chord($handle, @(16,13))
    Wait-FindCount '1 / 2'
    $null = Wait-Text '(?m)^FIND-EARLY Signal\[42\]\s*$'
    [TerminalWindowInput]::PressKeys($handle, 13)
    Wait-FindCount '2 / 2'
    $null = Wait-Text '(?m)^FIND-LATE SIGNAL\[42\]\s*$'
    Invoke-Button '下一个匹配'
    Wait-FindCount '1 / 2'
    $null = Wait-Text '(?m)^FIND-EARLY Signal\[42\]\s*$'
    # Deliver F3 to the test window even on desktops with a system-wide F3 shortcut.
    [TerminalWindowInput]::Key($handle, 114, 0x3D)
    Wait-FindCount '2 / 2'
    [TerminalWindowInput]::Chord($handle, @(16,13))
    Wait-FindCount '1 / 2'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
}
