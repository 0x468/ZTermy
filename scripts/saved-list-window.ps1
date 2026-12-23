#Requires -Version 5.1
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Executable, [switch]$Clipboard)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')
. (Join-Path $PSScriptRoot 'terminal-input.ps1')
. (Join-Path $PSScriptRoot 'host-access.ps1')

$tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$stageName = 'ztermy-list-' + [guid]::NewGuid().ToString('N')
$stage = [IO.Directory]::CreateDirectory((Join-Path $tempRoot $stageName)).FullName
$catalog = Join-Path $stage 'connections.json'
$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Executable).ProviderPath)
$start.UseShellExecute = $false
$start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $stage
$process = $null
$editRole = [System.Windows.Automation.ControlType]::Edit
$filter = '筛选已保存的连接'
$first = 'ops@node-47.example.invalid:2222'
$last = 'ops@node-48.example.invalid:2222'
$query = 'oPs 2222 nOde-'

function Wait-Focused([string]$Name) {
    $focused = [System.Windows.Automation.PropertyCondition]::new($element::HasKeyboardFocusProperty, $true)
    $match = [System.Windows.Automation.AndCondition]::new((Named $Name), $focused)
    $null = Wait-For {
        $window.FindFirst($tree::Descendants, $match)
    } "keyboard focus on $Name"
}

function Wait-SavedPrompt([string]$Account) {
    # The sidebar button and the credential heading share the account name.
    $null = Wait-For { Find-Control $Account ([System.Windows.Automation.ControlType]::Text) } "login heading for $Account"
    Wait-Focused '密码'
}

function Wait-Draft {
    $null = Wait-For {
        (Find-Control '主机' $editRole) -and (Read-Field '主机') -eq 'unfinished.example.invalid' -and
            (Read-Field '端口') -eq '2209' -and (Read-Field '用户名') -eq 'draft-user'
    } 'the original manual draft'
}

function Test-DraftSwitch([string]$Sftp, [string]$Ssh) {
    Select-TabItem $Sftp
    Wait-Tab 'SFTP 连接'
    Wait-Draft
    if (Find-Tab '新建连接') { throw 'Switching to SFTP opened a second workspace tab' }
    if (Find-Button '终端选项') { throw 'SFTP still exposes terminal options' }
    [TerminalWindowInput]::Chord($handle, @(17,70))
    Wait-Focused $filter
    Wait-EnterTarget 'SFTP' $first
    if ((Read-Field $filter) -cne $query) { throw 'Switching to SFTP changed the host search' }

    Select-TabItem $Ssh
    Wait-Tab '新建连接'
    Wait-Draft
    if (Find-Tab 'SFTP 连接') { throw 'Switching back left a separate SFTP tab' }
    [TerminalWindowInput]::Chord($handle, @(17,70))
    Wait-Focused $filter
    Wait-EnterTarget 'SSH' $first
    Write-Output 'PASS in-place SSH and SFTP switch kept the draft and changed the filtered Enter target'
}

function Get-HostViewport {
    (Find-Control '主机列表' ([System.Windows.Automation.ControlType]::List)).Current.BoundingRectangle
}

