. (Join-Path $PSScriptRoot 'session-tab-window.ps1')

function Set-PaneName([string]$Title) {
    $null = Edit-SessionName
    Set-Field '标签页名称' $Title
    [TerminalWindowInput]::PressKeys($handle, 13)
    Wait-Tab $Title
}

function Test-SshPaneIdentity {
    $task = '线上订单服务 · 发布与访问日志'
    $keyPane = "$task · $keyTitle"
    [TerminalWindowInput]::Resize($handle, 844, $window.Current.BoundingRectangle.Height)
    foreach ($index in 0,1) {
        (Get-SplitPanes)[$index].SetFocus()
        $null = Wait-For { (Get-SplitPanes)[$index].Current.HasKeyboardFocus } "rename SSH pane $index"
        Set-PaneName $task
    }
    Wait-SessionStatus $passwordTitle
    Click-VisibleButton "放大窗格 $keyPane"
    Wait-SessionStatus $keyTitle
    Focus-Terminal
    [TerminalWindowInput]::Text($handle, 'echo PANE-')
    $null = Wait-Text 'echo PANE-\s*$'
    Click-VisibleButton "还原窗格 $keyPane"
    Invoke-Button "关闭窗格 $task · $passwordTitle"
    $null = Wait-For { $window.FindAll($tree::Descendants, $documents).Count -eq 1 } 'only the key pane remains'
    Wait-SessionStatus $keyTitle
    Focus-Terminal

    # Both PTYs now share the same title, username and host. Only the number distinguishes them.
    Invoke-LayoutItem '向右拆分'
    Wait-Tab "$keyTitle · 2"
    Set-PaneName $task
    (Get-SplitPanes)[0].SetFocus()
    $null = Wait-For { (Get-SplitPanes)[0].Current.HasKeyboardFocus } 'original shell before closing its namesake'
    Click-VisibleButton "关闭窗格 $keyPane · 2"
    $null = Wait-For { $window.FindAll($tree::Descendants, $documents).Count -eq 1 } 'numbered shell closed'
    Focus-Terminal
    Send-Line 'KEPT'
    $null = Wait-Text '(?m)^PANE-KEPT\r?$'
    Write-Output 'PASS named panes targeted by SSH account and PTY number, surviving shell kept its draft'
}
