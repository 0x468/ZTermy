#Requires -Version 5.1
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Lab,
    [switch]$Mux,
    [switch]$DefaultOn,
    [ValidatePattern('^/[a-zA-Z0-9_./-]+$')][string]$NestedZsh,
    [switch]$ProbeTerm,
    [switch]$Delayed
)

$ErrorActionPreference = 'Stop'
foreach ($helper in 'ui-automation','terminal-input','split-input','ssh-fields','ssh-file-window','dock-window','ssh-test-link','ssh-file-navigation') {
    . (Join-Path $PSScriptRoot "$helper.ps1")
}
$fixture = Get-Content -LiteralPath (Join-Path $Lab 'settings.json') -Raw -Encoding UTF8 | ConvertFrom-Json
$knownHosts = (Resolve-Path -LiteralPath (Join-Path $Lab 'known_hosts')).ProviderPath
$fingerprints = @(Get-LabFingerprints $fixture $knownHosts)
$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Executable).ProviderPath)
$start.UseShellExecute = $false
$start.EnvironmentVariables['ZTERMY_TEST_ISOLATED_SHELLS'] = '1'
$session = 'zt-follow-' + [guid]::NewGuid().ToString('N')
$tmuxPath = 'export PATH=$PATH:$HOME/.local/bin; command -v tmux >/dev/null || exit 1;'
$hasSession = "tmux -L ztermy has-session -t =$session 2>/dev/null"

function Enter-Terminal {
    (Find-Control '终端' ([System.Windows.Automation.ControlType]::Document)).SetFocus()
    Focus-Terminal
}

function Assert-Folder([string]$Path) {
    if ($window.FindFirst($tree::Descendants, (Named '无法确认终端目录，已保留当前位置'))) {
        throw 'Directory lookup failed on the test shell'
    }
    Confirm-RemoteDirectory $Path
}

function Move-Shell([string]$Action, [string]$Marker, [string]$Expected, [string]$Folder) {
    Enter-Terminal
    Send-Line ($Action + ' && printf "ZF-' + $Marker + '-%s\n" "$PWD"')
    $null = Wait-Text ('(?m)^ZF-' + $Marker + '-' + [regex]::Escape($Expected) + '\s*$')
    if ($Folder -eq $Expected) {
        $null = Wait-For {
            if ($window.FindFirst($tree::Descendants, (Named '无法确认终端目录，已保留当前位置'))) {
                throw "Unavailable directory at $Marker"
            }
            Find-Button "子目录 · $Expected"
        } "follow $Marker"
    } else { Start-Sleep -Milliseconds 800 }
    Assert-Folder $Folder
}

if ($Mux) {
    $state = Invoke-FixtureCommand "$tmuxPath if $hasSession; then echo present; else echo absent; fi"
    if ($state -ne 'absent') { throw 'Refusing to use an existing session' }
}
function Close-FollowWindow {
    if (!$process.CloseMainWindow()) { throw 'Could not close the SSH window' }
    if ($split) {
        $null = Wait-For { Find-Button '全部关闭' } 'detach the two tmux panes'
        Invoke-Button '全部关闭'
    }
    if (!$process.WaitForExit(5000) -or $process.ExitCode -ne 0) {
        throw 'The SSH window did not exit cleanly'
    }
}

