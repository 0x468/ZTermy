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
    Enter-Secret $initial
    Click-VisibleButton '保存连接'
    $null = Wait-For { Find-Button "测试 DB · $title" } 'first saved account alongside the form'
    Confirm-ManualDraft 'reader' $port '测试 DB'
    $before = Read-PasswordRecord
    Close-LoginWindow

    Open-LoginWindow
    Invoke-Button "编辑 测试 DB · $title"
    $null = Wait-For { Find-Button '保存更改' } 'named account editor after restart'
    Set-Field '连接名称' ''
    Click-VisibleButton '保存更改'
    $null = Wait-For { Find-Button $title } 'original account label after clearing its name'
    if ((Read-PasswordRecord) -cne $before) { throw 'Clearing a name changed the encrypted password' }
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
    Set-Field '筛选已保存的连接' 'db'
    $opsTitle = "测试 DB · $ops"
    $null = Wait-For { (Find-Button $otherTitle) -and (Find-Button $opsTitle) -and !(Find-Button $title) } 'both accounts with the same name'
    Set-Field '筛选已保存的连接' 'db ops@127'
    $null = Wait-For { (Find-Button $opsTitle) -and !(Find-Button $otherTitle) } 'narrowed by name and account'
    Set-Field '筛选已保存的连接' $ops
    $null = Wait-For { (Find-Button $opsTitle) -and (Find-Button $title) } 'account and conflicting name both matched'
    if ((Find-Button $opsTitle).Current.BoundingRectangle.Top -gt (Find-Button $title).Current.BoundingRectangle.Top) {
        throw 'A display name took precedence over the exact login'
    }
    (Find-Control '筛选已保存的连接' $edit).SetFocus()
    [TerminalWindowInput]::Enter($handle)
    $null = Wait-For {
        $field = Find-Control '密码' $edit
        (Find-Button '返回') -and $field.Current.IsPassword -and $field.Current.HasKeyboardFocus
    } 'an account saved without a password prompts on open'
    Close-LoginWindow
    if ($listener.Pending() -or $alternate.Pending()) { throw 'Saving an offline connection opened a network socket' }
    Write-Output 'PASS offline save, credential isolation, renaming, narrow search and exact login ahead of a conflicting name'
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
