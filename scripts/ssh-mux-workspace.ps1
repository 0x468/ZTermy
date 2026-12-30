#Requires -Version 5.1
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Lab
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')
. (Join-Path $PSScriptRoot 'terminal-input.ps1')
. (Join-Path $PSScriptRoot 'split-input.ps1')
. (Join-Path $PSScriptRoot 'terminal-find.ps1')
. (Join-Path $PSScriptRoot 'ssh-fields.ps1')
. (Join-Path $PSScriptRoot 'ssh-file-window.ps1')
. (Join-Path $PSScriptRoot 'ssh-mux-navigation.ps1')
. (Join-Path $PSScriptRoot 'ssh-mux-actions.ps1')

function New-WorkspaceFixture {
    # Each command has multiple arguments, so tmux execs it directly. The two
    # Bash PIDs and the editor PID can be compared with the live pane PIDs.
    $setup = @'
set -e
zt_mux new-session -d -s NAME -n build -x 112 -y 28 -P -F '#{pane_pid}' env HISTFILE=/dev/null PS1=L- bash --noprofile --norc -i
zt_mux split-window -dh -t '=NAME:' -P -F '#{pane_pid}' env HISTFILE=/dev/null PS1=R- bash --noprofile --norc -i
zt_mux new-window -d -t '=NAME:' -n notes -P -F '#{pane_pid}' vi -N -u NONE -i NONE -n -c 'normal! iZT-EDITOR'
'@
    $setup = $setup.Replace('zt_mux', $tmux).Replace('NAME', $session).Replace("`r", '')
    $pids = @(Invoke-FixtureCommand ($muxPath + $setup))
    if ($pids.Count -ne 3 -or ($pids -notmatch '^[1-9][0-9]*$') -or ($pids | Sort-Object -Unique).Count -ne 3) {
        throw 'Expected distinct PIDs for two Bash panes and one unsaved Vim buffer'
    }
    $pids
}

function Read-WorkspaceFixture {
    $query = "if $tmux has-session -t '=$session' 2>/dev/null; then " +
        "$tmux display-message -p -t '=${session}:' '#{session_attached} #{W:#{P:#{pane_pid} }}'; else echo absent; fi"
    (Invoke-FixtureCommand ($muxPath + $query)).Trim()
}

function Connect-WorkspaceHost {
    Set-Field '主机' $fixture.host
    Set-Field '端口' ([string]$fixture.port)
    Set-Field '用户名' $fixture.key_user
    Select-TabItem '私钥登录'
    Set-Field '私钥文件' $fixture.private_key
    Invoke-Button '连接'
    $null = Wait-For { Find-Button '信任并连接' } 'first-use host identity'
    if (!($fingerprints | Where-Object { $window.FindFirst($tree::Descendants, (Named $_)) })) {
        throw 'Host fingerprint mismatch'
    }
    Invoke-Button '信任并连接'
    Wait-Tab $keyTitle
    Wait-SessionStatus $keyTitle
    Focus-Terminal
}

function Open-WorkspaceManager {
    [TerminalWindowInput]::Chord($handle, @(17,16,85))
    $null = Wait-For {
        $field = Find-Control $search ([System.Windows.Automation.ControlType]::Edit)
        $field -and $field.Current.HasKeyboardFocus
    } 'Ctrl+Shift+U focused the remote session search'
    Set-Field $search $session
    $null = Wait-For { (Read-Field $search) -ceq $session } 'exact remote session name'
}

function Get-WorkspaceTabs {
    $window.FindAll($tree::Descendants, $tabs) | Where-Object { $_.Current.Name -like "*$session*" }
}

function Switch-WorkspaceTab {
    $target = Wait-For {
        $items = @(Get-WorkspaceTabs)
        if ($items.Count -eq 2) {
            $other = @($items | Where-Object {
                !$_.GetCurrentPropertyValue([System.Windows.Automation.SelectionItemPattern]::IsSelectedProperty)
            })
            if ($other.Count -eq 1) { $other[0] }
        }
    } 'another native tab for the second tmux window'
    $name = $target.Current.Name
    Click-VisibleControl $target
    Wait-Tab $name
}

function Wait-WorkspaceSplit([int]$TabCount = 2) {
    $null = Wait-For {
        $pair = Get-SplitPanes
        $pair -and $pair[0].Current.BoundingRectangle.Right -lt $pair[1].Current.BoundingRectangle.Left -and
            @(Get-WorkspaceTabs).Count -eq $TabCount
    } "$TabCount native tmux tabs and two side-by-side terminal documents"
}

