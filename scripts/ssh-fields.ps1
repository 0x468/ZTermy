#Requires -Version 5.1
function Get-LabFingerprints($Fixture, [string]$KnownHosts) {
    $lookup = if ([int]$Fixture.port -eq 22) { $Fixture.host } else { "[$($Fixture.host)]:$($Fixture.port)" }
    $records = @(& ssh-keygen.exe -F $lookup -f $KnownHosts | Where-Object { $_ -and -not $_.StartsWith('#') })
    if ($LASTEXITCODE -ne 0 -or $records.Count -eq 0) { throw 'No recorded key for this endpoint' }
    $fingerprints = @($records | ssh-keygen.exe -lf - -E sha256 | ForEach-Object { ($_ -split '\s+')[1] })
    if ($LASTEXITCODE -ne 0 -or $fingerprints.Count -eq 0) { throw 'Independent host keys required' }
    $fingerprints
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

function Wait-SessionStatus([string]$Title, [string]$Status = '已连接') {
    $caption = "$Status · $Title"
    $item = Wait-For { Find-Control $caption ([System.Windows.Automation.ControlType]::StatusBar) } "SSH status '$caption'"
    Assert-VisibleControl $item
}

function Enter-Secret([string]$Text, [string]$Name = '密码') {
    $field = Wait-For { Find-Control $Name ([System.Windows.Automation.ControlType]::Edit) } 'masked input'
    $field.SetFocus()
    $null = Wait-For {
        $focused = $element::FocusedElement
        $focused.Current.ProcessId -eq $process.Id -and $focused.Current.IsPassword -and $focused.Current.Name -eq $Name
    } 'focused masked input in the test instance'
    [TerminalWindowInput]::Text($handle, $Text)
}

function Open-PasswordTab {
    Invoke-Button '新建标签页'
    Set-Field '主机' '127.0.0.1'
    Set-Field '端口' ([string]$port)
    Set-Field '用户名' $fixture.password_user
    Enter-Secret ($credential.GetNetworkCredential().Password)
    [TerminalWindowInput]::Enter($handle)
}

function Close-PendingShell([string]$Title, $Link) {
    [TerminalWindowInput]::Chord($handle, @(17,16,68))
    Wait-Tab "$Title · 2"
    $null = Wait-For { $Link.HoldingReply } 'pending SSH terminal reply'
    Wait-SessionStatus $Title '正在打开终端…'
    Invoke-Button '关闭标签页'
    Wait-Tab $Title
    Wait-SessionStatus $Title
}

function Test-CancelOpeningShell([string]$Title, $Link) {
    Wait-SessionStatus $Title
    Focus-Terminal
    Send-Line "printf 'READY-%s\n' 33"
    $null = Wait-Text '(?m)^READY-33\s*$'

    # Let OPEN through, then OPEN and PTY, before holding the next reply.
    foreach ($pass in 1, 2) {
        $Link.HoldReplies($pass)
        try { Close-PendingShell $Title $Link } finally { $Link.ResumeReplies() }
        Focus-Terminal
        Send-Line "printf 'ACTIVE-%s\n' $pass"
        $null = Wait-Text "(?m)^ACTIVE-$pass\s*$"
    }

    $Link.HoldReplies()
    try {
        Close-PendingShell $Title $Link
        Invoke-Button '关闭标签页'
        $null = Wait-For { $Link.Completion.IsCompleted } 'last tab released SSH before OPEN confirmation' 3
    } finally { $Link.ResumeReplies() }
    Write-Output 'PASS cancelled SSH terminal during OPEN, PTY and shell startup, original Shell usable and last tab released the connection'
}

function Test-RevokedPasswordRetry {
    $original = [IO.File]::ReadAllText($catalog)
    $directory = $original | ConvertFrom-Json
    $record = $directory.connections | Where-Object { $_.endpoint.user -eq $fixture.password_user }
    $record.PSObject.Properties.Remove('protected')
    [IO.File]::WriteAllText($catalog, ($directory | ConvertTo-Json -Depth 6))
    Focus-Terminal
    Send-Line 'exit'
    Invoke-Button '重新连接'
    $null = Wait-For {
        $focused = $element::FocusedElement
        $focused.Current.ProcessId -eq $process.Id -and $focused.Current.IsPassword
    } 'expired password retry requested fresh credentials'
    Enter-Secret ($credential.GetNetworkCredential().Password)
    [TerminalWindowInput]::Enter($handle)
    Wait-SessionStatus $passwordAccount
    Confirm-Account $fixture.password_user
    $entries = ([IO.File]::ReadAllText($catalog) | ConvertFrom-Json).connections
    if (($entries | Where-Object { $_.endpoint.user -eq $fixture.password_user }).protected) {
        throw 'Retry silently restored a removed password'
    }
    [IO.File]::WriteAllText($catalog, $original)
    Write-Output 'PASS externally revoked password required fresh input, reconnected without saving it'
}

function Test-RemovedKeyRetry {
    Invoke-Button $keyTitle
    Confirm-Account $fixture.key_user
    Send-Line 'exit'
    $null = Wait-For { Find-Button '重新连接' } 'ended saved key session'
    Invoke-Button '新建标签页'
    Open-Editor $keyTitle
    Invoke-Button '移除连接'
    $null = Wait-For { !(Find-Button '保存更改') -and !(Find-Button $keyTitle) } 'last saved key removed'
    Invoke-Button '关闭标签页'
    Invoke-Button '重新连接'
    $null = Wait-For { Find-Control '私钥文件' ([System.Windows.Automation.ControlType]::Edit) } 'review revoked key before reconnect'
    Write-Output 'PASS removing an imported key opened connection settings on retry'
}
