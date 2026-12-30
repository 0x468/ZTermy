#Requires -Version 5.1
function Invoke-OccupiedWorkspace([scriptblock]$Open, [switch]$ReplaceWhileOpen) {
    # A second SSH process holds the session without touching the pane PTYs.
    $command = [Diagnostics.ProcessStartInfo]::new('ssh.exe')
    $command.UseShellExecute = $false
    $command.CreateNoWindow = $true
    $command.RedirectStandardInput = $true
    $command.RedirectStandardOutput = $true
    $command.Arguments = '-T -F NUL -o BatchMode=yes -o IdentitiesOnly=yes -o StrictHostKeyChecking=yes ' +
        ('-o "UserKnownHostsFile={0}" -i "{1}" -p {2} {3}@{4} ' -f $knownHosts, $fixture.private_key, $fixture.port, $fixture.key_user, $fixture.host) +
        $muxPath + "exec $tmux -u -C attach-session -t '=$session'"
    $peer = $null
    try {
        $old = $null
        do {
            $peer = [Diagnostics.Process]::Start($command)
            $peer.BeginOutputReadLine()
            $id = Wait-For {
                if ($peer.HasExited) { throw 'Could not attach the competing tmux client' }
                Invoke-FixtureCommand ($muxPath + "$tmux list-clients -t '=$session' -F '#{client_pid}'")
            } 'competing control client'
            if ($old) {
                if ($id -eq $old) { throw 'Expected a new control client' }
                Invoke-Button '接管并连接'
                $null = Wait-For {
                    $window.FindFirst($tree::Descendants, (Named 'tmux 会话的客户端已更换，请重新接回'))
                } 'stale confirmation left the manager open'
                Invoke-Button '刷新'
            }
            if ($old) { Invoke-Button "接管 $session" } else { & $Open }
            $null = Wait-For { Find-Button '接管并连接' } 'explicit takeover confirmation'
            if (!$ReplaceWhileOpen -or $old) { break }
            $old = $id
            $peer.StandardInput.Close()
            if (!$peer.WaitForExit(5000)) { throw 'Original client did not leave' }
            $peer.Dispose()
            $peer = $null
        } while ($true)
        if ($peer.HasExited) { throw 'Competing client disconnected before confirmation' }
        if ($old) {
            $clients = @(Invoke-FixtureCommand ($muxPath + "$tmux list-clients -t '=$session' -F '#{client_pid}'"))
            if ($clients.Count -ne 1 -or $clients[0] -ne $id -or (Get-WorkspaceTabs)) {
                throw 'A stale confirmation took over a new client'
            }
            Write-Output 'PASS same client count with a different owner invalidated the old confirmation'
        }
        Invoke-Button '接管并连接'
        if (!$peer.WaitForExit(5000) -or $peer.ExitCode -ne 0) { throw 'Old controller did not detach cleanly' }
    } finally {
        if ($peer -and !$peer.HasExited) {
            $peer.StandardInput.Close()
            if (!$peer.WaitForExit(3000)) { $peer.Kill(); $peer.WaitForExit() }
        }
        if ($peer) { $peer.Dispose() }
    }
}

function Invoke-WorkspaceAction([string]$Target, [string]$Action) {
    Click-VisibleButton "管理$Target"
    $item = Wait-For {
        Find-Control $Action ([System.Windows.Automation.ControlType]::MenuItem)
    } "remote command $Action"
    Click-VisibleControl $item
}

# Resolve UI addresses from live PIDs. A tmux server may use nonzero base
# indices, and a split can renumber the panes in the target window.
function Get-WorkspaceAddresses {
    $query = "$tmux display-message -p -t '=${session}:' '#{W:#{P:#{pane_pid}/#{window_index}.#{pane_index} }}'"
    $rows = (Invoke-FixtureCommand ($muxPath + $query)).Trim().Split(' ')
    foreach ($row in $rows) {
        $processId, $address = $row.Split('/')
        [pscustomobject]@{
            Process = $processId
            Address = $address
            Window = $address.Split('.')[0]
        }
    }
}