function Read-WorkspacePane($Pane) {
    $Pane.GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty)
}

function Test-WorkspacePanes([switch]$Resume) {
    Wait-WorkspaceSplit
    $labels = @(Get-WorkspaceTabs | ForEach-Object { $_.Current.Name })
    if (!($labels -match 'build') -or !($labels -match 'notes')) { throw 'Named tmux windows lost their tab titles' }
    $prefix = if ($Resume) { 'BACK' } else { 'OPEN' }
    foreach ($index in 0,1) {
        $tag = "$index-$token"
        (Get-SplitPanes)[$index].SetFocus()
        $null = Wait-For { (Get-SplitPanes)[$index].Current.HasKeyboardFocus } "focused shell pane $index"
        if ($Resume) {
            # No PID or variable value in the command sent to the resumed shell.
            Send-Line ' echo BACK-$$-$zt'
        } else {
            Send-Line (' zt={0}; echo OPEN-$$-$zt' -f $tag)
        }
        $expected = "$prefix-$($shells[$index])-$tag"
        $null = Wait-For {
            $pair = Get-SplitPanes
            $pair -and (Read-WorkspacePane $pair[$index]) -match "(?m)^$expected\s*$"
        } "shell $index returned its own PID and variable"
    }
    $pair = Get-SplitPanes
    foreach ($index in 0,1) {
        if ((Read-WorkspacePane $pair[$index]) -match "(?m)^$prefix-$($shells[1 - $index])-") {
            throw "Another pane's terminal output reached pane $index"
        }
    }
}

function Test-WorkspaceEditor([switch]$Resume) {
    Switch-WorkspaceTab
    $null = Wait-For { $window.FindAll($tree::Descendants, $documents).Count -eq 1 } 'single editor pane'
    Focus-Terminal
    $before = if ($Resume) { 'ZT-EDITOR-EDIT' } else { 'ZT-EDITOR' }
    $null = Wait-Text "(?m)^$before\s*$"
    $suffix = if ($Resume) { '-BACK' } else { '-EDIT' }
    [TerminalWindowInput]::Text($handle, "A$suffix")
    $null = Wait-Text "(?m)^$before$suffix\s*$"
    [TerminalWindowInput]::PressKeys($handle, 27)
    Switch-WorkspaceTab
    Wait-WorkspaceSplit
}

function Disconnect-WorkspaceSession([string]$Pids, [switch]$ManagerOpen) {
    if (!$ManagerOpen) { Open-WorkspaceManager }
    $null = Wait-For { Find-Button "分离 $session" } 'detach only the active remote workspace'
    if (Find-Button "结束 $session") { throw 'Active session offered a destructive action' }
    Invoke-Button "分离 $session"
    Wait-Tab $keyTitle
    Focus-Terminal
    $null = Wait-For { !(Get-WorkspaceTabs) } 'all detached native tabs closed'
    $null = Wait-For { (Read-WorkspaceFixture) -ceq "0 $Pids" } 'same remote processes without a client'
}

function Test-WorkspaceBurst {
    $pair = Get-SplitPanes
    $pair[1].SetFocus()
    $null = Wait-For { (Get-SplitPanes)[1].Current.HasKeyboardFocus } 'focus for high output'
    Send-Line ' for n in {1..10}; do seq 1 10000; sleep .1; done; echo BURST-$$'
    $null = Wait-For { (Read-WorkspacePane (Get-SplitPanes)[1]) -match '(?m)^9999\s*$' } 'first burst'
    (Get-SplitPanes)[0].SetFocus()
    $null = Wait-For { (Get-SplitPanes)[0].Current.HasKeyboardFocus } 'focus while neighbor prints'
    Send-Line ' echo ALIVE-$$'
    $null = Wait-For {
        $pair = Get-SplitPanes
        (Read-WorkspacePane $pair[0]) -match '(?m)^ALIVE-\d+\s*$' -and
            (Read-WorkspacePane $pair[1]) -match '(?m)^BURST-\d+\s*$'
    } 'both PTYs responsive after 100000 lines'
    if ((Read-WorkspacePane (Get-SplitPanes)[0]) -match '(?m)^9999\s*$') { throw 'Burst leaked to another pane' }
    Write-Output 'PASS 100000-line burst and simultaneous input in a neighboring pane'
}

