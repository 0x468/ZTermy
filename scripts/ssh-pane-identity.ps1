. (Join-Path $PSScriptRoot 'session-tab-window.ps1')

function Set-PaneName([string]$Title) {
    $null = Edit-SessionName
    Set-Field '标签页名称' $Title
    [TerminalWindowInput]::PressKeys($handle, 13)
    Wait-Tab $Title
}

function Invoke-TemporaryTab {
    [TerminalWindowInput]::Chord($handle, @(17,16,84))
    Wait-Tab '新建连接'
    [TerminalWindowInput]::Chord($handle, @(17,16,87))
}

function Test-FileDraftReturn([string]$Directory) {
    Open-RemoteAddress $Directory
    Set-Field '远端路径' 'unfinished-path'
    Invoke-TemporaryTab
    Wait-SessionStatus $keyTitle
    Wait-PanelButton '编辑远端路径'
    Focus-Terminal
    [TerminalWindowInput]::Text($handle, 'echo DRAFT-')
    $null = Wait-Text 'echo DRAFT-\s*$'
    (Get-FileWidthControl).SetValue($width)
    $null = Wait-For { (Get-FileWidthControl).Current.Value -eq $width } 'custom file width'
    Invoke-Button '新建标签页'
    Wait-Tab '新建连接'
    [TerminalWindowInput]::Chord($handle, @(17,16,87))
    Wait-SessionStatus $keyTitle
    Focus-Terminal
    [TerminalWindowInput]::Chord($handle, @(17,16,80))
    $null = Wait-TabSwitcher
    [TerminalWindowInput]::PressKeys($handle, @(40,13))
    Wait-SessionStatus $passwordTitle
    [TerminalWindowInput]::Chord($handle, @(17,16,9))
    Wait-SessionStatus $keyTitle
    Focus-Terminal
    Send-Line 'RESUMED'
    $null = Wait-Text '(?m)^DRAFT-RESUMED\s*$'
    [TerminalWindowInput]::Chord($handle, @(17,16,69))
    # The breadcrumb is already visible before the focus transfer runs.
    $null = Wait-For {
        $focus = [System.Windows.Automation.AutomationElement]::FocusedElement.Current
        $focus.ProcessId -eq $process.Id -and $focus.ControlType -eq [System.Windows.Automation.ControlType]::Button
    } 'focus on the file row or breadcrumb before editing the address'
    Open-RemoteAddress $Directory
    Write-Output 'PASS switching tabs discarded the address draft and kept the remote directory and shell input'
}

function Confirm-FileOwner([string]$Title) {
    $owner = Wait-For { $window.FindFirst($tree::Descendants, (Named "远端文件 · $Title")) } 'SSH identity in the file header'
    Assert-VisibleControl $owner
    $label = $owner.Current.BoundingRectangle
    $tab = (Find-Tab '远端文件面板').Current.BoundingRectangle
    $close = (Find-Button '关闭远端文件面板').Current.BoundingRectangle
    if ($label.Left -lt $tab.Right -or $label.Right -gt $close.Left -or
        $label.Bottom -le $tab.Top -or $label.Top -ge $tab.Bottom) {
        throw 'The file owner displaced a tool tab, its close button or the file list'
    }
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
    Confirm-FileOwner $passwordTitle
    Click-VisibleButton "放大窗格 $keyPane"
    Wait-SessionStatus $keyTitle
    Confirm-FileOwner $keyTitle
    Focus-Terminal
    [TerminalWindowInput]::Text($handle, 'echo PANE-')
    $null = Wait-Text 'echo PANE-\s*$'
    Click-VisibleButton "还原窗格 $keyPane"
    Invoke-Button "关闭窗格 $task · $passwordTitle"
    $null = Wait-For { $window.FindAll($tree::Descendants, $documents).Count -eq 1 } 'only the key pane remains'
    Wait-SessionStatus $keyTitle
    if ($window.FindFirst($tree::Descendants, (Named "远端文件 · $keyTitle"))) {
        throw 'The single remaining pane retained its split-only file label'
    }
    Focus-Terminal

    # Both PTYs now share the same title, username and host. Only the number distinguishes them.
    Invoke-LayoutItem '在右侧新建终端'
    Wait-Tab "$keyTitle · 2"
    Set-PaneName $task
    Confirm-FileOwner "$keyTitle · 2"
    (Get-SplitPanes)[0].SetFocus()
    $null = Wait-For { (Get-SplitPanes)[0].Current.HasKeyboardFocus } 'original shell before closing its namesake'
    Confirm-FileOwner $keyTitle
    Click-VisibleButton "关闭窗格 $keyPane · 2"
    $null = Wait-For { $window.FindAll($tree::Descendants, $documents).Count -eq 1 } 'numbered shell closed'
    Focus-Terminal
    Send-Line 'KEPT'
    $null = Wait-Text '(?m)^PANE-KEPT\r?$'
    Write-Output 'PASS named panes targeted by SSH account and PTY number, surviving shell kept its draft'
}
