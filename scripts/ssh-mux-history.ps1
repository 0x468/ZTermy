#Requires -Version 5.1
# This script shares the test stage, process and cleanup in ssh-mux-workspace.
. (Join-Path $PSScriptRoot 'workspace-window.ps1')
Open-WorkspaceManager
Invoke-Button "接回 $session"
$notesTab = Wait-For { Get-WorkspaceTabs | Where-Object { $_.Current.Name -match 'notes' } } 'Vim tab'
Click-VisibleControl (Get-WorkspaceTabs | Where-Object { $_.Current.Name -match 'build' })
Wait-WorkspaceSplit
Click-VisibleControl (Get-SplitPanes)[1]
$null = Wait-For { (Get-SplitPanes)[1].Current.HasKeyboardFocus } 'right pane before shutdown'
Select-TabItem $keyTitle
Wait-Tab $keyTitle
Focus-Terminal
$source = $notesTab.Current.BoundingRectangle
$target = $window.FindFirst($tree::Descendants, $documents).Current.BoundingRectangle
Move-SplitItem ($source.Left + $source.Width / 2) ($source.Top + $source.Height / 2) ($target.Left + $target.Width * 0.85) ($target.Top + $target.Height / 2)
$null = Wait-For {
    $pair = Get-SplitPanes
    $pair -and $pair[1].Current.HasKeyboardFocus -and (Read-WorkspacePane $pair[1]) -match '(?m)^ZT-EDITOR-EDIT-BACK\s*$'
} 'Vim beside the ordinary SSH shell'

$process.Refresh()
if (!$process.CloseMainWindow()) { throw 'Could not request mixed window close' }
$null = Wait-For { $window.FindFirst($tree::Descendants, (Named '结束 1 个普通终端，保留 3 个远端 tmux 窗格。')) } 'separate effects on SSH and tmux'
Invoke-Button '全部关闭'
if (!$process.WaitForExit(5000) -or $process.ExitCode -ne 0) { throw 'Mixed workspace exit failed' }
$process.Dispose()
$process = $null
$null = Wait-For { (Read-WorkspaceFixture) -ceq "0 $($shells -join ' ')" } 'remote shells survived shutdown'
$json = [IO.File]::ReadAllText((Join-Path $stage 'workspace.json'))
if ($json -match 'ZT-EDITOR|SOLO-|BACK-' -or $json.Contains((ConvertTo-Json -InputObject $fixture.private_key -Compress))) {
    throw 'Workspace recorded a private key path or terminal data'
}

$process = [Diagnostics.Process]::Start($start)
$window = Wait-For {
    $process.Refresh()
    if ($process.MainWindowHandle -eq [IntPtr]::Zero) { return }
    $candidate = $element::FromHandle($process.MainWindowHandle)
    if ($candidate.FindAll($tree::Descendants, (Button-Condition '连接 SSH')).Count -eq 2) { $candidate }
} 'two offline SSH panes after restart'
$handle = [IntPtr]$window.Current.NativeWindowHandle
if ($window.FindFirst($tree::Descendants, $documents) -or (Read-WorkspaceFixture) -cne "0 $($shells -join ' ')") {
    throw 'The mixed layout reconnected before the user requested it'
}
$launchers = $window.FindAll($tree::Descendants, (Button-Condition '连接 SSH')) | Sort-Object { $_.Current.BoundingRectangle.Left }
Invoke-OccupiedWorkspace { Click-VisibleControl $launchers[1] }
$null = Wait-For {
    (Find-Button '连接 SSH') -and $window.FindAll($tree::Descendants, $documents).Count -eq 1 -and
        (Read-Terminal) -match '(?m)^ZT-EDITOR-EDIT-BACK\s*$'
} 'Vim resumed in place without opening the neighboring ordinary shell'
Click-VisibleButton '连接 SSH'
$null = Wait-For {
    $pair = Get-SplitPanes
    $pair -and (Read-WorkspacePane $pair[1]) -match '(?m)^ZT-EDITOR-EDIT-BACK\s*$'
} 'ordinary SSH resumed to the left of Vim'
$buildTab = Get-WorkspaceTabs | Where-Object { $_.Current.Name -match 'build' }
Click-VisibleControl $buildTab
Wait-WorkspaceSplit -TabCount 1
$null = Wait-For {
    $pair = Get-SplitPanes
    $pair -and $pair[1].Current.HasKeyboardFocus -and (Read-WorkspacePane $pair[1]) -match "(?m)^BACK-$($shells[1])-1-$token\s*$"
} 'right Bash pane active after restart'
Send-Line ' echo AGAIN-$$-$zt'
$null = Wait-For {
    $pair = Get-SplitPanes
    $pair -and (Read-WorkspacePane $pair[0]) -match "(?m)^BACK-$($shells[0])-0-$token\s*$" -and
        (Read-WorkspacePane $pair[1]) -match "(?m)^AGAIN-$($shells[1])-1-$token\s*$"
} 'the same control client restored both original Bash panes in the second tab'
if ((Read-WorkspaceFixture) -cne "1 $($shells -join ' ')") { throw 'Reopening history replaced the remote PTYs' }
$original = $handle
$addresses = @(Get-WorkspaceAddresses)
Open-WorkspaceManager
Select-WorkspaceView '窗格列表'
Invoke-WorkspaceAction "窗格 $session $($addresses[1].Address)" '在新程序窗口打开窗格'
Wait-Workspace $original
$other = $handle
Focus-Terminal
Send-Line ' echo MOVED-$$-$zt'
$null = Wait-Text "(?m)^MOVED-$($shells[1])-1-$token\s*$"
Open-WorkspaceManager
Select-WorkspaceView '窗口布局图'
Invoke-Button "切换窗格 $session $($addresses[0].Address)"
Wait-Workspace $other
if ($handle -ne $original) { throw 'Jumping to a visible pane opened another workspace' }
Focus-Terminal
$null = Wait-Text "(?m)^BACK-$($shells[0])-0-$token\s*$"
Disconnect-WorkspaceSession ($shells -join ' ')
Close-OriginalWorkspace $other
Write-Output 'PASS dragging Vim into ordinary SSH, mixed close, offline restart and one-client in-place restore'
Write-Output 'PASS moving a live pane to a new window, jumping back and detaching across native windows'
