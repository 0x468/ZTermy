#Requires -Version 5.1
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')
. (Join-Path $PSScriptRoot 'terminal-input.ps1')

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

function Read-Field([string]$Name) {
    $field = Find-Control $Name $editRole
    $pattern = $null
    if ($field -and $field.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pattern)) {
        $pattern.Current.Value
    }
}

function Wait-Focused([string]$Name) {
    $focused = [System.Windows.Automation.PropertyCondition]::new($element::HasKeyboardFocusProperty, $true)
    $match = [System.Windows.Automation.AndCondition]::new((Named $Name), $focused)
    $null = Wait-For {
        $window.FindFirst($tree::Descendants, $match)
    } "keyboard focus on $Name"
}

function Wait-Draft {
    $null = Wait-For {
        (Find-Control '主机' $editRole) -and (Read-Field '主机') -eq 'unfinished.example.invalid' -and
            (Read-Field '端口') -eq '2209' -and (Read-Field '用户名') -eq 'draft-user'
    } 'the original manual draft'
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
    Set-Field '主机' 'unfinished.example.invalid'
    Set-Field '端口' '2209'
    Set-Field '用户名' 'draft-user'
    Wait-Draft
    (Find-Control '主机' $editRole).SetFocus()
    [TerminalWindowInput]::Chord($handle, [int[]](17,70))
    Wait-Focused $filter
    [TerminalWindowInput]::Text($handle, $query)
    $null = Wait-For { (Find-Button $first) -and (Find-Button $last) -and
        !(Find-Button 'reader@node-01.example.invalid') } 'two filtered identities including non-default port'

    [TerminalWindowInput]::Key($handle,40,1)
    Wait-Focused $first
    [TerminalWindowInput]::Key($handle,40,1)
    Wait-Focused $last
    [TerminalWindowInput]::Enter($handle)
    Wait-Focused '密码'
    if (!$window.FindFirst($tree::Descendants, (Named $last))) { throw 'Opened a different account' }
    [TerminalWindowInput]::PressKeys($handle,27)
    Wait-Focused $last
    Wait-Draft
    if ((Read-Field $filter) -cne $query) { throw 'Returning from credentials reset the filter' }

    Invoke-Button "编辑 $last"
    $null = Wait-For { Find-Button '保存更改' } 'editing the selected saved connection'
    Set-Field '主机' 'renamed.example.invalid'
    Invoke-Button '取消'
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

    [TerminalWindowInput]::Resize($handle,455,545)
    Select-TabItem '新建 SSH'
    Wait-Focused '主机'
    Wait-Draft
    if (Find-Control $filter $editRole) { throw 'The narrow form still contains the catalog' }
    [TerminalWindowInput]::Chord($handle, [int[]](17,70))
    Wait-Focused $filter
    if (Find-Control '主机' $editRole) { throw 'The narrow catalog still contains the manual form' }
    $searchTop = (Find-Control $filter $editRole).Current.BoundingRectangle.Top
    Set-Field $filter 'no-such-endpoint'
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '没有匹配的连接')) } 'visible empty result'
    if ([Math]::Abs((Find-Control $filter $editRole).Current.BoundingRectangle.Top - $searchTop) -gt 1) {
        throw 'Filtering moved the search input'
    }
    [TerminalWindowInput]::Enter($handle)
    Wait-Focused $filter
    [TerminalWindowInput]::PressKeys($handle,27)
    $null = Wait-For { (Read-Field $filter) -eq '' -and (Find-Button 'reader@node-01.example.invalid') } 'Escape clearing the filter'
    Set-Field $filter 'OPS 48'
    [TerminalWindowInput]::Enter($handle)
    Wait-Focused '密码'
    if (!$window.FindFirst($tree::Descendants, (Named $last))) { throw 'Filtered Enter opened another host' }
    Invoke-Button '返回'
    Wait-Focused $last
    Invoke-Button "编辑 $last"
    $null = Wait-For { Find-Button '保存更改' } 'editing the filtered connection'
    Set-Field '主机' 'renamed.example.invalid'
    Invoke-Button '保存更改'
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '没有匹配的连接')) } 'edited row leaving the filter'
    Wait-Focused $filter
    Select-TabItem '新建 SSH'
    Wait-Draft
    Select-TabItem '已保存的连接'
    Wait-Focused $filter
    Set-Field $filter 'renamed'
    $null = Wait-For {Find-Button 'ops@renamed.example.invalid:2222'} 'updated address available in the catalog'
    Write-Output 'PASS narrow window, no-match Enter, Escape, direct match, persisted rename, draft and filter focus'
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
