#Requires -Version 5.1
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Executable)

$ErrorActionPreference = 'Stop'
trap {
    Write-Output $_.Exception.Message
    Write-Output $_.ScriptStackTrace
    exit 1
}
. (Join-Path $PSScriptRoot 'ui-automation.ps1')
. (Join-Path $PSScriptRoot 'terminal-input.ps1')
. (Join-Path $PSScriptRoot 'terminal-find.ps1')
. (Join-Path $PSScriptRoot 'session-tab-window.ps1')
. (Join-Path $PSScriptRoot 'split-input.ps1')
. (Join-Path $PSScriptRoot 'workspace-window.ps1')
Add-Type -AssemblyName System.Windows.Forms
. (Join-Path $PSScriptRoot 'tear-preview.ps1')

function Set-WorkspaceSide([switch]$Right) {
    $screen = [System.Windows.Forms.Screen]::FromHandle($handle).WorkingArea
    $scale = [TerminalWindowInput]::GetDpiForWindow($handle) / 96
    $width = [int][Math]::Min([double]($screen.Width / 2 - 24), (900 * $scale))
    $height = [int][Math]::Min([double]($screen.Height - 32), (650 * $scale))
    $left = if ($Right) { $screen.Right - $width - 8 } else { $screen.Left + 8 }
    [WorkspaceWindows]::Place($handle, $process.Id, $left, ($screen.Top + 12), $width, $height)
    $null = Wait-For {
        $r = $window.Current.BoundingRectangle
        [Math]::Abs($r.Left - $left) -lt 16 -and [Math]::Abs($r.Width - $width) -lt 24
    } 'non-overlapping window placement'
}

function Move-Session([int]$X, [int]$Y, [int]$ToX, [int]$ToY, [IntPtr]$Target = [IntPtr]::Zero,
                      [switch]$Cancel, [scriptblock]$WhileHeld, [switch]$RightCancel, [switch]$TearOff) {
    [TerminalWindowInput]::MovePointer($handle, $X, $Y)
    [TerminalWindowInput]::LeftButton($true)
    try {
        $step = [Math]::Sign($ToX - $X) * 22
        [TerminalWindowInput]::MovePointer($handle, ($X + $step), $Y)
        Start-Sleep -Milliseconds 60
        foreach ($fraction in 0.25, 0.65, 0.92) {
            [WorkspaceWindows]::Move(($X + ($ToX - $X) * $fraction), ($Y + ($ToY - $Y) * $fraction), [IntPtr]::Zero)
            Start-Sleep -Milliseconds 35
        }
        [WorkspaceWindows]::Move($ToX, $ToY, $Target)
        if ($WhileHeld) { & $WhileHeld }
        Start-Sleep -Milliseconds 90
        if ($TearOff) { $preview = Wait-TearPreview $ToX $ToY }
        if ($Target -ne [IntPtr]::Zero -and $Target -ne $handle) { Wait-TearPreviewHidden }
        if ($Cancel) { [TerminalWindowInput]::PressKeys($handle, 27) }
        if ($RightCancel) { [TerminalWindowInput]::RightClick() }
        if ($TearOff -and ($Cancel -or $RightCancel)) { Wait-TearPreviewHidden }
    } finally { [TerminalWindowInput]::LeftButton($false) }
    if ($TearOff -and !$Cancel -and !$RightCancel) {
        Wait-TearPreviewHidden
        $preview
    }
}

function Move-TabHome([int]$X, [int]$Y, [scriptblock]$WhileHeld, [switch]$Cancel) {
    $source = (Find-Tab 'PowerShell').Current.BoundingRectangle
    Move-Session ($source.Left + $source.Width / 2) ($source.Top + $source.Height / 2) $X $Y $homeHandle -WhileHeld $WhileHeld -Cancel:$Cancel
    if ($Cancel) { return }
    $null = Wait-For {
        ![WorkspaceWindows]::Owned($handle, $process.Id) -and [TerminalWindowInput]::GetForegroundWindow() -eq $homeHandle
    } 'empty source closed and destination activated'
    $script:window = $homeWindow
    $script:handle = $homeHandle
}

function Wait-DetachedShell($Preview) {
    Wait-Workspace $homeHandle
    Assert-TearPlacement $Preview
    Set-WorkspaceSide -Right
    Wait-Tab 'PowerShell'
    Focus-Terminal
    $null = Wait-For { (Find-Button '自定义布局') -and (Find-Button '新建标签页') } 'full workspace in detached window'
}

