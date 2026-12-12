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