function Test-LiveWorkspace([string]$First) {
    # Put a unique line outside the viewport before splitting. The literal
    # searched for below is absent from the command and the local shell.
    Send-Line (' printf "OLD-%s-%s\n" line {0}; seq 1 90; echo READY-$$' -f $token)
    $null = Wait-Text "(?m)^READY-$First\s*$"
    [TerminalWindowInput]::Chord($handle, @(18,16,187))
    $null = Wait-For {
        $pair = Get-SplitPanes
        $pair -and $pair[1].Current.HasKeyboardFocus
    } 'a new remote pane on the right'
    Send-Line ' unset HISTFILE; echo RIGHT-$$'
    $second = Wait-For {
        if ((Read-WorkspacePane (Get-SplitPanes)[1]) -match '(?m)^RIGHT-([1-9][0-9]*)\s*$') { $Matches[1] }
    } 'the newly split Bash PID'
    [TerminalWindowInput]::Chord($handle, @(17,16,68))
    $null = Wait-For {
        @(Get-WorkspaceTabs).Count -eq 2 -and $window.FindAll($tree::Descendants, $documents).Count -eq 1
    } 'a new native tab for the remote window'
    Focus-Terminal
    Send-Line ' unset HISTFILE; echo WINDOW-$$'
    $third = (Wait-Text '(?m)^WINDOW-([1-9][0-9]*)\s*$').Groups[1].Value
    $expected = "$First $second $third"
    if ((Read-WorkspaceFixture) -cne "1 $expected") { throw 'Native split or duplicate opened an unrelated shell' }
    Send-Line ' vi -N -u NONE -i NONE -n -c "normal! iEDIT-AFTER-RESIZE"'
    $null = Wait-Text '(?m)^EDIT-AFTER-RESIZE\s*$'
    $scale = [TerminalWindowInput]::GetDpiForWindow($handle) / 96
    [TerminalWindowInput]::Resize($handle, [int](914 * $scale), [int](596 * $scale))
    Disconnect-WorkspaceSession $expected
    Open-WorkspaceManager
    $null = Wait-For { Find-Button "接回 $session" } 'the matching session is ready for Enter'
    [TerminalWindowInput]::PressKeys($handle, 13)
    $null = Wait-For { @(Get-WorkspaceTabs).Count -eq 2 } 'Enter to attach a matching session'
    $null = Wait-Text '(?m)^EDIT-AFTER-RESIZE\s*$'
    Send-Line ':q!'
    $null = Wait-Text "(?m)^WINDOW-$third\s*$"
    Switch-WorkspaceTab
    Wait-WorkspaceSplit
    (Get-SplitPanes)[0].SetFocus()
    $null = Wait-For { (Get-SplitPanes)[0].Current.HasKeyboardFocus } 'active left pane'
    [TerminalWindowInput]::Chord($handle, @(17,16,114))
    $null = Wait-FindField
    [TerminalWindowInput]::Text($handle, "OLD-line-$token")
    Wait-FindCount '1 / 1'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Test-WorkspaceBurst
    Disconnect-WorkspaceSession $expected
    Write-Output 'PASS live split and duplicate created remote PTYs, restored active window and searchable scrollback'
}

function Stop-WorkspaceSession([switch]$CheckCancel) {
    Open-WorkspaceManager
    Invoke-Button "结束 $session"
    if ($CheckCancel) {
        Invoke-Button '取消'
        $null = Wait-For { !(Find-Button '确认结束') } 'cancelled remote session termination'
        if ((Read-WorkspaceFixture) -cne "0 $($shells -join ' ')") { throw 'Cancellation lost a remote pane' }
        Invoke-Button "结束 $session"
    }
    Invoke-Button '确认结束'
    $null = Wait-For {
        $create = Find-Button '新建'
        $create -and $create.Current.IsEnabled -and !(Find-Button "接回 $session")
    } 'the closed session disappeared from the refreshed list'
    if ((Read-WorkspaceFixture) -cne 'absent') { throw 'Confirmed termination left the session running' }
}

$fixture = Get-Content -LiteralPath (Join-Path $Lab 'settings.json') -Raw -Encoding UTF8 | ConvertFrom-Json
$knownHosts = (Resolve-Path -LiteralPath (Join-Path $Lab 'known_hosts')).ProviderPath
$fingerprints = @(Get-LabFingerprints $fixture $knownHosts)
$authority = if ([int]$fixture.port -eq 22) { $fixture.host } else { "$($fixture.host):$($fixture.port)" }
$keyTitle = "$($fixture.key_user)@$authority"
$tabs = [System.Windows.Automation.PropertyCondition]::new(
    $element::ControlTypeProperty, [System.Windows.Automation.ControlType]::TabItem)
