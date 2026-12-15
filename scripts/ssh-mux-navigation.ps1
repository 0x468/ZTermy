#Requires -Version 5.1
function Select-WorkspaceView([string]$Name) {
    $item = Wait-For { Find-Button $Name } "view selector $Name"
    $toggle = $item.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
    if ($toggle.Current.ToggleState -ne 'On') { $toggle.Toggle() }
    $null = Wait-For { $toggle.Current.ToggleState -eq 'On' } "$Name selected"
}

function Test-WorkspaceNavigation {
    $query = "$tmux display-message -p -t '=${session}:' '#{W:#{P:#{window_index}.#{pane_index} }}'"
    $addresses = (Invoke-FixtureCommand ($muxPath + $query)).Trim().Split(' ')
    $left = $addresses[0]
    $notes = $addresses[2].Split('.')[0]
    $attached = "1 $($shells -join ' ')"
    $original = (Get-SplitPanes)[0].Current.BoundingRectangle.Width

    Open-WorkspaceManager
    Select-WorkspaceView '窗口布局图'
    Invoke-ButtonDoubleClick "切换窗口 $session $notes"
    Focus-Terminal
    $null = Wait-Text '(?m)^ZT-EDITOR-EDIT\s*$'
    [TerminalWindowInput]::Chord($handle, @(17,16,87))
    $remaining = Wait-For {
        $items = @(Get-WorkspaceTabs)
        if ($items.Count -eq 1 -and $items[0].Current.Name -match 'build') { $items[0] }
    } 'closing only the local Vim tab'
    if (!$remaining.GetCurrentPropertyValue([System.Windows.Automation.SelectionItemPattern]::IsSelectedProperty)) {
        Click-VisibleControl $remaining
    }
    Wait-Tab $remaining.Current.Name
    $null = Wait-For { (Get-SplitPanes) | Where-Object { $_.Current.HasKeyboardFocus } } 'focus returned to the remaining split'
    if ((Read-WorkspaceFixture) -cne $attached) { throw 'Closing a local tab changed the remote client or editor' }

    Open-WorkspaceManager
    Click-VisibleButton "恢复窗口 $session $notes"
    $null = Wait-For { (Find-Button "恢复窗口 $session $notes").Current.HasKeyboardFocus } 'window selected without opening it'
    [TerminalWindowInput]::PressKeys($handle, 13)
    Focus-Terminal
    $null = Wait-Text '(?m)^ZT-EDITOR-EDIT\s*$'
    if ((Read-WorkspaceFixture) -cne $attached) { throw 'Restoring one tab changed the client count or PIDs' }

    Open-WorkspaceManager
    Select-WorkspaceView '窗格列表'
    $null = Wait-For { !(Find-Button "切换窗口 $session $notes") } 'compact list in place of maps'
    Invoke-ButtonDoubleClick "切换窗格 $session $left"
    Wait-WorkspaceSplit
    $null = Wait-For { (Get-SplitPanes)[0].Current.HasKeyboardFocus } 'list selected the left Bash pane'
    [TerminalWindowInput]::Chord($handle, @(17,16,87))
    $null = Wait-For {
        $window.FindAll($tree::Descendants, $documents).Count -eq 1 -and @(Get-WorkspaceTabs).Count -eq 2
    } 'closing a single local pane kept both native tabs'
    Focus-Terminal
    $null = Wait-Text "(?m)^OPEN-$($shells[1])-1-$token\s*$"

    Open-WorkspaceManager
    Select-WorkspaceView '窗格列表'
    Click-VisibleButton "恢复窗格 $session $left"
    $null = Wait-For { (Find-Button "恢复窗格 $session $left").Current.HasKeyboardFocus } 'hidden pane selected'
    [TerminalWindowInput]::PressKeys($handle, 13)
    Wait-WorkspaceSplit
    $null = Wait-For { (Get-SplitPanes)[0].Current.HasKeyboardFocus } 'restored left Bash pane received focus'
    Send-Line ' echo VISIT-$$-$zt'
    $null = Wait-For {
        (Read-WorkspacePane (Get-SplitPanes)[0]) -match "(?m)^VISIT-$($shells[0])-0-$token\s*$"
    } 'restored shell retained its PID and variable'
    if ((Read-WorkspaceFixture) -cne $attached) { throw 'Local pane navigation changed the client count or PIDs' }
    # Close the entire split locally, leaving Vim attached. Recover it from
    # the ordinary SSH tab without opening a second control client.
    [TerminalWindowInput]::Chord($handle, @(17,16,87))
    $null = Wait-For { $window.FindAll($tree::Descendants, $documents).Count -eq 1 } 'remaining Bash pane'
    Focus-Terminal
    [TerminalWindowInput]::Chord($handle, @(17,16,87))
    $null = Wait-For { @(Get-WorkspaceTabs).Count -eq 1 } 'only the editor tab remains'
    Select-TabItem $keyTitle
    Wait-Tab $keyTitle
    Focus-Terminal
    Open-WorkspaceManager
    Invoke-Button "恢复其余 $session"
    Wait-WorkspaceSplit
    if ([math]::Abs((Get-SplitPanes)[0].Current.BoundingRectangle.Width - $original) -gt 24) {
        throw 'A maximized neighbor displaced the original split proportions'
    }
    $names = foreach ($index in 0,1) {
        (Get-SplitPanes)[$index].SetFocus()
        $null = Wait-For { (Get-SplitPanes)[$index].Current.HasKeyboardFocus } "reopened Bash $index"
        Send-Line ' echo RESTORED-$$-$zt'
        $null = Wait-For {
            (Read-WorkspacePane (Get-SplitPanes)[$index]) -match "(?m)^RESTORED-$($shells[$index])-$index-$token\s*$"
        } 'restored window retained both shells'
        (Get-WorkspaceTabs | Where-Object { $_.Current.Name -match 'build' }).Current.Name
    }
    if ($names[0] -eq $names[1]) { throw 'Reopened panes lost their distinct titles' }
    if ((Read-WorkspaceFixture) -cne $attached) { throw 'Restore remaining reconnected or replaced a process' }
    Write-Output 'PASS both manager views, Vim and split recovery, restore remaining from ordinary SSH on the same client'
}
