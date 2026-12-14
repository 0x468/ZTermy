function Test-FileBreadcrumbs([string]$Base, [string]$Report) {
    $parent = "$Base/build outputs"
    Invoke-FixtureCommand ("mv -- '{0}' '{0}.parked'" -f $parent)
    try {
        Click-VisibleButton "转到 $parent"
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '路径不存在')) } 'missing ancestor'
        Wait-FileRow $Report
    } finally {
        Invoke-FixtureCommand ("mv -- '{0}.parked' '{0}'" -f $parent)
    }
    Click-VisibleButton "转到 $parent"
    Wait-FileRow 'nightly'
    [TerminalWindowInput]::Chord($handle, @(18,37))
    Wait-FileRow $Report

    $menuItem = [System.Windows.Automation.ControlType]::MenuItem
    Click-VisibleButton '上级目录列表'
    $null = Wait-For { Find-Control $Base $menuItem } 'ancestor menu'
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { !(Find-Control $Base $menuItem) } 'dismissed ancestor menu'
    Click-VisibleButton '上级目录列表'
    $null = Wait-For { Find-Control $Base $menuItem } 'reopened ancestor menu'
    [TerminalWindowInput]::PressKeys($handle, @(40,40,13))
    Wait-FileRow 'build outputs'
    [TerminalWindowInput]::Chord($handle, @(18,37))
    Wait-FileRow $Report
    Write-Output 'PASS removed ancestor kept focus, retry, menu dismissal, keyboard jump and Back restored the report'
}

function Test-ChildDirectories([string]$Parent, [string]$Report, [SshTestLink]$Link) {
    $item = [System.Windows.Automation.ControlType]::MenuItem
    $peer = "$Parent/other builds"
    Invoke-FixtureCommand ("mkdir -- '{0}' && touch '{0}/marker.log'" -f $peer)
    try {
        $Link.HoldReplies()
        try {
            Click-VisibleButton "子目录 · $Parent/nightly"
            $null = Wait-For { Find-Control '没有子目录' $item } 'current directory menu uses the loaded listing'
            [TerminalWindowInput]::PressKeys($handle, 27)
            Wait-FileRow $Report
            Click-VisibleButton "子目录 · $Parent"
            $null = Wait-For { $Link.HoldingReply -and (Find-Control '正在读取…' $item) } 'pending child menu'
            [TerminalWindowInput]::PressKeys($handle, 27)
            Wait-FileRow $Report
        } finally { $Link.ResumeReplies() }
        Open-CompactSibling $Parent $peer $Report
        Test-GroupedDirectories $Parent $item
        [TerminalWindowInput]::Chord($handle, @(18,37))
        Wait-FileRow $Report
        Write-Output 'PASS child menu, dismissal while reading, sibling navigation and selection restored by Back'
    } finally {
        Invoke-FixtureCommand ("rm -f -- '{0}/marker.log' && rmdir -- '{0}'" -f $peer)
    }
}

function Open-CompactSibling([string]$Parent, [string]$Peer, [string]$Report) {
    # The earlier OSC 7 test deliberately discarded the last reported directory.
    [TerminalWindowInput]::Chord($handle, @(17,16,69))
    Focus-Terminal
    Send-Line 'printf "\033]7;file://%s\007" "$PWD"'
    $null = Wait-For { Find-Button '定位终端目录' } 'terminal directory actions alongside the breadcrumbs'
    Return-ToFileRow $Report $false

    $width = Get-DockRange '远端文件面板宽度'
    $original = $width.Current.Value
    $item = [System.Windows.Automation.ControlType]::MenuItem
    try {
        $width.SetValue($width.Current.Minimum)
        $null = Wait-For {
            $width.Current.Value -eq $width.Current.Minimum -and !(Find-Button "转到 $Parent")
        } 'parent folded into the ancestor menu at minimum width'
        # RangeValue.SetValue leaves keyboard focus on the divider.
        Click-VisibleButton $Report
        Wait-FileRow $Report
        $right = 0
        foreach ($name in '上级目录列表',"子目录 · $Parent",'编辑远端路径',"子目录 · $Parent/nightly",'定位终端目录') {
            $button = Find-Button $name
            Assert-VisibleControl $button
            $rect = $button.Current.BoundingRectangle
            if ($rect.Width -le 0 -or $rect.Left -lt $right) { throw "Overlapping or missing compact breadcrumb '$name'" }
            $right = $rect.Right
        }
        Click-VisibleButton '上级目录列表'
        $null = Wait-For { Find-Control $Parent $item } 'folded parent in the ancestor menu'
        [TerminalWindowInput]::PressKeys($handle, 27)
        Wait-FileRow $Report
        Click-VisibleButton "子目录 · $Parent"
        Click-VisibleControl (Wait-For { Find-Control $Peer $item } 'sibling directory after dismissing a pending query')
        Wait-FileRow 'marker.log'
    } finally { $width.SetValue($original) }
    $null = Wait-For { $width.Current.Value -eq $original } 'original file panel width'
    Click-VisibleButton 'marker.log'
    Wait-FileRow 'marker.log'
    [TerminalWindowInput]::Chord($handle, @(17,16,69))
    Focus-Terminal
    Send-Line 'printf "\033]7;file://other.invalid/tmp\007"'
    $null = Wait-For { !(Find-Button '定位终端目录') } 'cleared temporary terminal directory report'
    Return-ToFileRow 'marker.log' $false
    Click-VisibleButton "转到 $Parent"
    Wait-FileRow 'other builds'
    [TerminalWindowInput]::Chord($handle, @(18,37))
    Wait-FileRow 'marker.log'
    Write-Output 'PASS compact ancestor and sibling menus, direct parent navigation at restored width'
}

function Test-GroupedDirectories([string]$Parent, $Role) {
    try {
        Invoke-FixtureCommand ("cd '{0}' && seq -f 'range-%02g' 1 82 | xargs mkdir -- && touch range-47/inside.log" -f $Parent)
        Click-VisibleButton "子目录 · $Parent"
        $null = Wait-For { Find-Control 'range-39 … range-78' $Role } 'second directory range'
        [TerminalWindowInput]::PressKeys($handle, @(40,40,39))
        $choice = Wait-For { Find-Control "$Parent/range-47" $Role } 'accessible directory in a nested range'
        Click-VisibleControl $choice
        Wait-FileRow 'inside.log'
        [TerminalWindowInput]::Chord($handle, @(18,37))
        Wait-FileRow 'marker.log'
        Write-Output 'PASS keyboard range selection, direct sibling jump and Back'
    } finally {
        Invoke-FixtureCommand ("cd '{0}' && rm -f -- range-47/inside.log && rmdir -- range-??" -f $Parent)
    }
}
