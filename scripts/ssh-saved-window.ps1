#Requires -Version 5.1
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Lab,
    [string]$ProtectedKey,
    [string]$PassphraseFile
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')
. (Join-Path $PSScriptRoot 'terminal-input.ps1')
. (Join-Path $PSScriptRoot 'terminal-find.ps1')
. (Join-Path $PSScriptRoot 'session-tab-window.ps1')
. (Join-Path $PSScriptRoot 'split-input.ps1')
. (Join-Path $PSScriptRoot 'ssh-fields.ps1')
. (Join-Path $PSScriptRoot 'host-access.ps1')
. (Join-Path $PSScriptRoot 'sftp-window.ps1')
$fixture = Get-Content -LiteralPath (Join-Path $Lab 'settings.json') -Raw | ConvertFrom-Json
$fingerprints = @(Get-LabFingerprints $fixture (Join-Path $Lab 'known_hosts'))
$credential = Import-Clixml -LiteralPath (Join-Path $Lab 'password.clixml')
$authority = if ([int]$fixture.port -eq 22) { $fixture.host } else { "$($fixture.host):$($fixture.port)" }
$keyTitle = "$($fixture.key_user)@$authority"
$passwordAccount = "$($fixture.password_user)@$authority"
$passwordName = '部署 Stage'
$passwordTitle = "$passwordName · $passwordAccount"
$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Executable).ProviderPath)
$start.UseShellExecute = $false
$start.EnvironmentVariables['ZTERMY_TEST_ISOLATED_SHELLS'] = '1'
if ($ProtectedKey -or $PassphraseFile) {
    $ProtectedKey = (Resolve-Path -LiteralPath $ProtectedKey).ProviderPath
    $protected = Import-Clixml -LiteralPath $PassphraseFile
}
$tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$stageName = 'ztermy-saved-' + [guid]::NewGuid().ToString('N')
$stage = [IO.Directory]::CreateDirectory((Join-Path $tempRoot $stageName)).FullName
$start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $stage
$catalog = Join-Path $stage 'connections.json'
$process = $null

function Open-TestWindow {
    $script:process = [Diagnostics.Process]::Start($start)
    $script:window = Wait-ForSshWindow
    $script:handle = [IntPtr]$window.Current.NativeWindowHandle
}

function Close-TestWindow([int]$Terminals) {
    if (!$process.CloseMainWindow()) { throw 'The saved-connection window rejected the close request' }
    if ($Terminals -gt 1) {
        Wait-WindowClosePrompt $Terminals
        Invoke-Button '全部关闭'
    }
    if (!$process.WaitForExit(5000) -or $process.ExitCode -ne 0) {
        throw 'The saved-connection test window did not close cleanly'
    }
    $process.Dispose()
    $script:process = $null
}

function Fill-Login([string]$User, [string]$Key) {
    Set-Field '主机' $fixture.host
    Set-Field '端口' ([string]$fixture.port)
    Set-Field '用户名' $User
    if ($Key) {
        $tab = Find-Control '私钥登录' ([System.Windows.Automation.ControlType]::TabItem)
        $tab.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).Select()
        Set-Field '私钥文件' $Key
    }
}

function Confirm-Account([string]$User) {
    Focus-Terminal
    Send-Line 'printf "ZT-ACCOUNT-%s\n" "$(id -un)"'
    $null = Wait-Text ('(?m)^ZT-ACCOUNT-' + [regex]::Escape($User) + '\s*$')
}

function Read-RemoteCharmap {
    Send-Line 'printf "ZT-CHARMAP-%s\n" "$(locale charmap)"'
    (Wait-Text '(?m)^ZT-CHARMAP-([^\s]+)\s*$').Groups[1].Value
}

function Test-RemoteChinese([string]$Session) {
    $charmap = Read-RemoteCharmap
    if ($charmap -ne 'UTF-8') { throw "$Session shell character map: $charmap" }
    [TerminalWindowInput]::Text($handle, "printf '$Session-<%s>\n' '最近三次启错")
    $null = Wait-Text "(?m)$Session-<%s>.*最近三次启错\s*$"
    [TerminalWindowInput]::PressKeys($handle, 8)
    $null = Wait-Text "(?m)$Session-<%s>.*最近三次启\s*$"
    Send-Line "动'"
    $null = Wait-Text "(?m)^$Session-<最近三次启动>\s*$"
}

