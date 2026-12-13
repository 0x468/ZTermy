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
        Click-VisibleButton "子目录 · $Parent"
        $choice = Wait-For { Find-Control $peer $item } 'sibling directory after dismissing a pending query'
        Click-VisibleControl $choice
        Wait-FileRow 'marker.log'
        Test-GroupedDirectories $Parent $item
        [TerminalWindowInput]::Chord($handle, @(18,37))
        Wait-FileRow $Report
        Write-Output 'PASS child menu, dismissal while reading, sibling navigation and selection restored by Back'
    } finally {
        Invoke-FixtureCommand ("rm -f -- '{0}/marker.log' && rmdir -- '{0}'" -f $peer)
    }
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