function Test-WorkspaceManagement {
    Open-WorkspaceManager
    Select-WorkspaceView '窗口布局图'
    Invoke-WorkspaceAction "会话 $session" '新建远端窗口'
    $null = Wait-For { Find-Button "恢复其余 $session" } 'the new remote window stayed hidden'
    $extra = @(Get-WorkspaceAddresses | Where-Object { $shells -notcontains $_.Process })
    if ($extra.Count -ne 1 -or @(Get-WorkspaceTabs).Count -ne 2) {
        throw 'Expected exactly one additional PTY and no additional local tab'
    }
    $scratch = $extra[0]
    $index = $scratch.Window
    $name = "scratch $token"
    Invoke-WorkspaceAction "窗口 $session $index" '重命名窗口'
    Set-Field '重命名窗口' $name
    $null = Wait-For { (Read-Field '重命名窗口') -ceq $name } 'the new name with an embedded space'
    Invoke-Button '保存'
    $query = "$tmux display-message -p -t '=${session}:$index' '#{window_name}'"
    $null = Wait-For {
        (Find-Button "管理窗口 $session $index") -and (Invoke-FixtureCommand ($muxPath + $query)) -ceq $name
    } 'renamed remote window and refreshed manager'

    Select-WorkspaceView '窗格列表'
    Invoke-WorkspaceAction "窗格 $session $($scratch.Address)" '向右拆分窗格'
    $sibling = Wait-For {
        $panes = @(Get-WorkspaceAddresses | Where-Object { $_.Window -eq $index })
        if ($panes.Count -eq 2) { $panes | Where-Object { $_.Process -ne $scratch.Process } }
    } 'the second PTY of the temporary window'
    Invoke-WorkspaceAction "窗格 $session $($sibling.Address)" '结束远端窗格'
    Invoke-Button '确认结束'
    $null = Wait-For {
        (Find-Button "管理窗格 $session $($scratch.Address)") -and
            !(Find-Button "管理窗格 $session $($sibling.Address)")
    } 'only the split PTY disappeared'
    if ((Read-WorkspaceFixture) -cne "1 $($shells -join ' ') $($scratch.Process)") {
        throw 'Ending the temporary pane affected another process or client'
    }

    Select-WorkspaceView '窗口布局图'
    Invoke-WorkspaceAction "窗口 $session $index" '结束远端窗口'
    Invoke-Button '确认结束'
    $null = Wait-For {
        (Find-Button "管理会话 $session") -and !(Find-Button "恢复其余 $session") -and
            !(Find-Button "管理窗口 $session $index")
    } 'the temporary window disappeared from the manager'
    if ((Read-WorkspaceFixture) -cne "1 $($shells -join ' ')") {
        throw 'Remote management replaced an original process or changed the attached client count'
    }
    Disconnect-WorkspaceSession ($shells -join ' ') -ManagerOpen
    Write-Output 'PASS created, renamed, split and ended a remote window while all original PTYs remained attached'
}

function Test-WorkspaceActions {
    $right = Get-WorkspaceAddresses | Where-Object { $_.Process -eq $shells[1] }
    Open-WorkspaceManager
    Select-WorkspaceView '窗口布局图'
    $thumbnail = "打开窗格 $session $($right.Address)"
    $null = Wait-For { Find-Button $thumbnail } 'expanded search result with a pane preview'
    Click-VisibleButton "折叠 $session"
    $null = Wait-For { !(Find-Button $thumbnail) } 'collapsed detached session'
    Click-VisibleButton "展开 $session"
    Invoke-Button $thumbnail
    Wait-WorkspaceSplit -TabCount 1
    $null = Wait-For {
        $pair = Get-SplitPanes
        $pair -and $pair[1].Current.HasKeyboardFocus -and
            (Read-WorkspacePane $pair[0]) -match "(?m)^BACK-$($shells[0])-0-$token\s*$" -and
            (Read-WorkspacePane $pair[1]) -match "(?m)^BACK-$($shells[1])-1-$token\s*$"
    } 'both original shells in the requested window with focus on the selected thumbnail'
    Disconnect-WorkspaceSession ($shells -join ' ')

    Open-WorkspaceManager
    Select-WorkspaceView '窗格列表'
    Invoke-WorkspaceAction "窗格 $session $($right.Address)" '在独立标签页打开窗格'
    $null = Wait-For {
        @(Get-WorkspaceTabs).Count -eq 1 -and $window.FindAll($tree::Descendants, $documents).Count -eq 1
    } 'a single remote pane without its sibling or editor'
    Focus-Terminal
    Send-Line ' echo SOLO-$$-$zt'
    $null = Wait-Text "(?m)^SOLO-$($shells[1])-1-$token\s*$"
    Open-WorkspaceManager
    Invoke-Button "恢复其余 $session"
    $null = Wait-For { @(Get-WorkspaceTabs).Count -eq 2 } 'the missing shell and editor on their original tabs'
    $null = Wait-Text '(?m)^ZT-EDITOR-EDIT-BACK\s*$'
    Switch-WorkspaceTab
    Wait-WorkspaceSplit
    $null = Wait-For {
        $pair = Get-SplitPanes
        $pair -and (Read-WorkspacePane $pair[0]) -match "(?m)^BACK-$($shells[0])-0-$token\s*$" -and
            (Read-WorkspacePane $pair[1]) -match "(?m)^SOLO-$($shells[1])-1-$token\s*$"
    } 'the recovered neighbor and already visible PTY share the native split'
    if ((Read-WorkspaceFixture) -cne "1 $($shells -join ' ')") {
        throw 'Opening one pane and restoring its neighbors changed the PTYs or client count'
    }
    Write-Output 'PASS attached one window, opened only the right pane, restored its sibling and unsaved editor'
    Test-WorkspaceManagement
}
