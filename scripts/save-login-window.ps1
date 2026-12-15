#Requires -Version 5.1
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')
. (Join-Path $PSScriptRoot 'terminal-input.ps1')
. (Join-Path $PSScriptRoot 'split-input.ps1')
. (Join-Path $PSScriptRoot 'ssh-fields.ps1')
. (Join-Path $PSScriptRoot 'host-access.ps1')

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

function Expand-OrganizationFields {
    Click-VisibleButton '分组和标签'
    $null = Wait-For {
        $group = (Find-Control '分组' $edit).Current.BoundingRectangle
        $tags = (Find-Control '标签' $edit).Current.BoundingRectangle
        $port = (Find-Control '端口' $edit).Current.BoundingRectangle
        # UIA excludes the group picker from the editable text area.
        $group.Width -gt $tags.Width / 2 -and $group.Right -lt $tags.Left -and
            [Math]::Abs($tags.Right - $port.Right) -le 1
    } 'two usable fields spanning the form after expanding groups and tags'
}

function Type-GroupName([string]$Name) {
    $null = Wait-For { (Find-Control '分组名称' $edit).Current.HasKeyboardFocus } "group editor focused for $Name"
    [TerminalWindowInput]::Text($handle, $Name)
    $null = Wait-For {
        $field = Find-Control '分组名称' $edit
        $field -and $field.GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty) -ceq $Name
    } "replaced the selected group name with $Name"
}

