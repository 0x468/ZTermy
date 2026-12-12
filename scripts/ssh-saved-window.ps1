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
. (Join-Path $PSScriptRoot 'ssh-fields.ps1')
$fixture = Get-Content -LiteralPath (Join-Path $Lab 'settings.json') -Raw | ConvertFrom-Json
$fingerprints = @(Get-LabFingerprints $fixture (Join-Path $Lab 'known_hosts'))
$credential = Import-Clixml -LiteralPath (Join-Path $Lab 'password.clixml')
$authority = if ([int]$fixture.port -eq 22) { $fixture.host } else { "$($fixture.host):$($fixture.port)" }
$keyTitle = "$($fixture.key_user)@$authority"
$passwordTitle = "$($fixture.password_user)@$authority"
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

function Close-TestWindow {
    if (!$process.CloseMainWindow() -or !$process.WaitForExit(5000) -or $process.ExitCode -ne 0) {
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

function Open-TerminalOption([string]$Name) {
    $trigger = Wait-For { Find-Button '终端选项' } 'terminal options disclosure'
    $trigger.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
    $box = Wait-For {
        $item = Find-Control $Name ([System.Windows.Automation.ControlType]::CheckBox)
        if ($item -and $item.Current.IsEnabled -and !$item.Current.IsOffscreen) { $item }
    } "terminal option $Name"
    $box.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
}

function Enable-TerminalOption([string]$Name) {
    $toggle = Open-TerminalOption $Name
    $toggle.Toggle()
    $null = Wait-For { $toggle.Current.ToggleState -eq 'On' } "$Name selected"
    (Find-Button '终端选项').SetFocus()
    [TerminalWindowInput]::PressKeys($handle, 32)
    $null = Wait-For { !(Find-Control $Name ([System.Windows.Automation.ControlType]::CheckBox)) } 'collapsed options left the accessibility tree'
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
    Open-TestWindow
    Fill-Login $fixture.key_user $fixture.private_key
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
    Invoke-Button '新建标签页'
    Fill-Login $fixture.password_user
    Enter-Secret ($credential.GetNetworkCredential().Password)
    [TerminalWindowInput]::Enter($handle)
    Confirm-Account $fixture.password_user
    $passwordCharmap = Read-RemoteCharmap
    Invoke-Button '保存连接'
    $null = Wait-For { Find-Button '取消保存连接' } 'password login saved'
    Close-TestWindow

    $document = [IO.File]::ReadAllText($catalog) | ConvertFrom-Json
    if ($document.version -ne 1 -or ($document.psobject.Properties.Name | Sort-Object) -join ',' -ne 'connections,version') {
        throw 'Unexpected saved connections format'
    }
    $entries = $document.connections
    if ($entries.Count -ne 2) { throw 'Both users must be saved separately' }
    foreach ($entry in $entries) {
        $fields = if ($entry.endpoint.user -eq $fixture.key_user) { 'auth,endpoint,utf8_locale' } else { 'auth,endpoint' }
        if (($entry.psobject.Properties.Name | Sort-Object) -join ',' -ne $fields -or
            ($entry.endpoint.psobject.Properties.Name | Sort-Object) -join ',' -ne 'host,port,user') {
            throw 'Unexpected persisted connection fields'
        }
        $names = ($entry.auth.psobject.Properties.Name | Sort-Object) -join ','
        if ($entry.endpoint.user -eq $fixture.key_user) {
            if ($entry.utf8_locale -ne $true -or $names -ne 'ask_passphrase,method,path' -or $entry.auth.method -ne 'key' -or
                $entry.auth.path -ne $fixture.private_key -or $entry.auth.ask_passphrase) { throw 'Incorrect saved key settings' }
        } elseif ($entry.endpoint.user -ne $fixture.password_user -or $names -ne 'method' -or $entry.auth.method -ne 'password') {
            throw 'Unexpected persisted authentication data'
        }
    }
    $pins = @(Get-ChildItem -LiteralPath (Join-Path $stage 'hosts') -File)
    $pinHash = (Get-FileHash -LiteralPath $pins[0].FullName).Hash
    Open-TestWindow
    $null = Wait-For { Find-Button $keyTitle } 'saved key account after restart'
    Open-Editor $passwordTitle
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
    Invoke-Button '新建标签页'
    Invoke-Button $passwordTitle
    Wait-SecretFocus '密码'
    Invoke-Button $keyTitle
    Confirm-Account $fixture.key_user
    Invoke-Button '关闭标签页'
    Wait-Tab $keyTitle
    Write-Output 'PASS switched directly from password prompt to the saved key account and verified the remote user'

    Invoke-Button '新建标签页'
    [TerminalWindowInput]::Resize($handle, 600, 510)
    $null = Wait-For { $window.Current.BoundingRectangle.Width -lt 710 } 'narrow saved list'
    Select-TabItem '新建 SSH'
    Enter-Secret ($credential.GetNetworkCredential().Password)
    Select-TabItem '已保存的连接'
    Invoke-Button $passwordTitle
    Wait-SecretFocus '密码'
    $frame = $window.Current.BoundingRectangle
    $field = $element::FocusedElement.Current.BoundingRectangle
    if ($field.Top -lt $frame.Top -or $field.Bottom -gt $frame.Bottom -or (Find-Control '主机' ([System.Windows.Automation.ControlType]::Edit))) {
        throw "Saved password prompt geometry: field $field, window $frame, host editor present: $([bool](Find-Control '主机' ([System.Windows.Automation.ControlType]::Edit)))"
    }
    [TerminalWindowInput]::Enter($handle)
    $null = Wait-For {
        $window.FindFirst($tree::Descendants, (Named '身份验证失败，请检查用户名和凭据'))
    } 'previously typed password cleared on account selection'
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For {
        $button = Find-Button $passwordTitle
        $button -and $button.Current.HasKeyboardFocus
    } 'Escape restored the selected saved account'
    [TerminalWindowInput]::PressKeys($handle, 13)
    Wait-SecretFocus '密码'
    Enter-Secret ($credential.GetNetworkCredential().Password)
    [TerminalWindowInput]::Enter($handle)
    Confirm-Account $fixture.password_user
    if ((Read-RemoteCharmap) -ne $passwordCharmap) { throw 'Saved password account changed its character environment' }
    Send-Line 'printf "SAVED-TERM-%s\n" "$TERM"'
    $null = Wait-Text '(?m)^SAVED-TERM-ztermy-sixel\s*$'
    Test-SecondTerminal $passwordTitle
    Write-Output "PASS Bash UTF-8 input and Backspace on first login, reconnect and after restart; password account kept $passwordCharmap"
    Write-Output 'PASS two saved accounts after restart, filtered Enter authenticates with the key, fresh password in narrow window'

    Invoke-Button '新建标签页'
    Open-Editor $keyTitle
    $option = Open-TerminalOption '请求 UTF-8 字符环境'
    $save = (Find-Button '保存更改').Current.BoundingRectangle
    if ($option.Current.ToggleState -ne 'On' -or $save.Bottom -gt $window.Current.BoundingRectangle.Bottom) {
        throw 'Narrow key editor lost the saved UTF-8 choice or clipped the save button'
    }
    Set-Field '私钥文件' (Join-Path $stage 'absent-key')
    Invoke-Button '保存更改'
    Invoke-Button $keyTitle
    $null = Wait-For { $button = Find-Button '重试'; $button -and $button.Current.HasKeyboardFocus } 'retry focused after a missing key'
    if (Find-Control '私钥口令' ([System.Windows.Automation.ControlType]::Edit)) { throw 'An unencrypted missing key prompted for a passphrase' }
    Invoke-Button '返回'
    Open-Editor $keyTitle
    Set-Field '私钥文件' $fixture.private_key
    Invoke-Button '保存更改'
    $null = Wait-For { Find-Button $keyTitle } 'original key location restored'
    Write-Output 'PASS missing unencrypted key offers retry without requesting a passphrase'

    if ($ProtectedKey) {
        Fill-Login $fixture.key_user $ProtectedKey
        Enter-Secret ($protected.GetNetworkCredential().Password) '私钥口令（可选）'
        [TerminalWindowInput]::Enter($handle)
        Confirm-Account $fixture.key_user
        Invoke-Button '更新保存的连接'
        $null = Wait-For { Find-Button '取消保存连接' } 'protected key settings saved'
        Close-TestWindow
        if ([IO.File]::ReadAllText($catalog).Contains($protected.GetNetworkCredential().Password)) {
            throw 'Passphrase found in the catalog'
        }
        Open-TestWindow
        Invoke-Button $keyTitle
        Wait-SecretFocus '私钥口令'
        Enter-Secret ($protected.GetNetworkCredential().Password) '私钥口令'
        [TerminalWindowInput]::Enter($handle)
        Confirm-Account $fixture.key_user
        Write-Output 'PASS protected key saved, restarted, prompted for a fresh passphrase and authenticated'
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
    $offlineTitle = "$($fixture.password_user)@saved-edit.invalid:2222"
    $null = Wait-For { Find-Button $offlineTitle } 'offline edit without contacting the host'
    Close-TestWindow
    Open-TestWindow
    Open-Editor $offlineTitle
    Invoke-Button '移除连接'
    $null = Wait-For { (Find-Button $keyTitle) -and !(Find-Button $offlineTitle) } 'only chosen saved login removed'
    Close-TestWindow
    Open-TestWindow
    $null = Wait-For { Find-Button $keyTitle } 'remaining entry persisted'
    if ((Find-Button $offlineTitle) -or (Find-Button $passwordTitle)) { throw 'Removed account returned after restart' }
    if ((Get-FileHash -LiteralPath $pins[0].FullName).Hash -ne $pinHash) { throw 'Editing changed host trust' }
    Write-Output 'PASS cancelled edit, offline host/port change, removal across restart, host trust preserved'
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
