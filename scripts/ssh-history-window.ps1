#Requires -Version 5.1
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Lab
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')
. (Join-Path $PSScriptRoot 'terminal-input.ps1')
. (Join-Path $PSScriptRoot 'ssh-fields.ps1')
. (Join-Path $PSScriptRoot 'ssh-test-link.ps1')
. (Join-Path $PSScriptRoot 'sftp-window.ps1')

function Invoke-HistoryWindow([scriptblock]$Exercise, [switch]$Restore) {
    $links = [Collections.Generic.List[SshTestLink]]::new()
    $process = [Diagnostics.Process]::Start($start)
    try {
        if ($Restore) {
            $window = Wait-For {
                if ($listener.Pending()) { throw 'Startup opened a network connection' }
                $process.Refresh()
                if ($process.MainWindowHandle -eq [IntPtr]::Zero) { return }
                $candidate = $element::FromHandle($process.MainWindowHandle)
                if ($candidate.FindFirst($tree::Descendants, (Button-Condition '连接 SFTP'))) { $candidate }
            } 'offline SFTP on the previously active tab'
        } else {
            $window = Wait-ForSshWindow
        }
        $handle = [IntPtr]$window.Current.NativeWindowHandle
        & $Exercise
        $process.Refresh()
        if (!$process.CloseMainWindow() -or !$process.WaitForExit(5000) -or $process.ExitCode -ne 0) {
            throw 'SSH history test window did not close cleanly'
        }
        if ($listener.Pending()) { throw 'Unexpected connection left in the listener queue' }
    } finally {
        if (!$process.HasExited) { $process.Kill(); $process.WaitForExit() }
        $process.Dispose()
        foreach ($link in $links) { $link.Dispose() }
    }
}

function Set-HistoryAccount([string]$User) {
    Set-Field '主机' '127.0.0.1'
    Set-Field '端口' ([string]$port)
    Set-Field '用户名' $User
}

function Confirm-HistoryShell {
    Wait-Tab $sshTitle
    Wait-SessionStatus $sshTitle
    Focus-Terminal
    if ((Read-Terminal) -match 'ZT-HISTORY-') { throw 'A fresh SSH shell displayed the old terminal' }
    Send-Line 'printf "ZT-ID-%s\n" "$(id -un)"'
    $user = (Wait-Text '(?m)^ZT-ID-([^\r\n]+)\r?$').Groups[1].Value
    if ($user -cne $fixture.key_user) { throw 'SSH opened the wrong account' }
}

function Save-HistoryAccount {
    Invoke-Button '保存连接'
    $null = Wait-For { Find-Button '取消保存连接' } 'saved current account'
}

function Test-HistoryPrivacy {
    $json = [IO.File]::ReadAllText($snapshot)
    if ($json -match '"(protected|password|passphrase|secret|private_key|key_path)"\s*:|PRIVATE KEY-----|ZT-HISTORY-' -or
        $json.Contains((ConvertTo-Json -InputObject $fixture.private_key -Compress))) {
        throw 'Workspace contains credentials, terminal data or an unsubmitted login'
    }
    # The lab password may be the username. Exclude only the endpoint user fields.
    $withoutUsers = $json -replace '"user"\s*:\s*"(?:[^"\\]|\\.)*"', ''
    if ($withoutUsers.Contains((ConvertTo-Json -InputObject $credential.GetNetworkCredential().Password -Compress))) {
        throw 'Plaintext password outside the endpoint user field'
    }
    $accounts = ([IO.File]::ReadAllText($catalog) | ConvertFrom-Json).connections
    if ($accounts.Count -ne 2) { throw 'Expected one saved account for each authentication method' }
    foreach ($account in $accounts) {
        if (!$account.protected -or $json.Contains($account.protected)) {
            throw 'Saved credentials must remain confined to the host directory'
        }
    }
}

function Get-HistoryField([string]$Name) {
    $inputField = Find-Control $Name ([System.Windows.Automation.ControlType]::Edit)
    if ($inputField) { $inputField.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value }
}