function Select-WorkspaceContent([IntPtr]$Target, $Region) {
    if (![WorkspaceWindows]::Owned($Target, $process.Id)) { throw 'Test window closed before activation' }
    $script:window = $element::FromHandle($Target)
    $script:handle = $Target
    $rect = if ($Region) { $Region } else { $window.FindFirst($tree::Descendants, $documents).Current.BoundingRectangle }
    [WorkspaceWindows]::Move(($rect.Left + $rect.Width / 2), ($rect.Top + $rect.Height / 2), $Target)
    [TerminalWindowInput]::LeftButton($true)
    [TerminalWindowInput]::LeftButton($false)
    $null = Wait-For { [TerminalWindowInput]::GetForegroundWindow() -eq $Target } 'the other workspace activated'
    if (!$Region) { Focus-Terminal }
}

function Test-CompactDrop([IntPtr]$Detached, $Original) {
    $frame = $window.Current.BoundingRectangle
    $width = [int](520 * [TerminalWindowInput]::GetDpiForWindow($handle) / 96)
    [TerminalWindowInput]::Resize($handle, $width, $frame.Height)
    $target = Wait-For {
        $r = $window.FindFirst($tree::Descendants, $documents).Current.BoundingRectangle
        if ($r.Width -gt 0 -and $r.Width -le $width) { $r }
    } 'narrow CMD target'
    Invoke-LayoutItem '文件传输'
    $null = Wait-For {
        (Find-Button '关闭文件传输面板') -and !$window.FindFirst($tree::Descendants, $documents)
    } 'transfers cover the former split target'
    Select-WorkspaceContent $Detached
    $tab = (Find-Tab 'PowerShell').Current.BoundingRectangle
    Move-Session ($tab.Left + $tab.Width / 2) ($tab.Top + $tab.Height / 2) ($target.Left + $target.Width / 2) ($target.Top + $target.Height / 2) $homeHandle
    Select-WorkspaceContent $homeHandle $target
    if (![WorkspaceWindows]::Owned($Detached, $process.Id) -or (Find-Tab 'PowerShell') -or (Find-Button '关闭窗格 PowerShell')) {
        throw 'Dropping on transfers moved PowerShell into the hidden CMD terminal'
    }
    Click-VisibleButton '关闭文件传输面板'
    [TerminalWindowInput]::Resize($handle, $frame.Width, $frame.Height)
    $null = Wait-For {
        $r = $window.FindFirst($tree::Descendants, $documents).Current.BoundingRectangle
        $r -and [Math]::Abs($r.Width - $Original.Width) -lt 2
    } 'original CMD viewport restored'
    Focus-Terminal
    Write-Output 'PASS cross-window drop ignored the hidden terminal under the transfers page'
}

function Test-ZoomDrop([IntPtr]$Detached, $Original) {
    Select-WorkspaceContent $homeHandle
    Invoke-LayoutItem '在右侧新建终端'
    $null = Wait-For { Get-SplitPanes } 'two CMD panes'
    Click-VisibleButton '放大窗格 命令提示符'
    $null = Wait-For {
        (Find-Button '还原窗格 命令提示符') -and $window.FindAll($tree::Descendants, $documents).Count -eq 1
    } 'zooming the inactive left CMD'
    $null = Wait-Text 'JOINED-\s*$'
    Select-TabItem '新建连接'
    Wait-Tab '新建连接'
    $tab = (Find-Tab '命令提示符').Current.BoundingRectangle
    $center = $tab.Left + $tab.Width / 2
    $row = $tab.Top + $tab.Height / 2
    Select-WorkspaceContent $Detached
    $enter = {
        $window = $homeWindow
        $null = Wait-For {
            (Find-Button '还原窗格 命令提示符') -and $window.FindAll($tree::Descendants, $documents).Count -eq 1
        } 'holding over the CMD tab revealed its zoomed pane' 3
        [WorkspaceWindows]::Move(($Original.Left + $Original.Width * 0.65), ($Original.Top + $Original.Height * 0.9), $homeHandle)
    }
    Move-TabHome $center $row $enter -Cancel
    $null = Wait-For {
        $window = $homeWindow
        (Find-Button '连接') -and !$window.FindFirst($tree::Descendants, $documents)
    } 'Escape returned the destination to its connection form'
    Wait-Tab 'PowerShell'
    # This point used to belong to the hidden second CMD. It should now split
    # the visible first CMD below, not take the tab header's default right edge.
    Move-TabHome $center $row $enter
    $null = Wait-For {
        $visible = $window.FindAll($tree::Descendants, $documents)
        if ($visible.Count -eq 3) {
            $a, $b, $c = $visible | Sort-Object { $_.Current.BoundingRectangle.Left }, { $_.Current.BoundingRectangle.Top }
            $b.Current.HasKeyboardFocus -and $a.Current.BoundingRectangle.Left -eq $b.Current.BoundingRectangle.Left -and
                $a.Current.BoundingRectangle.Bottom -lt $b.Current.BoundingRectangle.Top -and
                $b.Current.BoundingRectangle.Right -lt $c.Current.BoundingRectangle.Left
        }
    } 'PowerShell below the expanded CMD and its restored sibling on the right'
    Invoke-Button '关闭窗格 命令提示符 · 2'
}

