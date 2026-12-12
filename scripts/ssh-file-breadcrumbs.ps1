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
