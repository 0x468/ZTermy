#Requires -Version 5.1
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Lab,
    [switch]$Clipboard
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')
. (Join-Path $PSScriptRoot 'terminal-input.ps1')
. (Join-Path $PSScriptRoot 'ssh-fields.ps1')
. (Join-Path $PSScriptRoot 'ssh-file-window.ps1')
. (Join-Path $PSScriptRoot 'ssh-test-link.ps1')

function Test-MuxSession {
    $state = Invoke-FixtureCommand "$tmuxPath if $hasSession; then echo present; else echo absent; fi"
    if ($state -contains 'present') { return $true }
    if ($state -contains 'absent') { return $false }
    throw 'Unexpected response while checking the named tmux session'
}

function Connect-MuxSession([switch]$ViaLink) {
    if ($ViaLink) {
        Set-Field '主机' '127.0.0.1'
        Set-Field '端口' ([string]$listener.LocalEndpoint.Port)
    } else {
        Set-Field '主机' $fixture.host
        Set-Field '端口' ([string]$fixture.port)
    }
    Set-Field '用户名' $fixture.key_user
    Select-TabItem '私钥登录'
    Set-Field '私钥文件' $fixture.private_key
    $locale = Open-TerminalOption '请求 UTF-8 字符环境'
    $locale.Toggle()
    $null = Wait-For { $locale.Current.ToggleState -eq 'On' } 'request UTF-8 in tmux'
    Set-Field 'tmux 会话' $session
    $null = Wait-For { (Read-Field 'tmux 会话') -ceq $session } 'named tmux session'
    (Find-Button '终端选项').GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
    $null = Wait-For { !(Find-Control 'tmux 会话' ([System.Windows.Automation.ControlType]::Edit)) } 'collapsed options'
    Invoke-Button '连接'
    if ($ViaLink) { $script:heldLink = Accept-TestLink }
    $null = Wait-For { Find-Button '信任并连接' } 'first-use host identity'
    if (!($fingerprints | Where-Object { $window.FindFirst($tree::Descendants, (Named $_)) })) {
        throw 'Host fingerprint mismatch'
    }
    Invoke-Button '信任并连接'
}

function Read-MuxClient {
    $ids = @(Invoke-FixtureCommand "$tmuxPath tmux -L ztermy list-clients -t '=$session' -F '#{client_pid}'")
    if ($ids.Count -ne 1 -or $ids[0] -notmatch '^[1-9][0-9]*$') { throw 'Expected one control client' }
    $ids[0]
}

function Test-MuxReconnect([string]$ShellPid) {
    $old = Read-MuxClient
    $heldLink.DropLocalClient()
    $null = Wait-For { Find-Button '重新连接' } 'local SSH loss'
    if ((Read-MuxClient) -ne $old) { throw 'The server did not retain its old client' }
    Invoke-Button '重新连接'
    $next = Accept-TestLink
    try {
        $null = Wait-For {
            if (Find-Button '接管并连接') { throw 'Reconnect did not recognize its own client' }
            !(Find-Button '重新连接') -and !(Find-Button '取消') -and (Read-Terminal) -match "ZT-OPEN-$ShellPid-$token"
        } 'automatic reconnect to the same pane'
        if ((Read-MuxClient) -eq $old) { throw 'The old controller was not replaced' }
        Focus-Terminal
        Send-Line ' printf "ZT-AUTO-%s-%s-END\n" "$$" "$zt_probe"'
        $null = Wait-Text "(?m)^ZT-AUTO-$ShellPid-$token-END\s*$"
        $heldLink.Dispose()
        $script:heldLink = $next
        $next = $null
        $heldLink.DropLocalClient()
        $null = Wait-For { Find-Button '重新连接' } 'second local SSH loss before restart'
        Write-Host 'PASS one-sided SSH loss recovered the same shell without prompting or duplicating clients'
    } finally {
        if ($next) { $next.Dispose() }
    }
}

