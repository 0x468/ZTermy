#Requires -Version 5.1
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Lab
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')
$fixture = Get-Content -LiteralPath (Join-Path $Lab 'settings.json') -Raw | ConvertFrom-Json
$knownHosts = (Resolve-Path (Join-Path $Lab 'known_hosts')).Path
$lookup = if ([int]$fixture.port -eq 22) { $fixture.host } else { "[$($fixture.host)]:$($fixture.port)" }
$records = @(& ssh-keygen.exe -F $lookup -f $knownHosts | Where-Object { $_ -and -not $_.StartsWith('#') })
if ($LASTEXITCODE -ne 0 -or $records.Count -eq 0) { throw 'No recorded key for this endpoint' }
$fingerprints = @($records | ssh-keygen.exe -lf - -E sha256 | ForEach-Object { ($_ -split '\s+')[1] })
if ($LASTEXITCODE -ne 0 -or $fingerprints.Count -eq 0) { throw 'Independent host keys required' }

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

$stage = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ('ztermy-ssh-' + [guid]::NewGuid().ToString('N')))).FullName
try {
    $start = [Diagnostics.ProcessStartInfo]::new($Executable)
    $start.UseShellExecute = $false
    $start.WorkingDirectory = $stage
    $start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $stage
    $process = [Diagnostics.Process]::Start($start)
    try {
        $window = Wait-ForSshWindow
        Set-Field '主机' $fixture.host
        Set-Field '端口' ([string]$fixture.port)
        Set-Field '用户名' $fixture.key_user
        $tab = Wait-For { Find-Control '私钥登录' ([System.Windows.Automation.ControlType]::TabItem) } 'key authentication tab'
        $tab.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).Select()
        Set-Field '私钥文件' $fixture.private_key
        Invoke-Button '连接'
        $null = Wait-For { Find-Button '信任并连接' } 'host identity prompt'
        $verified = $fingerprints | Where-Object { $window.FindFirst($tree::Descendants, (Named $_)) }
        if (-not $verified) { throw 'Host fingerprint mismatch' }
        Invoke-Button '信任并连接'
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '终端')) } 'terminal surface'
        Invoke-Button '远端文件'
        $null = Wait-For { $upload = Find-Button '上传'; if ($upload -and $upload.Current.IsEnabled) { $upload } } 'SFTP directory'
        Invoke-Button '关闭标签页'
        if (-not $process.WaitForExit(5000) -or $process.ExitCode -ne 0) { throw 'Window did not exit normally' }
        Write-Output "PASS native SSH terminal and SFTP directory (private key)"
    } finally {
        if (-not $process.HasExited) { $process.Kill(); $process.WaitForExit() }
        $process.Dispose()
    }
} finally {
    $pins = Join-Path $stage 'hosts'
    if ([IO.Directory]::Exists($pins)) {
        [IO.Directory]::EnumerateFiles($pins) | ForEach-Object { [IO.File]::Delete($_) }
        [IO.Directory]::Delete($pins)
    }
    [IO.Directory]::Delete($stage)
}
