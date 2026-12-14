#Requires -Version 5.1
function Wait-EnterTarget([string]$Protocol, [string]$Account) {
    $target = "Enter · $Protocol · $Account"
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named $target)) } $target
}

function Test-HostPicker([string]$Top, [string]$Target) {
    $picker = '搜索已保存主机'
    # Keep identical SFTP buttons in the underlying sidebar out of the results.
    Set-Field $filter 'unmatched'
    $null = Wait-For { !(Find-Button $Top) } 'independent sidebar filter'
    Click-VisibleButton '切换标签页'
    $null = Wait-TabSwitcher
    Click-VisibleButton '主机'
    Wait-Focused $picker
    $link = "SFTP · $Top"
    $null = Wait-For { Find-Button $link } 'first host in the picker'
    Scroll-PastRow $link
    [TerminalWindowInput]::Enter($handle)
    $null = Wait-For { Find-Button $link } 'revealed the offscreen target without opening it'
    [TerminalWindowInput]::TypeAndConfirm($handle,'no-such-host')
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '没有匹配的主机')) } 'empty host results'
    [TerminalWindowInput]::PressKeys($handle,27)
    $null = Wait-For { Find-Button $link } 'clearing the empty search'
    [TerminalWindowInput]::PressKeys($handle,27)
    Wait-Focused $filter
    Wait-Draft

    [TerminalWindowInput]::Chord($handle,@(17,16,72))
    Wait-Focused $picker
    [TerminalWindowInput]::PressKeys($handle,38)
    Click-VisibleButton "SFTP · $Target"
    Wait-Tab 'SFTP 连接'
    Wait-SavedPrompt $Target
    Invoke-Button '关闭标签页'
    Wait-Draft
    Wait-Focused $filter
    if ((Read-Field $filter) -ne 'unmatched') { throw 'Picker replaced the sidebar search' }
    [TerminalWindowInput]::PressKeys($handle,27)
    $null = Wait-For { Find-Button $Top } 'original sidebar after clearing its filter'
    Write-Output 'PASS mouse picker, offscreen and missing hosts, Escape, wrap to last SFTP target, draft and focus'
}

function Open-HostMenu([string]$Title, [string]$Choice) {
    $target = Wait-For { Find-Button $Title } "context target $Title"
    Invoke-ControlRightClick $target
    $role = [System.Windows.Automation.ControlType]::MenuItem
    Click-VisibleControl (Wait-For { Find-Control $Choice $role } "context action $Choice")
}

function Select-HostScope([string]$Name) {
    Click-VisibleButton '主机范围'
    Click-VisibleControl (Wait-For { Find-Control $Name ([System.Windows.Automation.ControlType]::MenuItem) } "scope $Name")
}

function Test-PinnedHost([string]$Source, [string]$Peer) {
    Open-LoginWindow
    Open-HostMenu $Source '置顶'
    $null = Wait-For {
        (Find-Button $Source).Current.BoundingRectangle.Top -lt (Find-Button $Peer).Current.BoundingRectangle.Top
    } 'pin reordered the group before filtering'
    Select-HostScope '置顶主机'
    $null = Wait-For { (Find-Button $Source) -and !(Find-Button $Peer) } 'only the pinned login'
    Close-LoginWindow
    Open-LoginWindow
    $null = Wait-For {
        $pinned = Find-Button $Source
        $otherRow = Find-Button $Peer
        $pinned -and $otherRow -and $pinned.Current.BoundingRectangle.Top -lt $otherRow.Current.BoundingRectangle.Top
    } 'restart showed all hosts with the pinned account first in its group'
    Set-Field $filter '#归档'
    $null = Wait-For { (Find-Button $Peer) -and !(Find-Button $Source) } 'tag on the unpinned login'
    Select-HostScope '置顶主机'
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '没有匹配的连接')) } 'pin scope retained the tag filter'
    Set-Field $filter '#CI'
    $blocked = [IO.File]::Open((Join-Path $stage 'host-access.json'), 'Open', 'Read', 'ReadWrite')
    try {
        Open-HostMenu $Source '取消置顶'
        $null = Wait-For { (Find-Button '重新读取') -and (Find-Button $Source).Current.IsEnabled } 'failed unpin left host usable'
    } finally {
        $blocked.Dispose()
    }
    Open-HostMenu $Source '取消置顶'
    $null = Wait-For { !(Find-Button '重新读取') -and $window.FindFirst($tree::Descendants, (Named '没有匹配的连接')) } 'unpin retry cleared the error and removed the matching row'
    $null = Wait-For { (Find-Control $filter $edit).Current.HasKeyboardFocus } 'filter focused when the last pinned row vanished'
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '暂无置顶主机')) } 'empty pin scope kept after clearing search'
    Close-LoginWindow
    Write-Output 'PASS pinned host sorted first after restart, scope intersected tags, unpin kept the empty scope'
}

function Test-RejectedHost {
    Fill-Login $fixture.password_user
    Enter-Secret 'invalid-test-credential'
    Invoke-Button '连接'
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '身份验证失败，请检查用户名和凭据')) } 'rejected test password'
    Select-HostScope '最近使用'
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '暂无最近使用的主机')) } 'manual logins before saving and failed logins excluded'
    Select-HostScope '全部主机'
}

function Test-FilteredHostEditor {
    $query = "stage $passwordAccount 华东 #nightly #灰度"
    $edit = [System.Windows.Automation.ControlType]::Edit
    (Find-Control '筛选主机' $edit).SetFocus()
    Set-Field '筛选主机' $query
    $null = Wait-For { (Find-Button $passwordTitle) -and !(Find-Button $keyTitle) } 'host dock filtered by name, account, group and tags'
    Wait-EnterTarget 'SSH' $passwordTitle
    Open-HostMenu $passwordTitle '编辑连接'
    Wait-Tab '新建连接'
    $value = [System.Windows.Automation.ValuePattern]::ValueProperty
    $null = Wait-For {
        $user = Find-Control '用户名' $edit
        (Find-Button '保存更改') -and $user -and $user.GetCurrentPropertyValue($value) -ceq $fixture.password_user
    } 'editor loaded the filtered password account'
    Invoke-Button '关闭标签页'
    Wait-Tab $keyTitle
    $null = Wait-For {
        $search = Find-Control '筛选主机' $edit
        $search -and $search.GetCurrentPropertyValue($value) -ceq $query -and !(Find-Button $keyTitle)
    } 'closing the editor restored the SSH host dock and its exact filter'
}

function Test-RecentSsh {
    Select-HostScope '最近使用'
    Set-Field '筛选主机' ''
    $null = Wait-For {
        $latest = Find-Button $passwordTitle
        $previous = Find-Button $keyTitle
        $latest -and $previous -and $latest.Current.BoundingRectangle.Top -lt $previous.Current.BoundingRectangle.Top
    } 'latest SSH login first across collapsed groups'
    Select-HostScope '清空最近使用'
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '暂无最近使用的主机')) } 'history cleared in the open dock'
    Select-HostScope '全部主机'
    Set-Field '筛选主机' '#nightly'
    $null = Wait-For { Find-Button $passwordTitle } 'saved host still accessible after clearing history'
}

function Test-RecentSftp {
    Set-Field '筛选主机' ''
    Select-HostScope '最近使用'
    $null = Wait-For { (Find-Button $passwordTitle) -and !(Find-Button $keyTitle) } 'SFTP repopulated history with just the password account'
    Select-HostScope '全部主机'
    Write-Output 'PASS recent hosts excluded failed and unsaved logins, followed SSH and SFTP, clearing kept the saved accounts'
}