function Test-NumberedDrop {
    $detached = $handle
    $target = (Find-Tab 'PowerShell').Current.BoundingRectangle
    Select-WorkspaceContent $homeHandle
    Select-Shell 'PowerShell'
    Invoke-LayoutItem '在右侧新建终端'
    Wait-Tab 'PowerShell · 2'
    $tab = (Find-Tab 'PowerShell · 2').Current.BoundingRectangle
    Move-Session ($tab.Left + $tab.Width / 2) ($tab.Top + $tab.Height / 2) ($target.Right - 5) ($target.Top + $target.Height / 2) $detached
    Wait-Tab '命令提示符'
    $script:handle = $detached
    $script:window = $element::FromHandle($detached)
    $null = Wait-For { Get-SplitPanes } 'PowerShell group in the other window'
    $left = (Find-Button '关闭窗格 PowerShell · 3').Current.BoundingRectangle
    $right = (Find-Button '关闭窗格 PowerShell · 2').Current.BoundingRectangle
    if ($left.Right -ge $right.Left) { throw 'Resolving a collision changed the second PowerShell pane number' }
    Wait-Tab 'PowerShell · 2'
    Invoke-Button '关闭窗格 PowerShell · 3'
    $null = Wait-For { $window.FindAll($tree::Descendants, $documents).Count -eq 1 } 'second PowerShell alone'
    Invoke-Button '关闭标签页'
    Wait-Tab 'PowerShell'
    Write-Output 'PASS moving two PowerShell panes together only renumbered the conflicting pane'
}

function Test-OverflowDrop {
    $detached = $handle
    Select-WorkspaceContent $homeHandle
    $first = (Find-Tab '新建连接').Current.BoundingRectangle
    foreach ($number in 2..10) {
        Invoke-Button '新建标签页'
        Wait-Tab "新建连接 · $number"
    }
    $last = Wait-For {
        $cmd = (Find-Tab '命令提示符').Current.BoundingRectangle
        $tail = (Find-Tab '新建连接 · 10').Current.BoundingRectangle
        if ($cmd.Right -lt $window.Current.BoundingRectangle.Left -and
            $tail.Right -le (Find-Button '新建标签页').Current.BoundingRectangle.Left) { $tail }
    } 'command prompt scrolled out of the destination strip'

    Select-WorkspaceContent $detached
    $edge = $first.Left + 4
    $row = $first.Top + $first.Height / 2
    $reveal = {
        # Keep the pointer stationary while the other window scrolls all the way back.
        $window = $homeWindow
        $null = Wait-For {
            [Math]::Abs((Find-Tab '新建连接').Current.BoundingRectangle.Left - $first.Left) -le 1
        } 'stationary cross-window drag revealed the first tab'
        $cmd = (Find-Tab '命令提示符').Current.BoundingRectangle
        [WorkspaceWindows]::Move(($cmd.Left + $cmd.Width * 0.8), $row, $homeHandle)
    }
    Move-TabHome $edge $row $reveal -Cancel
    Wait-Tab 'PowerShell'
    $null = Wait-For {
        $window = $homeWindow
        [Math]::Abs((Find-Tab '新建连接 · 10').Current.BoundingRectangle.Left - $last.Left) -le 1
    } 'Escape restored the destination scroll offset'
    Move-TabHome $edge $row $reveal
    Wait-Tab 'PowerShell'
    Wait-VisibleTabs @('命令提示符', 'PowerShell')
    Focus-Terminal
    Write-Output 'PASS cross-window edge scroll, Escape restoration and insertion beside a hidden terminal'
}