function Test-PageNavigation {
    $viewport = Get-HostViewport
    $role = [System.Windows.Automation.PropertyCondition]::new(
        $element::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
    $visible = @($window.FindAll($tree::Descendants, $role) | Where-Object {
        if ($_.Current.Name -like 'reader@node-*') {
            $r = $_.Current.BoundingRectangle
            $viewport.Contains($r)
        }
    })
    [TerminalWindowInput]::PressKeys($handle, 34)
    Wait-Focused ('reader@node-{0:D2}.example.invalid' -f ($visible.Count + 1))
    [TerminalWindowInput]::PressKeys($handle, 33)
    Wait-Focused $top
    $visible.Count
}

try {
    $entries = @(foreach ($n in 1..48) {
        $port = if ($n -ge 47) { 2222 } else { 22 }
        $user = if ($n -ge 45) { 'ops' } else { 'reader' }
        @{ endpoint = @{ host = 'node-{0:D2}.example.invalid' -f $n; port = $port; user = $user }
           auth = @{ method = 'password' } }
    })
    [IO.File]::WriteAllText($catalog, (@{version=1; connections=$entries} | ConvertTo-Json -Depth 5))
    $process = [Diagnostics.Process]::Start($start)
    $window = Wait-ForSshWindow
    $handle = [IntPtr]$window.Current.NativeWindowHandle
    $null = Wait-For { Find-Control $filter $editRole } 'saved connection filter'
    Set-Field '主机' 'build.example.invalid'
    (Find-Control '主机' $editRole).SetFocus()
    Wait-Focused '主机'
    [TerminalWindowInput]::Enter($handle)
    Wait-Focused '用户名'
    Set-Field '端口' '65536'
    (Find-Control '端口' $editRole).SetFocus()
    Wait-Focused '端口'
    [TerminalWindowInput]::Enter($handle)
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '端口范围为 1–65535')) } 'port error before username'
    Wait-Focused '端口'
    Set-Field '端口' '2201'
    [TerminalWindowInput]::Enter($handle)
    Wait-Focused '用户名'
    Set-Field '用户名' 'builder'
    [TerminalWindowInput]::Enter($handle)
    Wait-Focused '密码'
    Set-Field '端口' '2202'
    (Find-Control '端口' $editRole).SetFocus()
    Wait-Focused '端口'
    [TerminalWindowInput]::Enter($handle)
    Wait-Focused '密码'
    Write-Output 'PASS Enter in port reports an invalid value and advances to the missing username or password'
    Set-Field '主机' 'ops@[2001:db8::25]:2203'
    (Find-Control '主机' $editRole).SetFocus()
    Wait-Focused '主机'
    [TerminalWindowInput]::Enter($handle)
    Wait-Focused '密码'
    if ((Read-Field '主机') -cne '2001:db8::25' -or (Read-Field '端口') -cne '2203' -or
        (Read-Field '用户名') -cne 'ops') { throw 'Typed SSH target split incorrectly' }
    Set-Field '主机' 'other@host:65536'
    Click-VisibleButton '保存连接'
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '端口范围为 1–65535')) } 'invalid port before saving'
    Wait-Focused '主机'
    if ((Read-Field '用户名') -cne 'ops' -or (Read-Field '端口') -cne '2203') { throw 'Invalid address overwrote the account' }
    Write-Output 'PASS Enter advances to missing credentials, splits an IPv6 destination and keeps the account after a bad port'
    if ($Clipboard) {
        foreach ($paste in @(@(17,86), @(16,45))) {
            Set-Field '主机' 'ssh://build@[2001:db8::25]:2203'
            (Find-Control '主机' $editRole).SetFocus()
            Wait-Focused '主机'
            [TerminalWindowInput]::Chord($handle, @(17,65))
            [TerminalWindowInput]::Chord($handle, @(17,67))
            [TerminalWindowInput]::Chord($handle, $paste)
            Wait-Focused '密码'
            if ((Read-Field '主机') -cne '2001:db8::25' -or (Read-Field '端口') -cne '2203' -or
                (Read-Field '用户名') -cne 'build') { throw 'Pasted SSH target split incorrectly' }
        }
        Write-Output 'PASS Ctrl+V and Shift+Insert split an IPv6 SSH URI and wait for credentials'
    }
    Set-Field '主机' 'unfinished.example.invalid'
    Set-Field '端口' '2209'
    Set-Field '用户名' 'draft-user'
    Wait-Draft
    (Find-Control '主机' $editRole).SetFocus()
    [TerminalWindowInput]::Chord($handle, [int[]](17,70))
    Wait-Focused $filter
    $top = 'reader@node-01.example.invalid'
    Test-HostPicker $top $last
    [TerminalWindowInput]::PressKeys($handle, 40)
    Wait-Focused $top
    $full = Test-PageNavigation
    $height = (Get-HostViewport).Height
    $frame = $window.Current.BoundingRectangle
    $step = (Find-Button 'reader@node-02.example.invalid').Current.BoundingRectangle.Top - (Find-Button $top).Current.BoundingRectangle.Top
    [TerminalWindowInput]::Resize($handle, $frame.Width, ($frame.Height - 2 * $step))
    # UI Automation can publish the resized HWND before the list has been laid out.
    $null = Wait-For { [Math]::Abs((Get-HostViewport).Height - $height + 2 * $step) -le 1 } 'shorter catalog'
    $short = Test-PageNavigation
    if ($short -ne $full - 2) { throw "Removing two row heights changed the visible count from $full to $short" }
    [TerminalWindowInput]::Resize($handle, $frame.Width, $frame.Height)
    $null = Wait-For { (Get-HostViewport).Height -eq $height } 'restored catalog height'
    Scroll-PastRow $top -ReturnToStart
    Wait-Focused $top
    Scroll-PastRow $top
    [TerminalWindowInput]::PressKeys($handle, @(113,13,40))
    Wait-Focused 'reader@node-02.example.invalid'
    [TerminalWindowInput]::Chord($handle, [int[]](17,70))
    Wait-Focused $filter
    Write-Output "PASS paging by $full and $short visible rows, F2 and Enter ignore an off-screen account and Down resumes from it"
    [TerminalWindowInput]::Text($handle, $query)
    $null = Wait-For { (Find-Button $first) -and (Find-Button $last) -and
        !(Find-Button 'reader@node-01.example.invalid') } 'two filtered identities including non-default port'
    Wait-EnterTarget 'SSH' $first
    Test-DraftSwitch 'SFTP 文件' 'SSH 终端'

    [TerminalWindowInput]::Chord($handle, @(18,13))
    Wait-Tab 'SFTP 连接'
    Wait-SavedPrompt $first
    Assert-VisibleControl (Find-Control 'SFTP' ([System.Windows.Automation.ControlType]::Text))
    [TerminalWindowInput]::Chord($handle, @(17,70))
    Wait-Focused $filter
    Set-Field $filter 'OPS 48'
    $null = Wait-For { (Find-Button $last) -and !(Find-Button $first) } 'independent SFTP search'
    Wait-EnterTarget 'SFTP' $last
    [TerminalWindowInput]::Chord($handle, @(18,13))
    Wait-Tab '新建连接 · 2'
    Wait-SavedPrompt $last
    Invoke-Button '关闭标签页'
    Wait-Tab 'SFTP 连接'
    Invoke-Button '关闭标签页'
    Wait-Draft
    Wait-Focused $filter
    if ((Read-Field $filter) -cne $query) { throw 'Opening SFTP changed the original search' }
    Write-Output 'PASS Alt+Enter opens the first match in a separate SFTP or SSH tab and preserves the draft and search'

    [TerminalWindowInput]::Key($handle,40,1)
    Wait-Focused $first
    [TerminalWindowInput]::Key($handle,40,1)
    Wait-Focused $last
    if ($window.FindFirst($tree::Descendants, (Named "Enter · SSH · $first"))) {
        throw 'Moving to another row kept the Enter hint for the first match'
    }
    $rowTop = (Find-Button $last).Current.BoundingRectangle.Top
    [TerminalWindowInput]::Enter($handle)
    Wait-SavedPrompt $last
    [TerminalWindowInput]::Chord($handle, @(17,70))
    Wait-Focused $filter
    Wait-Draft
    Click-VisibleButton $first
    Wait-SavedPrompt $first
    if ([Math]::Abs((Find-Button $last).Current.BoundingRectangle.Top - $rowTop) -gt 1) {
        throw 'Opening credentials moved the saved account list'
    }
    Click-VisibleButton $last
    Wait-SavedPrompt $last
    (Find-Control $filter $editRole).SetFocus()
    Wait-Focused $filter
    [TerminalWindowInput]::Resize($handle,470,480)
    $null = Wait-For { !(Find-Control $filter $editRole) } 'narrow credentials without the sidebar'
    Wait-SavedPrompt $last
    [TerminalWindowInput]::Resize($handle,$frame.Width,$frame.Height)
    $null = Wait-For { Find-Button $last } 'account list beside the password input'
    Wait-SavedPrompt $last
    [TerminalWindowInput]::PressKeys($handle,27)
    Wait-Focused $last
    Wait-Draft
    if ((Read-Field $filter) -cne $query) { throw 'Returning from credentials reset the filter' }
    Write-Output 'PASS Ctrl+F from credentials, direct account switch, password focus and Escape to the same row'

    [TerminalWindowInput]::PressKeys($handle,113)
    $null = Wait-For {
        (Find-Button '保存更改') -and (Read-Field '主机') -eq 'node-48.example.invalid' -and
            (Read-Field '端口') -eq '2222' -and (Read-Field '用户名') -eq 'ops'
    } 'F2 edits the second filtered connection'
    Wait-Focused '主机'
    Set-Field '主机' 'renamed.example.invalid'
    [TerminalWindowInput]::PressKeys($handle,27)
    Wait-Draft
    Wait-Focused $last
    Invoke-Button '新建标签页'
    $null = Wait-For { (Find-Control $filter $editRole) -and (Read-Field $filter) -eq '' -and
        (Find-Button 'reader@node-01.example.invalid') } 'independent list in a new tab'
    Invoke-Button '关闭标签页'
    $null = Wait-For { (Read-Field $filter) -ceq $query } 'previous tab restoring its search'
    Wait-Focused $last
    Wait-Draft
    Write-Output 'PASS 48 hosts, multi-word filter, filtered keyboard navigation, login and edit cancellation preserve the manual draft'

    $wide = $window.Current.BoundingRectangle
    [TerminalWindowInput]::Resize($handle,455,420)
    Select-TabItem '新建 SSH'
    Wait-Focused '主机'
    Wait-Draft
    if (Find-Control $filter $editRole) { throw 'The narrow form still contains the catalog' }
    Test-DraftSwitch '新建 SFTP' '新建 SSH'
    if (Find-Control '主机' $editRole) { throw 'The narrow catalog still contains the manual form' }
    $searchTop = (Find-Control $filter $editRole).Current.BoundingRectangle.Top
    Set-Field $filter 'no-such-endpoint'
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '没有匹配的连接')) } 'visible empty result'
    if ([Math]::Abs((Find-Control $filter $editRole).Current.BoundingRectangle.Top - $searchTop) -gt 1) {
        throw 'Filtering moved the search input'
    }
    [TerminalWindowInput]::Enter($handle)
    Wait-Focused $filter
    [TerminalWindowInput]::Chord($handle, @(18,13))
    [TerminalWindowInput]::PressKeys($handle,27)
    $null = Wait-For { (Read-Field $filter) -eq '' -and (Find-Button 'reader@node-01.example.invalid') } 'Escape clearing the filter'
    if (Find-Tab 'SFTP 连接') { throw 'Alt+Enter opened SFTP with no matching account' }
    Set-Field $filter 'OPS 48'
    Wait-EnterTarget 'SSH' $last
    [TerminalWindowInput]::Enter($handle)
    Wait-Focused '密码'
    if (!$window.FindFirst($tree::Descendants, (Named $last))) { throw 'Filtered Enter opened another host' }
    Click-VisibleButton '返回'
    Wait-Focused $last
    Click-VisibleButton "编辑 $last"
    $null = Wait-For { Find-Button '保存更改' } 'editing the filtered connection'
    Set-Field '主机' 'renamed.example.invalid'
    $longName = '上海 · ' + ('数据库归档-' * 8) + '09'
    Set-Field '连接名称' $longName
    Click-VisibleButton '保存更改'
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '没有匹配的连接')) } 'edited row leaving the filter'
    Wait-Focused $filter
    Select-TabItem '新建 SSH'
    Wait-Draft
    Select-TabItem '已保存的连接'
    Wait-Focused $filter
    Set-Field $filter 'renamed'
    $account = 'ops@renamed.example.invalid:2222'
    $null = Wait-For { Find-Button "$longName · $account" } 'updated address available in the catalog'
    [TerminalWindowInput]::Enter($handle)
    Wait-SavedPrompt $account
    foreach ($label in @($longName, 'SSH', $account)) {
        Assert-VisibleControl (Find-Control $label ([System.Windows.Automation.ControlType]::Text))
    }
    Assert-VisibleControl (Find-Button '连接')
    [TerminalWindowInput]::PressKeys($handle,27)
    Wait-Focused "$longName · $account"
    Write-Output 'PASS narrow window, no-match Enter, persisted rename, full SSH identity, draft and filter focus'

    Select-TabItem '新建 SSH'
    Wait-Focused '主机'
    Set-Field '主机' ''
    Select-TabItem '私钥登录'
    $null = Wait-For { (Find-Button '浏览') -and (Read-Field '主机') -ceq '' } 'key login with no host'
    $trigger = Find-Button '终端选项'
    $trigger.SetFocus()
    Wait-Focused '终端选项'
    $toggle = [System.Windows.Automation.TogglePattern]::Pattern
    [TerminalWindowInput]::PressKeys($handle, 32)
    $null = Wait-For { $trigger.GetCurrentPattern($toggle).Current.ToggleState -eq 'On' } 'terminal options opening'
    [TerminalWindowInput]::PressKeys($handle, 9)
    Wait-Focused '请求 UTF-8 字符环境'
    [TerminalWindowInput]::PressKeys($handle, 32)
    $null = Wait-For {
        $item = Find-Control '请求 UTF-8 字符环境' ([System.Windows.Automation.ControlType]::CheckBox)
        $item -and $item.GetCurrentPattern($toggle).Current.ToggleState -eq 'On'
    } 'Tab and Space toggled the first option during expansion'
    Click-VisibleButton '连接'
    $message = Wait-For { $window.FindFirst($tree::Descendants, (Named '请输入主机地址')) } 'missing host prompt'
    Assert-VisibleControl $message
    Assert-VisibleControl (Find-Control '主机' $editRole)
    Assert-VisibleControl (Find-Control '私钥口令（可选）' $editRole)
    Assert-VisibleControl (Find-Button '浏览')
    Assert-VisibleControl (Find-Button '连接')
    $columnWidth = [int](790 * [TerminalWindowInput]::GetDpiForWindow($handle) / 96)
    [TerminalWindowInput]::Resize($handle, $columnWidth, 420)
    $null = Wait-For { Find-Control $filter $editRole } 'sidebar beside the expanded key form'
    Assert-VisibleControl (Find-Control '私钥口令（可选）' $editRole)
    Assert-VisibleControl (Find-Button '连接')
    Assert-VisibleControl ($window.FindFirst($tree::Descendants, (Named '请输入主机地址')))
    Set-Field '主机' '127.0.0.1'
    $null = Wait-For { !$window.FindFirst($tree::Descendants, (Named '请输入主机地址')) } 'error clearing on edit'
    Write-Output 'PASS key login, expanded options and error recovery fit the minimum window'

    $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    $listener.Start()
    try {
        [TerminalWindowInput]::Resize($handle, $wide.Width, $wide.Height)
        $null = Wait-For { Find-Control $filter $editRole } 'list next to manual login'
        Set-Field '端口' "$($listener.LocalEndpoint.Port)"
        (Find-Control $filter $editRole).SetFocus()
        Wait-Focused $filter
        Click-VisibleButton '连接'
        $null = Wait-For { $listener.Pending() } 'manual login from the wide view'
        [TerminalWindowInput]::Resize($handle, 455, 420)
        $null = Wait-For {
            $switch = Find-Tab '新建 SFTP'
            $switch -and !$switch.Current.IsEnabled -and (Find-Tab '新建 SSH') -and !(Find-Control $filter $editRole)
        } 'disabled SFTP switch during a narrow SSH handshake'
        Click-VisibleButton '取消'
        Wait-Focused '主机'
        if ((Read-Field '主机') -ne '127.0.0.1') { throw 'Lost the host on cancel' }
        Write-Output 'PASS manual login stays cancellable when resizing after filtering'
    } finally { $listener.Stop() }
} finally {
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
