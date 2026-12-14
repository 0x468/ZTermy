#Requires -Version 5.1

function Open-QuickHosts {
    [TerminalWindowInput]::Chord($handle, @(17,16,72))
    $null = Wait-For {
        (Find-Control '搜索已保存主机' ([System.Windows.Automation.ControlType]::Edit)).Current.HasKeyboardFocus
    } 'focused host picker'
}

function Test-QuickOpen([string]$OriginalShell) {
    [TerminalWindowInput]::Text($handle, 'echo QUICK-RETURN-')
    $null = Wait-Text 'echo QUICK-RETURN-\s*$'

    Open-QuickHosts
    $query = 'Stage #nightly'
    [TerminalWindowInput]::Text($handle, $query)
    $null = Wait-For { (Read-Field '搜索已保存主机') -ceq $query } 'host name and tag entered'
    [TerminalWindowInput]::Chord($handle, @(17,16,80))
    $null = Wait-TabSwitcher
    $null = Wait-For { (Read-Field '切换标签页') -ceq $query } 'host query carried into tab search'
    Open-QuickHosts
    $null = Wait-For { (Read-Field '搜索已保存主机') -ceq $query } 'host query restored'
    [TerminalWindowInput]::Chord($handle, @(18,13))
    Wait-SftpWorkspace $passwordName
    Invoke-Button '关闭标签页'
    Wait-Tab $keyTitle
    Focus-Terminal
    Send-Line '$$'
    $null = Wait-Text "(?m)^QUICK-RETURN-$OriginalShell\s*$"

    Open-QuickHosts
    [TerminalWindowInput]::TypeAndConfirm($handle, $keyTitle)
    Wait-Tab "$keyTitle · 2"
    Confirm-Account $fixture.key_user
    Invoke-Button '关闭标签页'
    Wait-Tab $keyTitle
    Focus-Terminal
    Write-Output 'PASS host and tab query handoff, standalone SFTP, original SSH draft and shell, Enter opened a new SSH tab'
}
