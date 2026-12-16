#Requires -Version 5.1
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Lab,
    [switch]$NavigationOnly,
    [switch]$SftpOnly,
    [switch]$DirectoryLoad,
    [ValidateRange(2, 1024)][int]$SixelFrames,
    [switch]$SilentLink,
    [switch]$Vim
)

$ErrorActionPreference = 'Stop'
trap {
    Write-Output $_.Exception.Message
    Write-Output $_.ScriptStackTrace
    exit 1
}
. (Join-Path $PSScriptRoot 'ui-automation.ps1')
. (Join-Path $PSScriptRoot 'terminal-input.ps1')
. (Join-Path $PSScriptRoot 'split-input.ps1')
. (Join-Path $PSScriptRoot 'dock-window.ps1')
. (Join-Path $PSScriptRoot 'workspace-window.ps1')
. (Join-Path $PSScriptRoot 'ssh-test-link.ps1')
. (Join-Path $PSScriptRoot 'ssh-file-window.ps1')
. (Join-Path $PSScriptRoot 'ssh-file-navigation.ps1')
. (Join-Path $PSScriptRoot 'ssh-create-folder.ps1')
. (Join-Path $PSScriptRoot 'ssh-transfer-progress.ps1')
. (Join-Path $PSScriptRoot 'ssh-fields.ps1')
. (Join-Path $PSScriptRoot 'ssh-forward.ps1')
. (Join-Path $PSScriptRoot 'sftp-editor-fixture.ps1')
$fixture = Get-Content -LiteralPath (Join-Path $Lab 'settings.json') -Raw | ConvertFrom-Json
$knownHosts = (Resolve-Path (Join-Path $Lab 'known_hosts')).Path
$fingerprints = @(Get-LabFingerprints $fixture $knownHosts)