function Read-MuxGrid([string]$Label) {
    $size = Invoke-FixtureCommand "$tmuxPath tmux -L ztermy list-panes -t =$session -F '#{pane_height} #{pane_width}'"
    if ($size -notmatch '^\d+ \d+$') { throw 'Invalid tmux pane size' }
    # The server can publish the new geometry before its PTY has received SIGWINCH.
    Send-Line (' for i in $(seq 40); do [ "$(stty size)" = "{0}" ] && break; sleep .05; done; printf "{1}-%s-END\n" "$(stty size)"' -f $size, $Label)
    $match = Wait-Text "(?m)^$Label-([0-9]+) ([0-9]+)-END\s*$"
    if ("$($match.Groups[1].Value) $($match.Groups[2].Value)" -ne $size) { throw "PTY did not reach $size" }
    [System.Management.Automation.Host.Size]::new($match.Groups[2].Value, $match.Groups[1].Value)
}

function Test-FirstPaste {
    Add-Type -AssemblyName System.Windows.Forms
    $data = [Windows.Forms.Clipboard]::GetDataObject()
    if ($data -and ($data.GetFormats($false) | Where-Object { $_ -notin 'UnicodeText', 'Text', 'OEMText', 'Locale' })) {
        throw 'First-paste test requires an empty or plain-text clipboard'
    }
    $original = [Windows.Forms.Clipboard]::GetText()
    $probe = " zt_pasted=executed`r`n echo pasted-$token"
    try {
        [Windows.Forms.Clipboard]::SetText($probe)
        [TerminalWindowInput]::Chord($handle, @(17,16,86))
        $null = Wait-Text "pasted-$token"
        [TerminalWindowInput]::Chord($handle, @(17,67))
        $null = Wait-Text '\^C'
        Send-Line ' printf "ZT-PASTE-%s-END\n" "${zt_pasted-unset}"'
        $state = Wait-Text '(?m)^ZT-PASTE-(unset|executed)-END\s*$'
        if ($state.Groups[1].Value -ne 'unset') { throw 'Bash executed the first pasted line before Enter' }
        Write-Host 'PASS the first multiline paste after reattach did not run a command in Bash'
    } finally {
        if ([Windows.Forms.Clipboard]::GetText() -ceq $probe) {
            if ($original) { [Windows.Forms.Clipboard]::SetText($original) }
            else { [Windows.Forms.Clipboard]::Clear() }
        }
    }
}