$search = '搜索或新建会话'
$session = 'ztw-' + [guid]::NewGuid().ToString('N').Substring(0, 16)
$token = [guid]::NewGuid().ToString('N').Substring(0, 6)
$muxPath = 'export PATH=$PATH:$HOME/.local/bin; command -v tmux >/dev/null || exit 1; '
$tmux = 'tmux -L ztermy -f /dev/null'
$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Executable).ProviderPath)
$start.UseShellExecute = $false
$start.EnvironmentVariables['ZTERMY_TEST_ISOLATED_SHELLS'] = '1'
if ((Read-WorkspaceFixture) -cne 'absent') { throw 'Refusing to reuse an existing session' }
$tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$stageName = 'ztermy-mux-workspace-' + [guid]::NewGuid().ToString('N')
$stage = [IO.Directory]::CreateDirectory((Join-Path $tempRoot $stageName)).FullName
$process = $null
try {
    $shells = @(New-WorkspaceFixture)
    $version = (Invoke-FixtureCommand ($muxPath + "$tmux display-message -p 'tmux #{version}'")).Trim()
    # The shell may retain its working directory briefly after the window exits.
    $start.WorkingDirectory = $tempRoot
    $start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $stage
    [IO.File]::WriteAllText((Join-Path $stage 'settings.json'), '{"startup":"restore"}')
    $process = [Diagnostics.Process]::Start($start)
    $window = Wait-ForSshWindow
    $handle = [IntPtr]$window.Current.NativeWindowHandle
    Connect-WorkspaceHost
    Invoke-Button '保存连接'
    $null = Wait-For { Find-Button '取消保存连接' } 'saved key account for offline history'
    Invoke-OccupiedWorkspace -ReplaceWhileOpen {
        Open-WorkspaceManager
        Invoke-Button "接管 $session"
    }
    Wait-WorkspaceSplit
    Disconnect-WorkspaceSession ($shells -join ' ')
    Write-Output 'PASS explicit takeover from the manager preserved all three PTYs'
    foreach ($resume in $false,$true) {
        Open-WorkspaceManager
        foreach ($toggle in '折叠', '展开') {
            $null = Wait-For {
                $row = Find-Button "$toggle $session"
                $row -and $row.FindFirst($tree::Descendants, (Named $version))
            } "server version inside $toggle $session"
            if ($toggle -eq '折叠') { Click-VisibleButton "$toggle $session" }
        }
        Invoke-Button "接回 $session"
        Test-WorkspacePanes -Resume:$resume
        Test-WorkspaceEditor -Resume:$resume
        if (!$resume) { Test-WorkspaceNavigation }
        Disconnect-WorkspaceSession ($shells -join ' ')
    }
    Write-Output 'PASS two SSH tabs, isolated Bash panes and an unsaved Vim buffer retained their PIDs and state after detach and reattach'
    Test-WorkspaceActions
    . (Join-Path $PSScriptRoot 'ssh-mux-history.ps1')
    Stop-WorkspaceSession -CheckCancel
    Invoke-Button '新建'
    $null = Wait-For { @(Get-WorkspaceTabs).Count -eq 1 } 'one native tab for the new remote session'
    Focus-Terminal
    Send-Line ' unset HISTFILE; echo CREATED-$$'
    $created = Wait-Text '(?m)^CREATED-([1-9][0-9]*)\s*$'
    Test-LiveWorkspace $created.Groups[1].Value
    Stop-WorkspaceSession
    Write-Output 'PASS cancel, confirm, recreate, detach and end through the SSH session manager'
    Set-Field $search ''
    $null = Wait-For { (Read-Field $search) -ceq '' } 'empty session search'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    Send-Line 'exit'
    $null = Wait-For { Find-Button '重新连接' } 'original ordinary SSH shell exit'
    if (!$process.CloseMainWindow() -or !$process.WaitForExit(5000) -or $process.ExitCode -ne 0) {
        throw 'SSH workspace window did not close cleanly'
    }
} finally {
    if ($process) {
        if (!$process.HasExited) { $process.Kill(); $process.WaitForExit() }
        $process.Dispose()
    }
    $owned = Get-Item -LiteralPath $stage
    if ($owned.Parent.FullName -eq $tempRoot -and $owned.Name -eq $stageName) {
        Remove-Item -LiteralPath $owned.FullName -Recurse -Force
    }
    Invoke-FixtureCommand ($muxPath + "if $tmux has-session -t '=$session' 2>/dev/null; then $tmux kill-session -t '=$session'; fi")
}