$stage = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ('ztermy-ssh-' + [guid]::NewGuid().ToString('N')))).FullName
$directory = '.0-ztermy-ui-' + [guid]::NewGuid().ToString('N')
$payload = Join-Path $stage 'payload.bin'
$download = Join-Path $stage 'progress-download.bin'
$created = $false
$listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
$link = $null
$keyLink = $null
try {
    $keyHome = (Invoke-FixtureCommand 'pwd').Trim()
    Invoke-FixtureCommand "mkdir -m 700 -- $directory"
    $created = $true
    $bytes = New-Object byte[] (2MB)
    [Random]::new(42).NextBytes($bytes)
    [IO.File]::WriteAllBytes($payload, $bytes)
    $listener.Start()
    $port = $listener.LocalEndpoint.Port
    $start = [Diagnostics.ProcessStartInfo]::new($Executable)
    $start.UseShellExecute = $false
    $start.WorkingDirectory = $stage
    $start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $stage
    $start.EnvironmentVariables['ZTERMY_TEST_ISOLATED_SHELLS'] = '1'
    $focusedRun = $NavigationOnly -or $DirectoryLoad -or $SixelFrames -or $SftpOnly
    if (!$focusedRun -or $SftpOnly) { New-EditorFixture $start $stage }
    $process = [Diagnostics.Process]::Start($start)
    try {
        $window = Wait-ForSshWindow
        $handle = [IntPtr]$window.Current.NativeWindowHandle
        Set-Field '主机' '127.0.0.1'
        Set-Field '端口' ([string]$port)
        Set-Field '用户名' $fixture.key_user
        $tab = Wait-For { Find-Control '私钥登录' ([System.Windows.Automation.ControlType]::TabItem) } 'key authentication tab'
        $tab.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).Select()
        Set-Field '私钥文件' $fixture.private_key
        Enable-TerminalOption '请求 UTF-8 字符环境'
        Invoke-Button '连接'
        $link = Accept-TestLink
        $null = Wait-For { Find-Button '信任并连接' } 'host identity prompt'
        $verified = $fingerprints | Where-Object { $window.FindFirst($tree::Descendants, (Named $_)) }
        if (-not $verified) { throw 'Host fingerprint mismatch' }
        Invoke-Button '信任并连接'
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '终端')) } 'terminal surface'
        . (Join-Path $PSScriptRoot 'ssh-selection.ps1')
        if (!$focusedRun) { Test-SshTabCompletion }
        . (Join-Path $PSScriptRoot 'ssh-graphics.ps1')
        if ($SftpOnly) {
            . (Join-Path $PSScriptRoot 'sftp-window.ps1')
            Test-SftpWorkspace
        } elseif ($SixelFrames) {
            Focus-Terminal
            Test-SixelWindow -Frames $SixelFrames
        } elseif ($DirectoryLoad) {
            . (Join-Path $PSScriptRoot 'ssh-directory-load.ps1')
            Test-DirectoryLoad $directory $link
        } else {
            Test-FileNavigation $keyHome $directory $stage $link
        }
        if ($focusedRun) {
            if (!$process.CloseMainWindow() -or !$process.WaitForExit(5000) -or $process.ExitCode -ne 0) {
                throw 'The SSH test window did not exit cleanly'
            }
            return
        }
        Test-FileLinks $keyHome $directory $stage $link
        Test-CreateFolder $directory $payload $link
        Test-TransferProgress $directory $stage $payload $download $link
        Focus-Terminal
        Test-SshSelectionScroll
        Test-SshHistoryKeys
        . (Join-Path $PSScriptRoot 'terminal-find.ps1')
        Test-SshGlyphSelection
        Send-Line "printf 'FIND-EARLY Signal%s42%s\n' '[' ']'; seq 1 240; printf 'FIND-LATE SIGNAL%s42%s\n' '[' ']'; seq 1 100; echo FIND-READY"
        $null = Wait-Text '(?m)^FIND-READY\s*$'
        Test-TerminalFindNavigation
        Send-Line "printf 'FIND-%s\n' RETURNED"
        $null = Wait-Text '(?m)^FIND-RETURNED\s*$'
        Write-Output 'PASS search in SSH scrollback and interactive shell after Escape'
        Test-SixelWindow
        . (Join-Path $PSScriptRoot 'sftp-window.ps1')
        Test-SftpWorkspace
        if ($Vim) {
            . (Join-Path $PSScriptRoot 'ssh-vim.ps1')
            Test-VimFocus $directory
            Test-VimPointer $directory
        }
        $forward = Test-SshForward
        Send-Line "printf 'BEFORE-%s\n' 42"
        $null = Wait-Text '(?m)^BEFORE-42\s*$'
        $keyTitle = "$($fixture.key_user)@127.0.0.1:$port"
        $passwordTitle = "$($fixture.password_user)@127.0.0.1:$port"
        $link.HoldReplies()
        try {
            [TerminalWindowInput]::Chord($handle, @(17,16,68))
            Wait-Tab "$keyTitle · 2"
            $null = Wait-For { $link.HoldingReply } 'new SSH channel awaiting server confirmation'
            Wait-SessionStatus $keyTitle '正在打开终端…'
        } finally { $link.ResumeReplies() }
        Wait-SessionStatus $keyTitle
        Test-ForwardIsolation $forward
        Focus-Terminal
        [TerminalWindowInput]::Chord($handle, @(18,115))
        Wait-WindowClosePrompt 2
        [TerminalWindowInput]::PressKeys($handle, 27)
        Focus-Terminal
        Send-Line "printf 'PARALLEL-%s\n' 73"
        $null = Wait-Text '(?m)^PARALLEL-73\s*$'
        Select-Shell '命令提示符'
        Focus-Terminal
        [TerminalWindowInput]::Text($handle,'echo FOCUS-%PROCESSOR_')
        $null = Wait-Text 'echo FOCUS-%PROCESSOR_'
        $dropClock = [Diagnostics.Stopwatch]::StartNew()
        $link.Dispose()
        $link = $null
        $null = Wait-For { Find-Tab "$keyTitle · 连接已断开" } 'link loss visible on the background SSH tab'
        $null = Wait-For { Find-Tab "$keyTitle · 2 · 连接已断开" } 'link loss visible on the other channel'
        $dropMs = [math]::Round($dropClock.Elapsed.TotalMilliseconds)
        $null = Wait-For { !(Test-ForwardListening $forward) } 'background SSH forward released after disconnect'
        Send-Line 'ARCHITECTURE%'
        $null = Wait-Text '(?m)^FOCUS-AMD64\s*$'
        Invoke-Button '关闭标签页'
        Wait-Tab "$keyTitle · 2 · 连接已断开"
        Wait-SessionStatus $keyTitle '连接已断开'
        $null = Wait-Text '(?m)^PARALLEL-73\s*$'
        Invoke-Button '关闭标签页'
        Wait-Tab "$keyTitle · 连接已断开"
        $null = Wait-Text '(?m)^BEFORE-42\s*$'

        Invoke-Button '编辑连接'
        Set-Field '主机' 'discarded.invalid'
        Invoke-Button '返回终端'
        $null = Wait-Text '(?m)^BEFORE-42\s*$'

        Invoke-Button '重新连接'
        $null = Wait-For {
            if (Find-Button '连接') { throw 'Key reconnect discarded the terminal and returned to the initial form' }
            Find-Button '取消'
        } 'in-place key retry'
        Wait-SessionStatus $keyTitle '正在连接…'
        $null = Wait-Text '(?m)^BEFORE-42\s*$'
        $stalled = Accept-TestClient
        try { Invoke-Button '取消' } finally { $stalled.Dispose() }
        Wait-SessionStatus $keyTitle '连接已断开'
        $null = Wait-Text '(?m)^BEFORE-42\s*$'
        Focus-Terminal
        Send-Line "printf 'STALE-%s\n' 99"

        Invoke-Button '重新连接'
        $refused = Accept-TestClient
        $refused.Dispose()
        $null = Wait-For { Find-Button '重新连接' } 'failed retry leaving the old session available'
        $null = Wait-Text '(?m)^BEFORE-42\s*$'
        Invoke-Button '重新连接'
        $link = Accept-TestLink
        Wait-SessionStatus $keyTitle
        Wait-Tab $keyTitle
        Focus-Terminal
        Send-Line "printf '\033]7;file:///\007AFTER-%s\n' 43"
        $null = Wait-Text '(?m)^AFTER-43\s*$'
        if (Test-ForwardListening $forward) { throw 'SSH reconnect silently reopened a local listener' }
        Write-Output 'PASS local port conflict, retry, stop, Escape, Shell focus, per-pane ownership and release on disconnect'
        if ((Read-Terminal) -match '(?m)^(BEFORE-42|STALE-99)\s*$') { throw 'Old input or output leaked into the replacement shell' }
        Invoke-Button '远端文件'
        $null = Wait-For { $upload = Find-Button '上传'; $upload -and $upload.Current.IsEnabled } 'SFTP after reconnect'
        $null = Wait-For { Find-Button '定位终端目录' } 'directory reported before opening the panel'
        Test-FileIcons
        Switch-DirectoryFollow
        $null = Wait-For { !(Find-Button '上一级').Current.IsEnabled -and (Find-Button '上传').Current.IsEnabled } 'followed the shell to root'
        Invoke-Button '后退'
        $null = Wait-For { (Find-Button $directory).Current.IsEnabled } 'manual navigation before a disconnect'
        $part = Test-InterruptedUpload $link $directory $payload
        Invoke-Button '重新连接'
        $link = Accept-TestLink
        Wait-SessionStatus $keyTitle
        Invoke-Button '远端文件'
        $null = Wait-For {
            $partial = Find-Button $part
            $partial -and $partial.Current.IsEnabled -and (Find-StagingNotice $directory) -eq $part
        } 'same directory, same error and the actual partial file after reauthentication'
        if (Find-Button '定位终端目录') { throw 'New PTY inherited the interrupted shell directory' }
        if (Find-Button 'payload.bin') { throw 'Interrupted upload unexpectedly occupied its final name' }
        if ($SilentLink) {
            Invoke-Button '收起文件'
            $null = Wait-For { -not (Find-Button '上传') } 'file panel closed before idle test'
            Focus-Terminal
            Send-Line "sleep 65 && printf 'QUIET-%s\n' 74"
            $null = Wait-Text '(?m)^QUIET-74\s*$' 80
            $silence = [Diagnostics.Stopwatch]::StartNew()
            $link.StopForwarding()
            $null = Wait-For { Find-Button '重新连接' } 'keepalive detecting a silent network' 65
            $lossSeconds = [math]::Round($silence.Elapsed.TotalSeconds, 1)
            if ($link.DiscardedBytes -eq 0) { throw 'Silent link received no traffic before disconnect' }
            if ($lossSeconds -lt 45) { throw 'Session closed before multiple keepalives could time out' }
            $null = Wait-Text '(?m)^QUIET-74\s*$'
            $link.Dispose()
            Invoke-Button '重新连接'
            $link = Accept-TestLink
            Wait-SessionStatus $keyTitle
            Invoke-Button '远端文件'
            $null = Wait-For { Find-Button $part } 'original remote directory after silent link loss'
            Write-Output "PASS healthy idle for 65 s, silent link loss observed in $lossSeconds s, last screen and directory recovered"
        }
        $keyLink = $link
        $credential = Import-Clixml -LiteralPath (Join-Path $Lab 'password.clixml')
        Open-PasswordTab
        $link = Accept-TestLink
        Test-CancelOpeningShell $passwordTitle $link
        Wait-SessionStatus $keyTitle

        Open-PasswordTab
        $link = Accept-TestLink
        Wait-SessionStatus $passwordTitle
        Focus-Terminal
        Send-Line "printf 'PASSUSER-%s\n' 72"
        $null = Wait-Text '(?m)^PASSUSER-72\s*$'
        $link.Dispose()
        $link = $null
        Invoke-Button '重新连接'
        Enter-Secret 'discarded-entry'
        if ($listener.Pending()) { throw 'Password retry connected before submission' }
        $null = Wait-Text '(?m)^PASSUSER-72\s*$'
        Invoke-Button '取消'
        $null = Wait-For { -not (Find-Control '密码' ([System.Windows.Automation.ControlType]::Edit)) } 'credential prompt cancelled'
        Invoke-Button '重新连接'
        Enter-Secret ($credential.GetNetworkCredential().Password)
        [TerminalWindowInput]::Enter($handle)
        $link = Accept-TestLink
        Wait-SessionStatus $passwordTitle
        Focus-Terminal
        Send-Line "printf 'RETURN-%s\n' 73"
        $null = Wait-Text '(?m)^RETURN-73\s*$'
        Close-TabDuringForwardOpen
        $null = Wait-For { Find-Button '收起文件' } 'original key session with its file panel'
        Wait-SessionStatus $keyTitle
        Test-EditorDisconnect $directory $keyLink
        $keyLink = $null
        $null = Wait-For { Find-Button '重新连接' } 'key session closed before its directory disappears'
        Invoke-FixtureCommand "rm -- $directory/$part && rmdir -- $directory"
        $created = $false
        Invoke-Button '重新连接'
        $link = Accept-TestLink
        Wait-SessionStatus $keyTitle
        Invoke-Button '远端文件'
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '路径不存在')) } 'directory removed while offline'
        Invoke-Button '上一级'
        $null = Wait-For { $upload = Find-Button '上传'; $upload -and $upload.Current.IsEnabled } 'parent directory loaded after the child was removed'
        Confirm-RemoteDirectory $keyHome

        # An exited Shell can still have a live SFTP channel.
        Invoke-FixtureCommand "mkdir -m 700 -- $directory"
        $created = $true
        Invoke-Button '收起文件'
        Focus-Terminal
        Send-Line 'exit 23'
        Wait-SessionStatus $keyTitle 'Shell 已退出 · 23'
        Invoke-Button '远端文件'
        Wait-PanelButton '刷新'
        Invoke-Button '刷新'
        Invoke-Button $directory
        $null = Wait-For { !(Find-Button $directory) -and (Find-Button '上传').Current.IsEnabled } 'isolated upload directory'
        $link.HoldReplies()
        try {
            Select-Upload $payload
            $null = Wait-For { $link.HoldingReply -and (Find-Button '取消传输') } 'upload from the exited Shell'
            Invoke-Button '编辑连接'
            Set-Field '用户名' $fixture.password_user
            Select-TabItem '密码登录'
            Enter-Secret ($credential.GetNetworkCredential().Password)
            [TerminalWindowInput]::Enter($handle)
            $null = Wait-For {
                if ($listener.Pending()) { throw 'Account change started while the previous upload was running' }
                $window.FindFirst($tree::Descendants, (Named '请先完成或取消文件传输，再更换连接'))
            } 'active upload blocks replacing its account'
        } finally { $link.ResumeReplies() }
        $digest = Wait-For {
            Invoke-FixtureCommand "if test -f $directory/payload.bin; then sha256sum -- $directory/payload.bin; fi"
        } 'original account finished uploading'
        if (($digest -split ' ')[0] -ne (Get-FileHash -LiteralPath $payload).Hash) { throw 'Original upload changed during account edit' }

        $keyLink = $link
        Invoke-Button '连接'
        $link = Accept-TestLink
        Wait-SessionStatus $passwordTitle
        $keyLink.Dispose()
        $keyLink = $null
        Write-Output 'PASS changing accounts waited for the original upload, preserved its bytes and reused the edited login'
        Focus-Terminal
        Send-Line 'printf "FILE-HOME-%s\n" "$HOME"'
        $accountHome = (Wait-Text '(?m)^FILE-HOME-(/[^\r\n]+)\r?$').Groups[1].Value
        Invoke-Button '远端文件'
        $null = Wait-For { $upload = Find-Button '上传'; $upload -and $upload.Current.IsEnabled } 'new account files'
        Confirm-RemoteDirectory $accountHome
        if ((Find-StagingNotice $directory) -or (Find-Button '后退').Current.IsEnabled -or (Find-Button '前进').Current.IsEnabled) {
            throw 'File state from the previous account appeared after changing login'
        }
        Invoke-Button '收起文件'
        Focus-Terminal
        Send-Line 'exit 23'
        Wait-Tab "$passwordTitle · Shell 已退出 · 23"
        Wait-SessionStatus $passwordTitle 'Shell 已退出 · 23'
        Invoke-Button '远端文件'
        Wait-PanelButton '在独立 SFTP 中打开'
        Invoke-Button '在独立 SFTP 中打开'
        Wait-SftpWorkspace $passwordTitle
        Confirm-RemoteDirectory $accountHome
        Invoke-Button '关闭标签页'
        Wait-Tab "$passwordTitle · Shell 已退出 · 23"
        Invoke-Button '关闭标签页'
        if (-not $process.WaitForExit(5000) -or $process.ExitCode -ne 0) { throw 'Window did not exit normally' }
        Write-Output "PASS background key tab showed link loss in $dropMs ms while CMD completed pending input; key retry cleared the marker, remote shell exit reported code 23"
        Write-Output 'PASS cancelled edits, cancelled and failed retries, recovered shell and SFTP'
        Write-Output 'PASS fresh password after cancelled prompt, independent key tab, no replay of disconnected input'
        Write-Output 'PASS forwarding conflict, late remote cancellation, channel isolation, disconnect and close during pending open'
        Write-Output 'PASS native upload interrupted in flight, actual partial file and its location visible after reconnect'
        Write-Output 'PASS removed remote directory escaped to its parent, file state isolated after changing account'
    } finally {
        if (-not $process.HasExited) { $process.Kill(); $process.WaitForExit() }
        $process.Dispose()
    }
} finally {
    if ($link) { $link.Dispose() }
    if ($keyLink) { $keyLink.Dispose() }
    $listener.Stop()
    $pins = Join-Path $stage 'hosts'
    if ([IO.Directory]::Exists($pins)) {
        [IO.Directory]::EnumerateFiles($pins) | ForEach-Object { [IO.File]::Delete($_) }
        [IO.Directory]::Delete($pins)
    }
    [IO.File]::Delete($payload)
    [IO.File]::Delete((Join-Path $stage 'settings.json'))
    [IO.File]::Delete($download)
    Remove-EditorFixture $stage
    Remove-TestWindowState $stage -RemoveDirectory
    if ($created) {
        Invoke-FixtureCommand "find $directory -maxdepth 1 -type f \( -name '.ztermy-*.part' -o -name 'payload.bin' \) -delete && rmdir -- $directory"
    }
}
