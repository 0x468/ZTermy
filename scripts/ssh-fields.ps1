#Requires -Version 5.1
function Get-LabFingerprints($Fixture, [string]$KnownHosts) {
    $lookup = if ([int]$Fixture.port -eq 22) { $Fixture.host } else { "[$($Fixture.host)]:$($Fixture.port)" }
    $records = @(& ssh-keygen.exe -F $lookup -f $KnownHosts | Where-Object { $_ -and -not $_.StartsWith('#') })
    if ($LASTEXITCODE -ne 0 -or $records.Count -eq 0) { throw 'No recorded key for this endpoint' }
    $fingerprints = @($records | ssh-keygen.exe -lf - -E sha256 | ForEach-Object { ($_ -split '\s+')[1] })
    if ($LASTEXITCODE -ne 0 -or $fingerprints.Count -eq 0) { throw 'Independent host keys required' }
    $fingerprints
}

function Find-Control([string]$Name, [System.Windows.Automation.ControlType]$Type) {
    $role = [System.Windows.Automation.PropertyCondition]::new($element::ControlTypeProperty, $Type)
    $window.FindFirst($tree::Descendants, [System.Windows.Automation.AndCondition]::new((Named $Name), $role))
}

function Set-Field([string]$Name, [string]$Value) {
    $field = Wait-For { Find-Control $Name ([System.Windows.Automation.ControlType]::Edit) } "input $Name"
    $pattern = $null
    if (-not $field.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pattern)) {
        throw "Input '$Name' does not expose UI Automation ValuePattern"
    }
    $pattern.SetValue($Value)
}

function Focus-Terminal {
    $null = Wait-For {
        $terminal = $window.FindFirst($tree::Descendants,(Named '终端'))
        $terminal -and $terminal.Current.HasKeyboardFocus
    } 'terminal ready for keyboard input'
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