function Test-HostGroupMenu([string]$Source, [string]$Peer, [string]$Protected) {
    Open-LoginWindow
    Open-HostMenu $Source '编辑连接'
    $null = Wait-For { (Find-Button '保存更改') -and (Find-Control '主机' $edit).Current.HasKeyboardFocus } 'context edit focused the host'
    [TerminalWindowInput]::PressKeys($handle, 27)

    # Hold the file without FileShare.Delete to make Windows reject atomic replacement.
    $busy = [IO.File]::Open($catalog, 'Open', 'Read', 'ReadWrite')
    try {
        Open-HostMenu '折叠 运维' '重命名分组'
        Type-GroupName '上海'
        Click-VisibleButton '保存'
        $null = Wait-For { (Find-Button '重新读取') -and (Find-Button '折叠 运维') } 'failed group change kept the original directory'
    } finally {
        $busy.Dispose()
    }
    Click-VisibleButton '重新读取'
    $null = Wait-For { !(Find-Button '重新读取') -and (Find-Button '折叠 运维').Current.IsEnabled } 'retry after releasing the catalog'
    Open-HostMenu '折叠 运维' '重命名分组'
    Type-GroupName '上海'
    Click-VisibleButton '保存'
    $null = Wait-For { (Find-Button '折叠 上海') -and !(Find-Button '折叠 运维') } 'rename after restarting the directory'
    Set-Field $filter '上海 #灰度'
    $null = Wait-For { (Find-Button $Source) -and !(Find-Button $Peer) } 'renamed group with a tag filter'
    Open-HostMenu $Source '移动到分组'
    $role = [System.Windows.Automation.ControlType]::MenuItem
    Click-VisibleControl (Wait-For { Find-Control '未分组' $role } 'ungroup from the filtered list')
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '没有匹配的连接')) } 'moved account left the results'
    Set-Field $filter ''
    Open-HostMenu '折叠 上海' '解散分组'
    Click-VisibleButton '取消'
    $null = Wait-For { !(Find-Button '解散') -and (Find-Button '折叠 上海') } 'cancel kept the named group'
    Open-HostMenu '折叠 上海' '解散分组'
    Click-VisibleButton '解散'
    $null = Wait-For { !(Find-Button '折叠 上海') -and !(Find-Button '折叠 未分组') } 'last named group dissolved'
    Set-Field $filter '#CI'
    $null = Wait-For { Find-Button $Source } 'the original login remains searchable'
    Close-LoginWindow
    $entries = ([IO.File]::ReadAllText($catalog) | ConvertFrom-Json).connections
    $login = $entries | Where-Object { $_.endpoint.user -eq 'reader' }
    if ($entries.Count -ne 32 -or ($entries | Where-Object { $_.group }) -or $login.protected -cne $Protected) {
        throw 'Group menu changed an unrelated record or lost a login'
    }
    Open-LoginWindow
    Set-Field $filter '#CI'
    Open-HostMenu $Source '移动到分组'
    Click-VisibleControl (Wait-For { Find-Control '新建分组…' $role } 'create a destination from search')
    Type-GroupName '未分组'
    Click-VisibleButton '移动'
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '“未分组”是保留名称')) } 'invalid group name remains editable'
    Type-GroupName '构建'
    [TerminalWindowInput]::Enter($handle)
    $null = Wait-For { !(Find-Button '移动') -and (Find-Button $Source).Current.IsEnabled } 'new group accepted with Enter'
    Set-Field $filter ''
    $null = Wait-For { (Find-Button '折叠 构建') -and (Find-Button $Source) } 'first group created for a filtered account'
    if ($listener.Pending() -or $alternate.Pending()) { throw 'Opening a context menu started SSH' }
    Write-Output 'PASS context edit, failed group save, retry, rename, filtered move, dissolve and new group from search'

    Set-Field $filter '#CI'
    $null = Wait-For { (Find-Button $Source) -and !(Find-Button '折叠 构建') } 'filtered login before revocation'
    $login.PSObject.Properties.Remove('protected')
    $login.name = '部署'
    $updated = "部署 · reader@127.0.0.1:$port"
    $peerLogin = $entries | Where-Object { $_.endpoint.port -eq $other }
    $data = @{ version = 1; connections = @($login, $peerLogin) } | ConvertTo-Json -Depth 5
    [IO.File]::WriteAllText($catalog, $data)
    Click-VisibleButton $Source
    $null = Wait-For {
        if ($listener.Pending()) { throw 'Revoked credentials started SSH' }
        $field = Find-Control $filter $edit
        (Find-Button $updated).Current.IsEnabled -and !(Find-Button $Peer) -and (Find-Control '主机' $edit).Current.IsEnabled -and
            $field -and $field.GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty) -ceq '#CI'
    } 'refreshed directory kept the filtered list and manual form available'
    Set-Field $filter ''
    $null = Wait-For { Find-Button $Peer } 'clearing the filter revealed the second login'
    Click-VisibleButton $updated
    $null = Wait-For { (Find-Button '返回') -and (Find-Control '密码' $edit).Current.HasKeyboardFocus } 'revoked login prompts for a password'
    Close-LoginWindow
    if ($listener.Pending()) { throw 'Opening the updated login started SSH without a password' }
    Write-Output 'PASS external credential revocation preserved the filter and required a new password'
}