$fixture = Get-Content -LiteralPath (Join-Path $Lab 'settings.json') -Raw | ConvertFrom-Json
$credential = Import-Clixml -LiteralPath (Join-Path $Lab 'password.clixml')
$fingerprints = @(Get-LabFingerprints $fixture (Join-Path $Lab 'known_hosts'))
$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Executable).ProviderPath)
$start.UseShellExecute = $false
$start.EnvironmentVariables['ZTERMY_TEST_ISOLATED_SHELLS'] = '1'
$listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
$tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$stageName = 'ztermy-ssh-history-' + [guid]::NewGuid().ToString('N')
$stage = [IO.Directory]::CreateDirectory((Join-Path $tempRoot $stageName)).FullName
try {
    $start.WorkingDirectory = $stage
    $start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $stage
    [IO.File]::WriteAllText((Join-Path $stage 'settings.json'), '{"startup":"restore"}')
    $catalog = Join-Path $stage 'connections.json'
    $snapshot = Join-Path $stage 'workspace.json'
    $listener.Start()
    $port = $listener.LocalEndpoint.Port
    $sshTitle = "$($fixture.key_user)@127.0.0.1:$port"
    $passwordTitle = "$($fixture.password_user)@127.0.0.1:$port"
    $sftpTitle = "SFTP · $passwordTitle"

    Invoke-HistoryWindow {
        Set-HistoryAccount $fixture.key_user
        Select-TabItem '私钥登录'
        Set-Field '私钥文件' $fixture.private_key
        Invoke-Button '连接'
        $links.Add((Accept-TestLink))
        $null = Wait-For { Find-Button '信任并连接' } 'first-use host identity'
        if (!($fingerprints | Where-Object { $window.FindFirst($tree::Descendants, (Named $_)) })) {
            throw 'Host fingerprint mismatch'
        }
        Invoke-Button '信任并连接'
        Confirm-HistoryShell
        Save-HistoryAccount
        Focus-Terminal
        Send-Line 'printf "ZT-HISTORY-%s\n" SCREEN'
        $null = Wait-Text '(?m)^ZT-HISTORY-SCREEN\s*$'
        [TerminalWindowInput]::Text($handle, '# ZT-HISTORY-DRAFT')
        $null = Wait-Text 'ZT-HISTORY-DRAFT\s*$'

        [TerminalWindowInput]::Chord($handle, @(17,16,83))
        Wait-Tab 'SFTP 连接'
        Set-HistoryAccount $fixture.password_user
        Enter-Secret ($credential.GetNetworkCredential().Password)
        [TerminalWindowInput]::Enter($handle)
        $links.Add((Accept-TestLink))
        Wait-SftpWorkspace $passwordTitle
        Save-HistoryAccount

        Invoke-Button '新建标签页'
        Set-Field '主机' 'ZT-HISTORY-DISCARD.invalid'
        Set-Field '用户名' 'ZT-HISTORY-UNSENT'
        Enter-Secret 'ZT-HISTORY-UNSAVED'
        Select-TabItem $sftpTitle
        Wait-Tab $sftpTitle
    }
    Test-HistoryPrivacy

    Invoke-HistoryWindow -Restore {
        Wait-Tab "$sftpTitle · 未连接"
        $ssh = Find-Tab "$sshTitle · 未连接"
        $sftp = Find-Tab "$sftpTitle · 未连接"
        if (!$ssh -or $ssh.Current.BoundingRectangle.Left -ge $sftp.Current.BoundingRectangle.Left -or
            (Find-Tab '新建连接') -or (Find-Control '远端文件' ([System.Windows.Automation.ControlType]::ToolBar))) {
            throw 'Restored tabs changed order, restored an unsent form or opened the file browser'
        }
        Select-TabItem "$sshTitle · 未连接"
        $null = Wait-For { Find-Button '连接 SSH' } 'explicit SSH action'
        if ($listener.Pending() -or (Find-Control '终端' ([System.Windows.Automation.ControlType]::Document))) {
            throw 'Selecting the offline SSH tab started a session'
        }
        Invoke-Button '连接 SSH'
        $links.Add((Accept-TestLink))
        Confirm-HistoryShell

        Select-TabItem "$sftpTitle · 未连接"
        $null = Wait-For { Find-Button '连接 SFTP' } 'independent SFTP action'
        if ($listener.Pending()) { throw 'Starting SSH also opened SFTP' }
        Invoke-Button '连接 SFTP'
        $links.Add((Accept-TestLink))
        Wait-SftpWorkspace $passwordTitle
        Wait-SessionStatus $sftpTitle
    }
    Test-HistoryPrivacy
    Write-Output 'PASS offline SSH and SFTP order, explicit saved logins and no credentials, terminal data or drafts in history'

    # Removing the isolated host directory must revoke the previous password.
    [IO.File]::Delete($catalog)
    Invoke-HistoryWindow -Restore {
        Invoke-Button '连接 SFTP'
        $null = Wait-For {
            (Get-HistoryField '主机') -ceq '127.0.0.1' -and (Get-HistoryField '端口') -eq "$port" -and
                (Get-HistoryField '用户名') -ceq $fixture.password_user -and
                (Find-Control '密码' ([System.Windows.Automation.ControlType]::Edit)).Current.IsPassword
        } 'pre-filled login after the saved account was removed'
        if ($listener.Pending()) { throw 'Removed credentials were reused' }
    }
    Write-Output 'PASS removing a saved login restores the endpoint only and waits for credentials'
} finally {
    $listener.Stop()
    $owned = Get-Item -LiteralPath $stage
    if ($owned.Parent.FullName -eq $tempRoot -and $owned.Name -eq $stageName) {
        Remove-Item -LiteralPath $owned.FullName -Recurse -Force
    }
}