$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Executable).ProviderPath)
$start.UseShellExecute = $false
$start.EnvironmentVariables['ZTERMY_TEST_ISOLATED_SHELLS'] = '1'
$start.EnvironmentVariables['PROMPT'] = '$G'
$stage = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString('N')))).FullName
$start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $stage
try {
    $process = [Diagnostics.Process]::Start($start)
    Wait-Workspace ([IntPtr]::Zero)
    Set-WorkspaceSide
    $homeWindow = $window
    $homeHandle = $handle
    $outsideX = $window.Current.BoundingRectangle.Right + 96
    $outsideY = $window.Current.BoundingRectangle.Top + 140
    [TerminalWindowInput]::Chord($handle, @(17,16,83))
    Wait-Tab 'SFTP 连接'
    Set-Field '主机' 'files.example'
    Select-TabItem '新建连接'
    Wait-Tab '新建连接'
    $edit = [System.Windows.Automation.ControlType]::Edit
    (Find-Control '用户名' $edit).SetFocus()
    $null = Wait-For { (Find-Control '用户名' $edit).Current.HasKeyboardFocus } 'username before background drag'
    $tab = (Find-Tab 'SFTP 连接').Current.BoundingRectangle
    $screen = [Windows.Forms.Screen]::FromHandle($handle).WorkingArea
    $preview = Move-Session ($tab.Left + $tab.Width / 2) ($tab.Top + $tab.Height / 2) ($screen.Right - 21) ($screen.Bottom - 29) -TearOff
    Wait-Workspace $homeHandle
    Assert-TearPlacement $preview
    if (!$screen.Contains($preview)) { throw "Preview did not fit the monitor work area $screen" }
    Wait-Tab 'SFTP 连接'
    $value = [System.Windows.Automation.ValuePattern]::ValueProperty
    $null = Wait-For { (Find-Control '主机' $edit).GetCurrentPropertyValue($value) -eq 'files.example' } 'SFTP draft after drag'
    $form = $handle
    [WorkspaceWindows]::Close($form, $process.Id)
    Wait-Workspace $form
    Wait-Tab '新建连接'
    $null = Wait-For { (Find-Control '用户名' $edit).Current.HasKeyboardFocus } 'focus in the original username field after background drag' 3
    Write-Output 'PASS moving a background SFTP form kept both its draft and the foreground username focus'

    Invoke-Button '命令提示符'
    Wait-Tab '命令提示符'
    $null = Wait-Text '>\s*$'
    Send-Line 'set ZT_MOVE=kept'
    [TerminalWindowInput]::Text($handle, 'echo CMD-')
    $null = Wait-Text 'CMD-\s*$'
    Select-Shell 'PowerShell'
    $null = Wait-Text '>\s*$'
    Send-Line '"BASE-$PID"'
    $childId = (Wait-Text '(?m)^BASE-(\d+)\s*$').Groups[1].Value
    $shell = [Diagnostics.Process]::GetProcessById([int]$childId)
    $null = $shell.Handle
    [TerminalWindowInput]::Text($handle, '"DRAFT-')
    $null = Wait-Text 'DRAFT-\s*$'

    $tab = (Find-Tab 'PowerShell').Current.BoundingRectangle
    $x = $tab.Left + $tab.Width / 2
    $y = $tab.Top + $tab.Height / 2
    $cmd = (Find-Tab '命令提示符').Current.BoundingRectangle
    Move-Session $x $y ($cmd.Left + $cmd.Width / 2) $y $handle -RightCancel -WhileHeld {
        $null = Wait-Text 'CMD-\s*$' 3
    }
    Wait-Tab 'PowerShell'
    $null = Wait-Text 'DRAFT-\s*$'
    Focus-Terminal
    if (Find-Control '重命名标签页' ([System.Windows.Automation.ControlType]::MenuItem)) {
        throw 'Right-click cancellation opened a tab menu'
    }
    # Crossing back and out again must not end mouse capture or leave a stale popup.
    Move-Session $x $y $outsideX $outsideY -Cancel -TearOff -WhileHeld {
        $null = Wait-TearPreview $outsideX $outsideY
        [WorkspaceWindows]::Move($x, $y, $homeHandle)
        Wait-TearPreviewHidden
        [WorkspaceWindows]::Move($outsideX, $outsideY, [IntPtr]::Zero)
    }
    Wait-Tab 'PowerShell'
    Focus-Terminal
    $null = Wait-Text 'DRAFT-\s*$'
    $preview = Move-Session ($x - 12) $y $outsideX $outsideY -TearOff
    $null = Wait-For { !(Find-Tab 'PowerShell') } 'task left original window'
    Wait-Tab '命令提示符'
    $null = Wait-Text 'CMD-\s*$'
    $body = $homeWindow.FindFirst($tree::Descendants, $documents).Current.BoundingRectangle
    Wait-DetachedShell $preview
    $detached = $handle
    Select-WorkspaceContent $homeHandle
    Send-Line '%ZT_MOVE%'
    $null = Wait-Text '(?m)^CMD-kept\s*$'
    [TerminalWindowInput]::Text($handle, 'echo JOINED-')
    $null = Wait-Text 'JOINED-\s*$'
    Test-CompactDrop $detached $body
    Select-WorkspaceContent $detached
    Send-Line '$PID"'
    $null = Wait-Text "(?m)^DRAFT-$childId\s*$"
    Write-Output 'PASS right-click cancelled a tab hover, Escape cancelled a tear-off and both original shells completed their own drafts'

    Test-ZoomDrop $detached $body
    $null = Wait-For {
        $panes = Get-SplitPanes
        $panes -and $panes[1].Current.HasKeyboardFocus -and (Find-Button '关闭窗格 PowerShell')
    } 'lower pane focused after cross-window split'
    Send-Line '"SPLIT-$PID"'
    $null = Wait-For {
        (Get-SplitPanes)[1].GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty) -match "(?m)^SPLIT-$childId\s*$"
    } 'PowerShell still running in the lower pane'
    $top = (Get-SplitPanes)[0].Current.BoundingRectangle
    $bottom = (Get-SplitPanes)[1].Current.BoundingRectangle
    $close = (Find-Button '关闭窗格 PowerShell').Current.BoundingRectangle
    $headerX = $bottom.Left + $bottom.Width / 2
    $headerY = $close.Top + $close.Height / 2
    Move-Session $headerX $headerY ($top.Right - 12) ($top.Top + $top.Height / 2) $handle -RightCancel
    $null = Wait-For {
        $panes = Get-SplitPanes
        $panes -and $panes[1].Current.HasKeyboardFocus -and $panes[1].Current.BoundingRectangle.Top -eq $bottom.Top
    } 'right-click retained the lower pane and its focus'
    Move-Session $headerX $headerY $outsideX $outsideY -TearOff -RightCancel
    $null = Wait-For { (Get-SplitPanes)[1].Current.HasKeyboardFocus } 'right-click cancelled the pane preview'
    $preview = Move-Session $headerX $headerY $outsideX $outsideY -TearOff
    Wait-Tab '命令提示符'
    $null = Wait-For { $window.FindAll($tree::Descendants, $documents).Count -eq 1 } 'one terminal left after moving the pane'
    Wait-DetachedShell $preview
    Write-Output 'PASS non-activating, click-through desktop previews matched detached tabs and panes and cleared after Escape and right-click'
    $null = Wait-Text "(?m)^SPLIT-$childId\s*$"
    Test-NumberedDrop
    Test-OverflowDrop
    Write-Output 'PASS cross-window split, pane tear-off, return to tab strip and automatic closure of both empty windows'

    [TerminalWindowInput]::Text($handle, '"SURVIVED-')
    $null = Wait-Text 'SURVIVED-\s*$'
    [TerminalWindowInput]::Chord($handle, @(17,16,114))
    $null = Wait-FindField
    Set-Field '查找终端内容' "BASE-$childId"
    Wait-FindCount '1 / 1'
    Select-TabItem '命令提示符'
    Wait-Tab '命令提示符'
    Focus-Terminal
    Send-Line '%ZT_MOVE%'
    $null = Wait-Text '(?m)^JOINED-kept\s*$'
    Invoke-TabMenuItem 'PowerShell' '移至新窗口'
    $null = Wait-For { !(Find-Tab 'PowerShell') } 'background tab left via menu'
    Wait-Tab '命令提示符'
    Wait-Workspace $homeHandle
    Set-WorkspaceSide -Right
    Wait-Tab 'PowerShell'
    Close-OriginalWorkspace $homeHandle
    $null = Wait-FindField
    Wait-FindCount '1 / 1'
    Set-Field '查找终端内容' 'no-such-match'
    Wait-FindCount '无匹配'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    Send-Line '$PID"'
    $null = Wait-Text "(?m)^SURVIVED-$childId\s*$"
    [TerminalWindowInput]::Chord($handle, @(17,16,70))
    $null = Wait-FindField
    Set-Field '查找终端内容' "SURVIVED-$childId"
    Wait-FindCount '1 / 1'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    [WorkspaceWindows]::Close($handle, $process.Id)
    if (!$process.WaitForExit(5000) -or $process.ExitCode -ne 0) { throw 'Last window did not exit normally' }
    if (!$shell.WaitForExit(5000)) { throw 'Last window left the transferred shell running' }
    Write-Output 'PASS background tab menu, retained CMD and PowerShell drafts, search and process lifetime after closing the original'
} finally {
    if ($process) {
        if (!$process.HasExited) { $process.Kill(); $process.WaitForExit() }
        $process.Dispose()
    }
    if ($shell) { $shell.Dispose() }
    Remove-TestWindowState $stage -RemoveDirectory
}