$openWindow = {
    $process = [Diagnostics.Process]::Start($start)
    $window = Wait-ForSshWindow
    $handle = [IntPtr]$window.Current.NativeWindowHandle
    if ($Delayed) {
        $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
        $listener.Start()
        Set-Field '主机' '127.0.0.1'
        Set-Field '端口' ([string]$listener.LocalEndpoint.Port)
    } else {
        Set-Field '主机' $fixture.host
        Set-Field '端口' ([string]$fixture.port)
    }
    if ($Mux) {
        Set-Field '用户名' $fixture.key_user
        Select-TabItem '私钥登录'
        Set-Field '私钥文件' $fixture.private_key
        $locale = Open-TerminalOption '请求 UTF-8 字符环境'
        if ($locale.Current.ToggleState -ne 'On') { $locale.Toggle() }
        $null = Wait-For { $locale.Current.ToggleState -eq 'On' } 'UTF-8 in tmux'
        Set-Field 'tmux 会话' $session
        $null = Wait-For { (Read-Field 'tmux 会话') -ceq $session } 'named tmux session'
        (Find-Button '终端选项').GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
    } else {
        Set-Field '用户名' $fixture.password_user
        $credential = Import-Clixml -LiteralPath (Join-Path $Lab 'password.clixml')
        Enter-Secret ($credential.GetNetworkCredential().Password)
        if ($ProbeTerm) { Enable-TerminalOption '使用 ztermy-sixel 终端描述' }
    }
    Invoke-Button '连接'
    if ($Delayed) { $link = Accept-TestLink }
    $null = Wait-For { Find-Button '信任并连接' } 'host identity prompt'
    if (!($fingerprints | Where-Object { $window.FindFirst($tree::Descendants, (Named $_)) })) {
        throw 'Host fingerprint mismatch'
    }
    Invoke-Button '信任并连接'
}

