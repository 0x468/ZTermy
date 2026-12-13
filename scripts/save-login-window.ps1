#Requires -Version 5.1
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')
. (Join-Path $PSScriptRoot 'terminal-input.ps1')
. (Join-Path $PSScriptRoot 'ssh-fields.ps1')

$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Executable).ProviderPath)
$start.UseShellExecute = $false
$start.EnvironmentVariables['ZTERMY_TEST_ISOLATED_SHELLS'] = '1'
$tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$stageName = 'ztermy-save-' + [guid]::NewGuid().ToString('N')
$stage = [IO.Directory]::CreateDirectory((Join-Path $tempRoot $stageName)).FullName
$start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $stage
$catalog = Join-Path $stage 'connections.json'
$edit = [System.Windows.Automation.ControlType]::Edit
$filter = '筛选已保存的连接'
$process = $null

function Open-LoginWindow {
    $script:process = [Diagnostics.Process]::Start($start)
    $script:window = Wait-ForSshWindow
    $script:handle = [IntPtr]$window.Current.NativeWindowHandle
}

function Close-LoginWindow {
    if (!$process.CloseMainWindow() -or !$process.WaitForExit(5000) -or $process.ExitCode -ne 0) {
        throw 'The offline login window did not exit cleanly'
    }
    $process.Dispose()
    $script:process = $null
}

function Read-PasswordRecord {
    $json = [IO.File]::ReadAllText($catalog)
    if ($json.Contains($initial) -or $json.Contains($replacement)) { throw 'Plaintext password in the catalog' }
    $record = ($json | ConvertFrom-Json).connections[0]
    if ($record.protected -notmatch '^(?:[0-9a-f]{2})+$') { throw 'Missing encrypted password' }
    $record.protected
}

function Confirm-ManualDraft([string]$User, [int]$Port, [string]$Name) {
    foreach ($entry in @{'主机'='127.0.0.1'; '端口'="$Port"; '用户名'=$User; '连接名称'=$Name}.GetEnumerator()) {
        $field = Find-Control $entry.Key $edit
        if (!$field -or $field.GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty) -cne $entry.Value) {
            throw "Saving changed the manual field '$($entry.Key)'"
        }
    }
}

$listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
$alternate = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
try {
    $listener.Start()
    $alternate.Start()
    $port = $listener.LocalEndpoint.Port
    $other = $alternate.LocalEndpoint.Port
    $title = "reader@127.0.0.1:$port"
    $ops = "ops@127.0.0.1:$port"
    $initial = [guid]::NewGuid().ToString('N')
    $replacement = [guid]::NewGuid().ToString('N')

    Open-LoginWindow
    Set-Field '主机' '127.0.0.1'
    Set-Field '端口' "$port"
    Set-Field '用户名' 'reader'
    Set-Field '连接名称' '测试 DB'
    Set-Field '分组' '研发'
    Set-Field '标签' '#Backup，归档'
    Enter-Secret $initial
    Click-VisibleButton '保存连接'
    $null = Wait-For { Find-Button "测试 DB · $title" } 'first saved account alongside the form'
    Confirm-ManualDraft 'reader' $port '测试 DB'
    $before = Read-PasswordRecord
    Close-LoginWindow

    Open-LoginWindow
    Click-VisibleButton '折叠 研发'
    $null = Wait-For { (Find-Button '展开 研发') -and !(Find-Button "测试 DB · $title") } 'hidden hosts after collapsing a group'
    Set-Field $filter '研发 #BACKUP #归档 reader'
    $null = Wait-For { Find-Button "测试 DB · $title" } 'mixed search across a collapsed group after restart'
    Set-Field $filter '#back'
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '没有匹配的连接')) } 'tag prefix is not an exact match'
    Set-Field $filter ''
    $null = Wait-For { (Find-Button '展开 研发') -and !(Find-Button "测试 DB · $title") } 'clearing search restored the collapsed group'
    (Find-Control $filter $edit).SetFocus()
    [TerminalWindowInput]::PressKeys($handle, 40)
    $null = Wait-For { (Find-Button '展开 研发').Current.HasKeyboardFocus } 'Down to the collapsed group'
    [TerminalWindowInput]::PressKeys($handle, 39)
    $null = Wait-For { (Find-Button '折叠 研发').Current.HasKeyboardFocus } 'Right expands the focused group'
    [TerminalWindowInput]::PressKeys($handle, 40)
    $null = Wait-For { (Find-Button "测试 DB · $title").Current.HasKeyboardFocus } 'Down to the grouped host'
    [TerminalWindowInput]::PressKeys($handle, 113)
    $null = Wait-For { Find-Button '保存更改' } 'named account editor after restart'
    Set-Field '连接名称' ''
    Set-Field '分组' '运维'
    Set-Field '标签' ''
    Click-VisibleButton '保存更改'
    $null = Wait-For { (Find-Button '折叠 运维') -and (Find-Button $title) -and !(Find-Button '折叠 研发') } 'account moved and empty group removed'
    if ((Read-PasswordRecord) -cne $before) { throw 'Organizing the account changed the encrypted password' }
    Set-Field $filter '#backup'
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '没有匹配的连接')) } 'removed tag no longer matches'
    Set-Field $filter ''
    Write-Output 'PASS groups and tags survived restart, search restored collapse state, regrouping kept the saved password'
    Invoke-Button "编辑 $title"
    $null = Wait-For { Find-Button '保存更改' } 'saved account editor'
    Enter-Secret $replacement
    Set-Field '连接名称' $ops
    $title = "$ops · $title"
    Click-VisibleButton '保存更改'
    $null = Wait-For { Find-Button $title } 'saved account after replacing the password'
    if ((Read-PasswordRecord) -ceq $before) { throw 'Password change left the original encrypted record intact' }

    Set-Field '主机' '127.0.0.1'
    Set-Field '端口' "$other"
    Set-Field '用户名' 'reader'
    Set-Field '连接名称' '测试 DB'
    Enter-Secret $initial
    Click-VisibleButton '保存连接'
    $otherTitle = "测试 DB · reader@127.0.0.1:$other"
    $null = Wait-For { (Find-Button $title) -and (Find-Button $otherTitle) } 'separate logins on two ports'
    $size = (Get-Item -LiteralPath $catalog).Length
    $wide = $window.Current.BoundingRectangle

    [TerminalWindowInput]::Resize($handle, 455, 420)
    Select-TabItem '新建 SSH'
    Set-Field '端口' "$port"
    Set-Field '用户名' 'ops'
    Assert-VisibleControl (Find-Control '连接名称' $edit)
    Assert-VisibleControl (Find-Button '连接')
    Click-VisibleButton '保存连接'
    $null = Wait-For { (Get-Item -LiteralPath $catalog).Length -gt $size } 'second user saved at minimum size'
    Confirm-ManualDraft 'ops' $port '测试 DB'
    $record = ([IO.File]::ReadAllText($catalog) | ConvertFrom-Json).connections | Where-Object { $_.endpoint.user -eq 'ops' }
    if ($record.protected) { throw 'A new account inherited the previous password' }
    Select-TabItem '已保存的连接'
    Set-Field $filter 'db'
    $opsTitle = "测试 DB · $ops"
    $null = Wait-For { (Find-Button $otherTitle) -and (Find-Button $opsTitle) -and !(Find-Button $title) } 'both accounts with the same name'
    Set-Field $filter 'db ops@127'
    $null = Wait-For { (Find-Button $opsTitle) -and !(Find-Button $otherTitle) } 'narrowed by name and account'
    Set-Field $filter $ops
    $null = Wait-For { (Find-Button $opsTitle) -and (Find-Button $title) } 'account and conflicting name both matched'
    if ((Find-Button $opsTitle).Current.BoundingRectangle.Top -gt (Find-Button $title).Current.BoundingRectangle.Top) {
        throw 'A display name took precedence over the exact login'
    }
    (Find-Control $filter $edit).SetFocus()
    [TerminalWindowInput]::Enter($handle)
    $null = Wait-For {
        $field = Find-Control '密码' $edit
        (Find-Button '返回') -and $field.Current.IsPassword -and $field.Current.HasKeyboardFocus
    } 'an account saved without a password prompts on open'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Set-Field $filter ''
    $null = Wait-For { Find-Button '折叠 运维' } 'group restored after clearing search'
    [TerminalWindowInput]::Resize($handle, $wide.Width, $wide.Height)
    $null = Wait-For { (Find-Control '主机' $edit) -and (Find-Button $opsTitle) } 'manual form and directory side by side'
    Click-VisibleButton $opsTitle
    $null = Wait-For { (Find-Button '返回') -and (Find-Control '密码' $edit).Current.HasKeyboardFocus } 'account prompt next to the directory'
    Click-VisibleButton '折叠 运维'
    $null = Wait-For { (Find-Button '展开 运维').Current.HasKeyboardFocus -and (Find-Button '返回') } 'group focused beside the open prompt'
    [TerminalWindowInput]::Resize($handle, 455, 420)
    $null = Wait-For {
        !(Find-Button '展开 运维') -and (Find-Button '返回') -and (Find-Control '密码' $edit).Current.HasKeyboardFocus
    } 'password regains focus when narrowing hides the group header'
    Close-LoginWindow
    if ($listener.Pending() -or $alternate.Pending()) { throw 'Saving an offline connection opened a network socket' }
    Write-Output 'PASS offline save, credential isolation, exact login ahead of a conflicting name and focus after hiding the directory'
} finally {
    $listener.Stop()
    $alternate.Stop()
    if ($process) {
        if (!$process.HasExited -and (!$process.CloseMainWindow() -or !$process.WaitForExit(5000))) {
            $process.Kill()
            $process.WaitForExit()
        }
        $process.Dispose()
    }
    $owned = Get-Item -LiteralPath $stage
    if ($owned.Parent.FullName -eq $tempRoot -and $owned.Name -eq $stageName) {
        Remove-Item -LiteralPath $owned.FullName -Recurse -Force
    }
}