function Test-HostGroupDrag([string]$Protected) {
    # Reuse the encrypted login created for this listener. An accidental click would connect.
    $entries = @(
        @{ name = '发布'; group = '研发'; tags = @('CI', '灰度'); protected = $Protected
           endpoint = @{ host = '127.0.0.1'; port = $port; user = 'reader' }; auth = @{ method = 'password' } }
        @{ group = '运维'; tags = @('归档'); endpoint = @{ host = '127.0.0.1'; port = $other; user = 'ops' }; auth = @{ method = 'password' } }
        foreach ($i in 1..30) {
            @{ endpoint = @{ host = "node-$i.example.invalid"; port = 22; user = 'ops' }; auth = @{ method = 'password' } }
        }
    )
    $data = @{ version = 1; connections = $entries } | ConvertTo-Json -Depth 5
    [IO.File]::WriteAllText($catalog, $data)
    Open-LoginWindow
    $source = "发布 · reader@127.0.0.1:$port"
    $peer = "ops@127.0.0.1:$other"
    Click-VisibleButton '折叠 运维'
    $target = Wait-For { Find-Button '展开 运维' } 'folded destination'
    $from = (Find-Button $source).Current.BoundingRectangle
    $to = $target.Current.BoundingRectangle
    $x = $from.Left + $from.Width / 2
    $y = $from.Top + $from.Height / 2
    $tx = $to.Left + $to.Width / 2
    $ty = $to.Top + $to.Height / 2
    Move-SplitItem $x $y $tx $ty -Cancel

    $viewport = (Find-Control '主机列表' ([System.Windows.Automation.ControlType]::List)).Current.BoundingRectangle
    [TerminalWindowInput]::MovePointer($handle, $x, $y)
    [TerminalWindowInput]::LeftButton($true)
    try {
        [TerminalWindowInput]::MovePointer($handle, $x + 30, $y)
        [TerminalWindowInput]::MovePointer($handle, $x, $viewport.Bottom - 6)
        $null = Wait-For { !(Find-Button $source) -and (Find-Button 'ops@node-20.example.invalid') } 'stationary host drag scrolled the list'
        [TerminalWindowInput]::PressKeys($handle, 27)
    } finally {
        [TerminalWindowInput]::LeftButton($false)
    }
    $null = Wait-For {
        (Find-Button $source).Current.BoundingRectangle.Top -eq $from.Top -and
        (Find-Button '展开 运维').Current.BoundingRectangle.Top -eq $to.Top
    } 'Escape restored both the viewport and folded destination'
    if ([IO.File]::ReadAllText($catalog) -cne $data) { throw 'Cancelled drag wrote to the saved hosts' }
    Move-SplitItem $x $y $tx $ty
    $null = Wait-For {
        (Find-Button '折叠 运维') -and (Find-Button $source) -and (Find-Button $peer) -and !(Find-Button '折叠 研发')
    } 'drop revealed both hosts in the destination group'
    Close-LoginWindow
    $moved = ([IO.File]::ReadAllText($catalog) | ConvertFrom-Json).connections | Where-Object { $_.endpoint.user -eq 'reader' }
    if ($moved.group -cne '运维' -or $moved.protected -cne $Protected -or ($moved.tags -join ',') -cne 'CI,灰度') {
        throw 'Group drop lost the login or changed its credentials or tags'
    }
    if ($listener.Pending()) { throw 'Dragging a saved host opened an SSH connection' }
    Write-Output 'PASS cancelled host drag and edge scrolling, drop into a folded group kept tags and credentials without connecting'
    Test-PinnedHost $source $peer
    Test-HostGroupMenu $source $peer $Protected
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
    Expand-OrganizationFields
    Set-Field '分组' '研发'
    Set-Field '标签' '#Backup，归档'
    Click-VisibleButton '分组和标签'
    $null = Wait-For { !(Find-Control '分组' $edit) -and !(Find-Control '标签' $edit) } 'group and tag inputs collapsed before saving'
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
    Write-Output 'PASS collapsed group and tags survived save and restart, search restored collapse state, regrouping kept the saved password'
    Set-Field $filter 'reader'
    Invoke-Button '新建标签页'
    $null = Wait-For { (Read-Field $filter) -eq '' -and (Find-Button $title) } 'independent host list in the new tab'
    Invoke-Button "编辑 $title"
    $null = Wait-For { Find-Button '保存更改' } 'saved account editor'
    Enter-Secret $replacement
    Set-Field '连接名称' $ops
    $title = "$ops · $title"
    Click-VisibleButton '保存更改'
    $null = Wait-For { Find-Button $title } 'saved account after replacing the password'
    if ((Read-PasswordRecord) -ceq $before) { throw 'Password change left the original encrypted record intact' }
    Invoke-Button '关闭标签页'
    $null = Wait-For { (Read-Field $filter) -eq 'reader' -and (Find-Button $title) } 'renamed host in the original filtered list'
    Set-Field $filter ''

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
    Expand-OrganizationFields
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
    # Group tests need the directory and the manual form side by side.
    Remove-TestWindowState $stage
    Test-HostGroupDrag $before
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