$stage = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) $session)).FullName
try {
    $start.WorkingDirectory = $stage
    $start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $stage
    if ($DefaultOn) { [IO.File]::WriteAllText((Join-Path $stage 'settings.json'), '{"follow_directory":true}') }
    . $openWindow
    Focus-Terminal
    if ($ProbeTerm) {
        Send-Line ' unset HISTFILE; if infocmp -x ztermy-sixel >/dev/null 2>&1; then expected=ztermy-sixel; else expected=xterm-256color; fi; [ "$TERM" = "$expected" ] && printf "ZF-TERM-%s\n" "$TERM"'
        $term = Wait-Text '(?m)^ZF-TERM-(xterm-256color|ztermy-sixel)\s*$'
        Write-Output "PASS terminal description matched installed entry ($($term.Groups[1].Value))"
    }
    Send-Line ' unset HISTFILE; cd /etc && printf "ZF-START-%s\n" "$PWD"'
    $null = Wait-Text '(?m)^ZF-START-/etc\s*$'
    Invoke-Button '远端文件'
    Wait-PanelButton '编辑远端路径'
    if (!$DefaultOn) {
        Wait-DirectoryFollow $false
        if ($Delayed) {
            $link.HoldReplies()
            try {
                [TerminalWindowInput]::Chord($handle, @(17,16,76))
                $null = Wait-For { $link.HoldingReply } 'one-shot lookup stalled'
                $null = Wait-For {
                    $window.FindFirst($tree::Descendants, (Named '无法确认终端目录，已保留当前位置'))
                } 'one-shot timeout'
            } finally { $link.ResumeReplies() }
            Wait-DirectoryFollow $false
            if ((Find-Button '后退').Current.IsEnabled) { throw 'Failed lookup changed history' }
        }
        [TerminalWindowInput]::Chord($handle, @(17,16,76))
        Wait-PanelButton '子目录 · /etc'
        Wait-DirectoryFollow $false
        Invoke-Button '后退'
        $null = Wait-For { !(Find-Button '子目录 · /etc') -and (Find-Button '上传').Current.IsEnabled } 'Back after one-shot lookup'
        Write-Output 'PASS Ctrl+Shift+L without OSC 7 kept follow disabled and preserved Back'
        Switch-DirectoryFollow $true
    }
    Wait-DirectoryFollow $true
    $null = Wait-For {
        if ($window.FindFirst($tree::Descendants, (Named '无法确认终端目录，已保留当前位置'))) { throw 'Initial lookup failed' }
        Find-Button '子目录 · /etc'
    } 'first directory without OSC 7'
    # Do not open the address field or refocus the panel between commands.
    Enter-Terminal
    foreach ($path in '/tmp','/usr','/etc') {
        Send-Line "cd $path"
        Wait-PanelButton "子目录 · $path"
        Focus-Terminal
    }
    Write-Output 'PASS consecutive plain cd commands without leaving the terminal'
    if ($NestedZsh) {
        Send-Line "PS1='ZF-ZSH> ' '$NestedZsh' -f"
        $null = Wait-Text '(?m)^ZF-ZSH>\s*$'
        Send-Line 'cd /var && printf "ZF-NESTED-%s\n" "$ZSH_VERSION"'
        $null = Wait-Text '(?m)^ZF-NESTED-\d'
        Wait-PanelButton '子目录 · /var'
        Send-Line 'cd /tmp'
        Wait-PanelButton '子目录 · /tmp'
        Send-Line 'exit'
        Wait-PanelButton '子目录 · /etc'
        Write-Output 'PASS nested zsh, consecutive cd, and return to the waiting Bash'
    }
    if ($Delayed) { $link.PacketDelayMs = 95 }
    try {
        # Queue the next command before the preceding prompt has necessarily arrived.
        Send-Line "bind 'set enable-bracketed-paste off'"
        Send-Line 'cd /tmp && printf "ZF-PLAIN-%s\n" "$PWD"'
        $null = Wait-Text '(?m)^ZF-PLAIN-/tmp\s*$'
        Wait-PanelButton '子目录 · /tmp'
        Send-Line 'cd /var'
        Wait-PanelButton '子目录 · /var'
        Send-Line 'sleep 1; cd /etc'
        Wait-PanelButton '子目录 · /etc'
        Focus-Terminal
        Send-Line "bind 'set enable-bracketed-paste on'"
        Write-Output 'PASS immediate and delayed cd without bracketed paste'
    } finally {
        if ($Delayed) { $link.PacketDelayMs = 0 }
    }
    Assert-Folder '/etc'
    Write-Output 'PASS first directory without shell setup'
    Move-Shell 'cd /tmp' 'TMP' '/tmp' '/tmp'
    Invoke-Button '后退'
    Wait-PanelButton '子目录 · /etc'
    Move-Shell ':' 'SAME' '/tmp' '/etc'
    Move-Shell 'sleep 1; cd /usr' 'LATE' '/usr' '/usr'
    Move-Shell 'pushd /etc' 'PUSH' '/etc' '/etc'
    Move-Shell 'popd' 'POP' '/usr' '/usr'
    Move-Shell 'cd -' 'PREV' '/etc' '/etc'
    Move-Shell 'zf_go() { cd /usr; }; zf_go' 'FUNC' '/usr' '/usr'
    Write-Output 'PASS directory stack, previous directory and shell function'
    if ($Mux) {
        $folder = "/tmp/zt-$($session.Substring(10,10)) 中文 #%"
        Invoke-FixtureCommand "mkdir -m 700 -- '$folder'"
        try {
            Move-Shell "cd -- '$folder'" 'UTF' $folder $folder
            Move-Shell 'cd /usr' 'RETURN' '/usr' '/usr'
        } finally {
            Invoke-FixtureCommand "rmdir -- '$folder'"
        }
        Write-Output 'PASS UTF-8, space and special characters'
    } else {
        # Distinguish a real report from the physical cwd, then invalidate it.
        Move-Shell 'printf "\033]7;file:///etc\007"' 'REPORT' '/usr' '/etc'
        Wait-DirectoryFollow $true
        Wait-PanelButton '子目录 · /etc'
        Move-Shell 'printf "\033]7;file://foreign.invalid/tmp\007"' 'INVALID' '/usr' '/usr'
        Wait-DirectoryFollow $true
        Write-Output 'PASS report precedence and fallback after a foreign report'
    }
    if (!$Mux) {
        # Two PTYs sharing a connection: a scan must not pick one by order.
        Enter-Terminal
        [TerminalWindowInput]::Chord($handle, @(17,16,68))
        $null = Wait-For { $screen = Read-Terminal; $screen -and !$screen.Contains('ZF-LATE-') } 'second terminal'
        Focus-Terminal
        Send-Line ' unset HISTFILE; cd /var && printf "ZF-SHARED-%s\n" "$PWD"'
        $null = Wait-Text '(?m)^ZF-SHARED-/var\s*$'
        if (!(Find-Button '编辑远端路径')) { Invoke-Button '远端文件' }
        Wait-PanelButton '编辑远端路径'
        if (!$DefaultOn) {
            Wait-DirectoryFollow $false
            (Find-Button '跟随终端目录').GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
            Wait-DirectoryFollow $true
        }
        $null = Wait-For {
            $window.FindFirst($tree::Descendants, (Named '无法确认终端目录，已保留当前位置'))
        } 'ambiguous PTYs kept separate'
        if ((Find-Button '子目录 · /usr') -or (Find-Button '子目录 · /var')) {
            throw 'The second panel guessed a directory under ambiguity'
        }
        Invoke-Button '关闭标签页'
        $null = Wait-Text '(?m)^ZF-LATE-/usr\s*$'
        Wait-DirectoryFollow $true
        Move-Shell 'cd /var' 'RECOVER' '/var' '/var'
        Move-Shell 'cd /usr' 'BACK' '/usr' '/usr'
        Write-Output 'PASS shared PTY ambiguity and recovery'
    }
    Switch-DirectoryFollow $false
    Move-Shell 'cd /etc' 'OFF' '/etc' '/usr'
    if ($Delayed) {
        foreach ($cancel in $true,$false) {
            $link.HoldReplies()
            try {
                Switch-DirectoryFollow $true
                $null = Wait-For { $link.HoldingReply } 'directory probe stalled'
                if ($cancel) {
                    Switch-DirectoryFollow $false
                } else {
                    $null = Wait-For {
                        $window.FindFirst($tree::Descendants, (Named '无法确认终端目录，已保留当前位置'))
                    } 'directory timeout retained the old list'
                }
            } finally { $link.ResumeReplies() }
            Start-Sleep -Milliseconds 400
            Confirm-RemoteDirectory '/usr'
        }
        Move-Shell 'cd /tmp' 'AFTER' '/tmp' '/tmp'
        Write-Output 'PASS cancelled and timed-out lookups ignored late replies and recovered'
    }
    if ($DefaultOn -and !$Delayed) {
        Enter-Terminal
        Send-Line 'vi -N -u NONE -i NONE -n -c "normal! iZF-EDITOR"; printf "ZF-%s\n" QUIT'
        $null = Wait-Text '(?m)^ZF-EDITOR\s*$'
        Switch-DirectoryFollow $true
        $null = Wait-For {
            $window.FindFirst($tree::Descendants, (Named '无法确认终端目录，已保留当前位置'))
        } 'no directory guessed for the foreground editor'
        Confirm-RemoteDirectory '/usr'
        Enter-Terminal
        [TerminalWindowInput]::Text($handle, '0rX')
        $null = Wait-Text '(?m)^XF-EDITOR\s*$'
        Send-Line ':q!'
        $null = Wait-Text '(?m)^ZF-QUIT\s*$'
        Wait-PanelButton '子目录 · /etc'
        Assert-Folder '/etc'
        Write-Output 'PASS Vim kept its input and follow resumed at the shell prompt'
        Switch-DirectoryFollow $false
        Move-Shell 'cd /usr' 'STOP' '/usr' '/etc'
    }
    if (!$Mux -and !$Delayed) {
        Enter-Terminal
        Send-Line 'exit'
        Wait-PanelButton '重新连接'
        Invoke-Button '重新连接'
        Enter-Secret ($credential.GetNetworkCredential().Password)
        [TerminalWindowInput]::Enter($handle)
        $null = Wait-For {
            $screen = Read-Terminal
            $screen -and !$screen.Contains('ZF-OFF-') -and !(Find-Button '重新连接')
        } 'fresh PTY after reconnect'
        Focus-Terminal
        Send-Line ' unset HISTFILE; cd /var && printf "ZF-NEW-%s\n" "$PWD"'
        $null = Wait-Text '(?m)^ZF-NEW-/var\s*$'
        Wait-PanelButton '远端文件'
        Invoke-Button '远端文件'
        Wait-PanelButton '编辑远端路径'
        if ($DefaultOn) {
            Wait-PanelButton '子目录 · /var'
            Assert-Folder '/var'
        } else {
            Wait-DirectoryFollow $false
            Assert-Folder '/usr'
        }
        Write-Output 'PASS reconnect respects the default and does not inherit the previous PTY'
    }
    if ($Mux -and $DefaultOn -and !$Delayed) {
        Enter-Terminal
        [TerminalWindowInput]::Chord($handle, @(18,16,187))
        $null = Wait-For {
            $pair = Get-SplitPanes
            $pair -and $pair[1].Current.HasKeyboardFocus
        } 'second native tmux pane'
        Send-Line ' unset HISTFILE; cd /var && echo ZF-R-$PWD'
        $null = Wait-For {
            (Get-SplitPanes)[1].GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty) -match '(?m)^ZF-R-/var\s*$'
        } 'right pane changed directory'
        if (!(Find-Button '编辑远端路径')) { Invoke-Button '远端文件' }
        Wait-PanelButton '子目录 · /var'
        Assert-Folder '/var'
        (Get-SplitPanes)[0].SetFocus()
        Switch-DirectoryFollow $true
        Wait-PanelButton '子目录 · /usr'
        Assert-Folder '/usr'
        (Get-SplitPanes)[1].SetFocus()
        Wait-PanelButton '子目录 · /var'
        Assert-Folder '/var'
        Write-Output 'PASS two active tmux panes kept separate paths and switches'
        $split = $true
        Close-FollowWindow
        $fresh = [IO.Directory]::CreateDirectory((Join-Path $stage 'reattach')).FullName
        $start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $fresh
        [IO.File]::WriteAllText((Join-Path $fresh 'settings.json'), '{"follow_directory":true}')
        . $openWindow
        $null = Wait-For {
            $pair = Get-SplitPanes
            $value = [System.Windows.Automation.ValuePattern]::ValueProperty
            $pair -and $pair[0].GetCurrentPropertyValue($value) -match 'ZF-STOP-/usr' -and
                $pair[1].GetCurrentPropertyValue($value) -match 'ZF-R-/var'
        } 'restored both tmux screens before switching the active pane'
        foreach ($i in 0,1) {
            (Get-SplitPanes)[$i].SetFocus()
            $null = Wait-For { (Get-SplitPanes)[$i].Current.HasKeyboardFocus } 'focus after reattach'
            if (!(Find-Button '编辑远端路径')) { Invoke-Button '远端文件' }
            Wait-DirectoryFollow $true
            $expected = @('/usr','/var')[$i]
            Wait-PanelButton "子目录 · $expected"
            Assert-Folder $expected
        }
        Write-Output 'PASS both tmux directories after detach and fresh attach'
    }
    Close-FollowWindow
    Write-Output "PASS follow including Back, unchanged prompt, slow command and opt-out (tmux=$Mux default=$DefaultOn)"
} finally {
    if ($link) { $link.Dispose() }
    if ($listener) { $listener.Stop() }
    if ($process -and !$process.HasExited) { $process.Kill(); $process.WaitForExit() }
    [IO.Directory]::Delete($stage, $true)
    if ($Mux) {
        Invoke-FixtureCommand "$tmuxPath if $hasSession; then tmux -L ztermy kill-session -t =$session || exit 1; fi; ! $hasSession"
    }
}