function Open-Editor([string]$Title) {
    Invoke-Button "编辑 $Title"
    $null = Wait-For { Find-Button '保存更改' } 'saved connection editor'
}

function Wait-SecretFocus([string]$Name) {
    $null = Wait-For {
        $focused = $element::FocusedElement
        (Find-Button '返回') -and $focused.Current.ProcessId -eq $process.Id -and $focused.Current.IsPassword -and $focused.Current.Name -eq $Name
    } 'saved connection focusing the requested secret'
}

try {
    $keyCopy = Join-Path $stage 'import-key'
    [IO.File]::Copy($fixture.private_key, $keyCopy)
    Open-TestWindow
    Fill-Login $fixture.key_user $keyCopy
    Enable-TerminalOption '请求 UTF-8 字符环境'
    Invoke-Button '连接'
    $null = Wait-For { Find-Button '信任并连接' } 'first-use identity prompt'
    if (!($fingerprints | Where-Object { $window.FindFirst($tree::Descendants, (Named $_)) })) {
        throw 'Host fingerprint mismatch'
    }
    Invoke-Button '信任并连接'
    Confirm-Account $fixture.key_user
    Test-RemoteChinese 'manual'
    Test-SecondTerminal $keyTitle -FromMenu
    Send-Line 'exit'
    Invoke-Button '重新连接'
    Wait-SessionStatus $keyTitle
    Focus-Terminal
    Test-RemoteChinese 'reconnect'
    if ([IO.File]::Exists($catalog)) { throw 'Connecting silently saved the login' }
    Invoke-Button '保存连接'
    $null = Wait-For { Find-Button '取消保存连接' } 'key login saved'
    [IO.File]::Delete($keyCopy)
    Invoke-Button '新建标签页'
    Fill-Login $fixture.password_user
    Set-Field '连接名称' '预发布'
    Set-Field '分组' '华东'
    Set-Field '标签' 'Nightly, 灰度'
    Enter-Secret ($credential.GetNetworkCredential().Password)
    [TerminalWindowInput]::Enter($handle)
    Confirm-Account $fixture.password_user
    $passwordCharmap = Read-RemoteCharmap
    Send-Line 'echo BEFORE-CLOSE-$$'
    $remotePid = (Wait-Text '(?m)^BEFORE-CLOSE-(\d+)\s*$').Groups[1].Value
    [TerminalWindowInput]::Text($handle, 'echo RESUME-')
    $null = Wait-Text 'echo RESUME-\s*$'
    [TerminalWindowInput]::Chord($handle, @(18,115))
    Wait-WindowClosePrompt 2
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    Send-Line '$$'
    $null = Wait-Text "(?m)^RESUME-$remotePid\s*$"
    Write-Output 'PASS cancelling Alt+F4 kept the draft in the original SSH shell with another account open'
    $null = Wait-For { !(Find-Button '全部关闭') } 'previous close dialog dismissed before closing again'
    Invoke-Button '保存连接'
    $null = Wait-For { Find-Button '取消保存连接' } 'password login saved'
    Close-TestWindow -Terminals 2

    $json = [IO.File]::ReadAllText($catalog)
    if ($json.Contains('PRIVATE KEY-----')) { throw 'Private key in the catalog' }
    $document = $json | ConvertFrom-Json
    if ($document.version -ne 1 -or ($document.psobject.Properties.Name | Sort-Object) -join ',' -ne 'connections,version') {
        throw 'Unexpected saved connections format'
    }
    $entries = $document.connections
    if ($entries.Count -ne 2) { throw 'Both users must be saved separately' }
    foreach ($entry in $entries) {
        # The lab password may equal the username. Check its storage field, not the entire JSON.
        $fields = if ($entry.endpoint.user -eq $fixture.key_user) { 'auth,endpoint,protected,utf8_locale' } else { 'auth,endpoint,group,name,protected,tags' }
        if ($entry.protected -notmatch '^(?:[0-9a-f]{2})+$' -or
            ($entry.psobject.Properties.Name | Sort-Object) -join ',' -ne $fields -or
            ($entry.endpoint.psobject.Properties.Name | Sort-Object) -join ',' -ne 'host,port,user') {
            throw 'Unexpected persisted connection fields'
        }
        $names = ($entry.auth.psobject.Properties.Name | Sort-Object) -join ','
        if ($entry.endpoint.user -eq $fixture.key_user) {
            if ($entry.utf8_locale -ne $true -or $names -ne 'ask_passphrase,method,path' -or $entry.auth.method -ne 'key' -or
                $entry.auth.path -ne $keyCopy -or $entry.auth.ask_passphrase) { throw 'Incorrect saved key settings' }
        } elseif ($entry.endpoint.user -ne $fixture.password_user -or $names -ne 'method' -or $entry.auth.method -ne 'password') {
            throw 'Unexpected persisted authentication data'
        }
    }
    $pins = @(Get-ChildItem -LiteralPath (Join-Path $stage 'hosts') -File)
    $pinHash = (Get-FileHash -LiteralPath $pins[0].FullName).Hash
    Open-TestWindow
    $null = Wait-For { Find-Button $keyTitle } 'saved key account after restart'
    Test-RejectedHost
    Open-Editor "预发布 · $passwordAccount"
    Set-Field '连接名称' $passwordName
    Enable-TerminalOption '使用 ztermy-sixel 终端描述'
    Invoke-Button '保存更改'
    $null = Wait-For { Find-Button $passwordTitle } 'graphics profile saved'
    [TerminalWindowInput]::Chord($handle, [int[]](17,70))
    $null = Wait-For { $element::FocusedElement.Current.Name -eq '筛选已保存的连接' } 'saved search focused'
    [TerminalWindowInput]::Text($handle, $keyTitle)
    $null = Wait-For { (Find-Button $keyTitle) -and !(Find-Button $passwordTitle) } 'only the requested key identity'
    [TerminalWindowInput]::Enter($handle)
    Confirm-Account $fixture.key_user
    Test-RemoteChinese 'saved'
    Test-SessionNames $keyTitle
    Send-Line 'echo GROUP-BEFORE-$$'
    $keyShell = (Wait-Text '(?m)^GROUP-BEFORE-(\d+)\s*$').Groups[1].Value
    Write-Output 'PASS saved key logged in after restart without its source file'

    Invoke-LayoutItem '主机目录'
    Invoke-Button '折叠 华东'
    $null = Wait-For { (Find-Button '展开 华东') -and !(Find-Button $passwordTitle) -and (Find-Button $keyTitle) } 'ungrouped host remained available'
    Set-Field '筛选主机' "stage $passwordAccount 华东 #nightly #灰度"
    $null = Wait-For { (Find-Button $passwordTitle) -and !(Find-Button $keyTitle) } 'host dock filtered by name, account, group and tags'
    Invoke-ControlRightClick (Find-Button $passwordTitle)
    $menuRole = [System.Windows.Automation.ControlType]::MenuItem
    Click-VisibleControl (Wait-For { Find-Control '打开 SSH' $menuRole } 'SSH from filtered host menu')
    Confirm-Account $fixture.password_user
    Wait-Tab $passwordName
    $null = Edit-SessionName
    Set-Field '标签页名称' '临时任务'
    [TerminalWindowInput]::PressKeys($handle, 13)
    Wait-Tab '临时任务'
    $null = Edit-SessionName
    Set-Field '标签页名称' ''
    [TerminalWindowInput]::PressKeys($handle, 13)
    Wait-Tab $passwordName
    $null = Wait-For { $window.Current.Name -ceq "$passwordAccount · $passwordName — ztermy" } 'Windows title identifies the account after clearing a temporary name'
    Invoke-Button '关闭标签页'
    Wait-Tab $keyTitle
    Test-RecentSsh
    Invoke-ControlRightClick (Find-Button $passwordTitle)
    Click-VisibleControl (Wait-For { Find-Control '打开 SFTP' $menuRole } 'standalone SFTP from filtered host menu')
    Wait-SftpWorkspace $passwordName
    Invoke-Button '关闭标签页'
    Wait-Tab $keyTitle
    Test-RecentSftp
    Invoke-Button '展开 华东'
    $peerRow = (Wait-For { Find-Button $passwordTitle } 'group member as a drop target').Current.BoundingRectangle
    $keyRow = (Find-Button $keyTitle).Current.BoundingRectangle
    Move-SplitItem ($keyRow.Left + $keyRow.Width / 2) ($keyRow.Top + $keyRow.Height / 2) ($peerRow.Left + $peerRow.Width / 2) ($peerRow.Top + $peerRow.Height / 2)
    $null = Wait-For { !(Find-Button '折叠 未分组') -and (Find-Button $keyTitle) -and (Find-Button $passwordTitle) } 'both logins now in the same group'
    Invoke-LayoutItem '主机目录'
    Focus-Terminal
    Send-Line 'echo GROUP-AFTER-$$'
    $null = Wait-Text ('(?m)^GROUP-AFTER-' + $keyShell + '\s*$')
    Write-Output 'PASS filtered SSH and SFTP from the menu, dragging the live key account onto a group member kept its shell'

    [TerminalWindowInput]::Chord($handle, @(17,16,83))
    Wait-Tab 'SFTP 连接'
    Invoke-Button $passwordTitle
    Wait-SftpWorkspace $passwordName
    Invoke-Button '关闭标签页'
    Wait-Tab $keyTitle
    Write-Output 'PASS standalone SFTP listed files with the saved password after restart'

    Invoke-Button '新建标签页'
    [TerminalWindowInput]::Resize($handle, 600, 510)
    $null = Wait-For { $window.Current.BoundingRectangle.Width -lt 710 } 'narrow saved list'
    Select-TabItem '新建 SSH'
    Enter-Secret 'discarded-manual-draft'
    Select-TabItem '已保存的连接'
    Invoke-Button $passwordTitle
    Confirm-Account $fixture.password_user
    if ((Read-RemoteCharmap) -ne $passwordCharmap) { throw 'Saved password account changed its character environment' }
    Send-Line 'printf "SAVED-TERM-%s\n" "$TERM"'
    $null = Wait-Text '(?m)^SAVED-TERM-ztermy-sixel\s*$'
    Test-SecondTerminal $passwordName
    Send-Line 'exit'
    Invoke-Button '重新连接'
    Wait-SessionStatus $passwordAccount
    Wait-Tab $passwordName
    Confirm-Account $fixture.password_user
    Write-Output "PASS Bash UTF-8 input and Backspace on first login, reconnect and after restart; password account kept $passwordCharmap"
    Write-Output 'PASS saved password survived terminal option edits and reconnected without a prompt in a narrow window'
    Test-RevokedPasswordRetry

    Invoke-Button '新建标签页'
    Open-Editor $keyTitle
    $option = Open-TerminalOption '请求 UTF-8 字符环境'
    $save = (Find-Button '保存更改').Current.BoundingRectangle
    if ($option.Current.ToggleState -ne 'On' -or $save.Bottom -gt $window.Current.BoundingRectangle.Bottom) {
        throw 'Narrow key editor lost the saved UTF-8 choice or clipped the save button'
    }
    (Find-Button '终端选项').GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
    Set-Field '私钥文件' (Join-Path $stage 'absent-key')
    Invoke-Button '保存更改'
    $null = Wait-For {
        $window.FindFirst($tree::Descendants, (Named '无法读取私钥，请检查文件或口令')) -and (Find-Button '取消').Current.IsEnabled
    } 'missing replacement key kept the editor open'
    Invoke-Button '取消'
    $null = Wait-For { Find-Button $keyTitle } 'key entry after cancelling the failed replacement'
    Invoke-Button $keyTitle
    Confirm-Account $fixture.key_user
    Invoke-Button '关闭标签页'
    Wait-Tab $passwordName
    Invoke-Button '新建标签页'
    Write-Output 'PASS failed key replacement left the imported key usable without the original file'

    $running = 2
    if ($ProtectedKey) {
        $protectedCopy = Join-Path $stage 'import-encrypted-key'
        [IO.File]::Copy($ProtectedKey, $protectedCopy)
        Select-TabItem '新建 SSH'
        Fill-Login $fixture.key_user $protectedCopy
        Enter-Secret ($protected.GetNetworkCredential().Password) '私钥口令（可选）'
        [TerminalWindowInput]::Enter($handle)
        Confirm-Account $fixture.key_user
        Invoke-Button '更新保存的连接'
        $null = Wait-For { Find-Button '取消保存连接' } 'protected key settings saved'
        Close-TestWindow -Terminals 3
        [IO.File]::Delete($protectedCopy)
        $json = [IO.File]::ReadAllText($catalog)
        if ($json.Contains('PRIVATE KEY-----') -or $json.Contains($protected.GetNetworkCredential().Password)) {
            throw 'Private key or passphrase found in the catalog'
        }
        Open-TestWindow
        Invoke-Button $keyTitle
        Confirm-Account $fixture.key_user
        $running = 1
        Write-Output 'PASS protected key authenticated after restart without the key file or another passphrase prompt'
        Invoke-Button '新建标签页'
    }

    Open-Editor $passwordTitle
    Set-Field '主机' 'saved-edit.invalid'
    Invoke-Button '取消'
    $null = Wait-For { Find-Button $passwordTitle } 'original saved account after cancelling'
    Open-Editor $passwordTitle
    Set-Field '主机' 'saved-edit.invalid'
    Set-Field '端口' '2222'
    Invoke-Button '保存更改'
    $offlineTitle = "$passwordName · $($fixture.password_user)@saved-edit.invalid:2222"
    $null = Wait-For { Find-Button $offlineTitle } 'offline edit without contacting the host'
    Close-TestWindow -Terminals $running
    $renamed = ([IO.File]::ReadAllText($catalog) | ConvertFrom-Json).connections |
        Where-Object { $_.endpoint.host -eq 'saved-edit.invalid' }
    if (!$renamed -or $renamed.protected) { throw 'Changing the host retained the previous password' }
    Open-TestWindow
    [TerminalWindowInput]::Resize($handle, 600, 510)
    $null = Wait-For { Find-Tab '已保存的连接' } 'narrow list after changing the host'
    Select-HostScope '最近使用'
    $null = Wait-For { (Find-Button $keyTitle) -and !(Find-Button $offlineTitle) } 'restart kept prior logins without transferring history to a new host'
    Select-HostScope '全部主机'
    Invoke-Button $offlineTitle
    Wait-SecretFocus '密码'
    Assert-VisibleControl $element::FocusedElement
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { (Find-Button $offlineTitle).Current.HasKeyboardFocus } 'Escape restored the selected account'
    Open-Editor $offlineTitle
    Invoke-Button '移除连接'
    $null = Wait-For { (Find-Button $keyTitle) -and !(Find-Button $offlineTitle) } 'only chosen saved login removed'
    Close-TestWindow
    Open-TestWindow
    $null = Wait-For { Find-Button $keyTitle } 'remaining entry persisted'
    if ((Find-Button $offlineTitle) -or (Find-Button $passwordTitle)) { throw 'Removed account returned after restart' }
    if ((Get-FileHash -LiteralPath $pins[0].FullName).Hash -ne $pinHash) { throw 'Editing changed host trust' }
    Write-Output 'PASS cancelled edit, offline host/port change, removal across restart, host trust preserved'
    Test-RemovedKeyRetry
    Close-TestWindow
} finally {
    if ($process) {
        if (!$process.HasExited -and (!$process.CloseMainWindow() -or !$process.WaitForExit(5000))) { $process.Kill(); $process.WaitForExit() }
        $process.Dispose()
    }
    $owned = Get-Item -LiteralPath $stage
    if ($owned.Parent.FullName -eq $tempRoot -and $owned.Name -eq $stageName) {
        Remove-Item -LiteralPath $owned.FullName -Recurse -Force
    }
}