function Invoke-MuxWindow([string]$ExpectedPid, [switch]$Busy) {
    # Independent data directories prevent a local restore from satisfying the test.
    $stageName = 'ztermy-ssh-mux-' + [guid]::NewGuid().ToString('N')
    $stage = [IO.Directory]::CreateDirectory((Join-Path $tempRoot $stageName)).FullName
    $process = $null
    try {
        $start.WorkingDirectory = $stage
        $start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $stage
        $process = [Diagnostics.Process]::Start($start)
        $window = Wait-ForSshWindow
        $handle = [IntPtr]$window.Current.NativeWindowHandle
        Connect-MuxSession -ViaLink:(!$Busy -and !$ExpectedPid)
        if ($Busy) {
            $null = Wait-For { Find-Button '接管并连接' } 'offer explicit takeover'
            [TerminalWindowInput]::PressKeys($handle, 27)
            $null = Wait-For { (Find-Button '连接') -and !(Find-Button '接管并连接') } 'cancel takeover'
            if (!$process.CloseMainWindow() -or !$process.WaitForExit(5000) -or $process.ExitCode -ne 0) {
                throw 'Busy session window did not close cleanly'
            }
            Write-Host 'PASS canceling a second client left the current connection alone'
            return
        }
        if ($ExpectedPid) {
            $null = Wait-For { Find-Button '接管并连接' } 'confirm replacement after restart'
            Invoke-Button '接管并连接'
        }
        Focus-Terminal
        if (!$ExpectedPid) {
            Send-Line ' unset HISTFILE; printf "ZT-LOCALE-%s-END\n" "$LC_CTYPE"'
            $null = Wait-Text '(?m)^ZT-LOCALE-C\.UTF-8-END\s*$'
            Send-Line (' zt_probe={0}; printf "ZT-OPEN-%s-%s\n" "$$" "$zt_probe"' -f $token)
            $first = Wait-Text '(?m)^ZT-OPEN-([1-9][0-9]*)-([a-f0-9]{12})\s*$'
            if ($first.Groups[2].Value -cne $token) { throw 'Initial shell variable mismatch' }
            $owner = Read-MuxClient
            Invoke-MuxWindow -Busy
            if ((Read-MuxClient) -ne $owner) { throw 'Cancellation displaced the existing client' }
            Test-MuxReconnect $first.Groups[1].Value
            return $first.Groups[1].Value
        }

        $null = Wait-Text "(?m)^ZT-OPEN-$ExpectedPid-$token\s*$"
        if ($Clipboard) { Test-FirstPaste }
        # Only the reattached shell receives this command. It contains neither expected value.
        Send-Line ' printf "ZT-RESUME-%s-%s-END\n" "$$" "$zt_probe"'
        $second = Wait-Text '(?m)^ZT-RESUME-([1-9][0-9]*)-([a-f0-9]*)-END\s*$'
        if ($second.Groups[1].Value -cne $ExpectedPid -or $second.Groups[2].Value -cne $token) {
            throw 'Reopening the named session lost the remote shell PID or its variable'
        }
        $original = Read-MuxGrid 'ORIGINAL'
        $terminal = Find-Control '终端' ([System.Windows.Automation.ControlType]::Document)
        $before = $terminal.Current.BoundingRectangle
        $scale = [TerminalWindowInput]::GetDpiForWindow($handle) / 96
        [TerminalWindowInput]::Resize($handle, [int](720 * $scale), [int](480 * $scale))
        $null = Wait-For {
            $rect = $terminal.Current.BoundingRectangle
            $rect.Width -lt $before.Width -and $rect.Height -lt $before.Height
        } 'resized terminal viewport'
        $smaller = Read-MuxGrid 'SMALL'
        if ($smaller.Width -ge $original.Width -or $smaller.Height -ge $original.Height) {
            throw "Remote tmux grid did not shrink ($original -> $smaller)"
        }
        Send-Line ' printf "ZT-UTF8-%s-END\n" "中文"'
        $null = Wait-Text '(?m)^ZT-UTF8-中文-END\s*$'
        Write-Host "PASS screen snapshot, Chinese input and tmux grid $original -> $smaller"
        Send-Line 'exit'
        $null = Wait-For { Find-Button '重新连接' } 'remote shell exit'
        if (!$process.CloseMainWindow() -or !$process.WaitForExit(5000) -or $process.ExitCode -ne 0) {
            throw 'SSH tmux test window did not close cleanly'
        }
    } finally {
        if ($process) {
            # Simulate losing the first client without sending exit to its shell.
            if (!$process.HasExited) { $process.Kill(); $process.WaitForExit() }
            $process.Dispose()
        }
        $owned = Get-Item -LiteralPath $stage
        if ($owned.Parent.FullName -eq $tempRoot -and $owned.Name -eq $stageName) {
            Remove-Item -LiteralPath $owned.FullName -Recurse -Force
        }
    }
}

if ($Clipboard -and [Threading.Thread]::CurrentThread.GetApartmentState() -ne 'STA') {
    throw 'Use powershell.exe -STA for the clipboard test'
}
$fixture = Get-Content -LiteralPath (Join-Path $Lab 'settings.json') -Raw -Encoding UTF8 | ConvertFrom-Json
$knownHosts = (Resolve-Path -LiteralPath (Join-Path $Lab 'known_hosts')).ProviderPath
$fingerprints = @(Get-LabFingerprints $fixture $knownHosts)
$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Executable).ProviderPath)
$start.UseShellExecute = $false
$start.EnvironmentVariables['ZTERMY_TEST_ISOLATED_SHELLS'] = '1'
$tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$session = 'zt-' + [guid]::NewGuid().ToString('N')
$token = [guid]::NewGuid().ToString('N').Substring(0, 12)
$tmuxPath = 'export PATH=$PATH:$HOME/.local/bin; command -v tmux >/dev/null || exit 1;'
$hasSession = "tmux -L ztermy has-session -t =$session 2>/dev/null"
if (Test-MuxSession) { throw 'Refusing to use an existing tmux session' }
$listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
$heldLink = $null
try {
    $listener.Start()
    $shellPid = Invoke-MuxWindow
    if (!(Test-MuxSession)) { throw 'Named tmux session disappeared with the first client' }
    Invoke-MuxWindow -ExpectedPid $shellPid
    if (Test-MuxSession) { throw 'Shell exit left the test session running' }
    Write-Output 'PASS tmux preserved the remote shell PID and variable across a client restart, then closed on exit'
} catch {
    Invoke-FixtureCommand "$tmuxPath if $hasSession; then tmux -L ztermy kill-session -t =$session; fi"
    throw
} finally {
    if ($heldLink) { $heldLink.Dispose() }
    $listener.Stop()
}
