#Requires -Version 7.0
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$PreviousPackage,
    [Parameter(Mandatory)][string]$CandidatePackage,
    [switch]$Appearance,
    [string]$NvdaLauncher
)
$ErrorActionPreference = 'Stop'
$root = (Get-Item -LiteralPath $PSScriptRoot).Parent.FullName
$run = [IO.Path]::GetFullPath((Join-Path $root ("target/verification/installer/" + [guid]::NewGuid())))
$inputs = [IO.Directory]::CreateDirectory((Join-Path $run 'inputs')).FullName
$results = [IO.Directory]::CreateDirectory((Join-Path $run 'results')).FullName
Copy-Item -LiteralPath $PreviousPackage -Destination (Join-Path $inputs 'previous.msi')
Copy-Item -LiteralPath $CandidatePackage -Destination (Join-Path $inputs 'candidate.msi')
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'installer/guest.ps1'), (Join-Path $PSScriptRoot 'ui-automation.ps1'), (Join-Path $PSScriptRoot 'terminal-input.ps1') -Destination $inputs
if ($Appearance -or $NvdaLauncher) {
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'terminal-find.ps1') -Destination $inputs
}
if ($Appearance) { Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'installer/appearance.ps1') -Destination $inputs }
if ($NvdaLauncher) {
    $signature = Get-AuthenticodeSignature -LiteralPath $NvdaLauncher
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.GetNameInfo('SimpleName', $false) -ne 'NV Access Limited') {
        throw 'Expected an NVDA launcher signed by NV Access Limited.'
    }
    Copy-Item -LiteralPath $NvdaLauncher -Destination (Join-Path $inputs 'nvda-launcher.exe')
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'installer/reader.ps1') -Destination $inputs
}
$damaged = Join-Path $inputs 'damaged.msi'
Copy-Item -LiteralPath $CandidatePackage -Destination $damaged
$badCab = Join-Path $run 'incomplete.cab'
[IO.File]::WriteAllBytes($badCab, [Text.Encoding]::ASCII.GetBytes('incomplete cabinet'))
$installer = New-Object -ComObject WindowsInstaller.Installer
$database = $installer.OpenDatabase($damaged, 1)
$view = $database.OpenView("UPDATE _Streams SET Data = ? WHERE Name = 'ztermy.cab'")
$record = $installer.CreateRecord(1)
$null = $record.SetStream(1, $badCab)
$null = $view.Execute($record)
$null = $view.Close()
$null = $database.Commit()
foreach ($handle in $record, $view, $database) {
    $null = [Runtime.InteropServices.Marshal]::FinalReleaseComObject($handle)
}
$inXml = [Security.SecurityElement]::Escape($inputs)
$outXml = [Security.SecurityElement]::Escape($results)
$configuration = @"
<Configuration>
  <Networking>Disable</Networking>
  <ClipboardRedirection>Disable</ClipboardRedirection>
  <MappedFolders>
    <MappedFolder><HostFolder>$inXml</HostFolder><SandboxFolder>C:\ztermy-input</SandboxFolder><ReadOnly>true</ReadOnly></MappedFolder>
    <MappedFolder><HostFolder>$outXml</HostFolder><SandboxFolder>C:\ztermy-result</SandboxFolder><ReadOnly>false</ReadOnly></MappedFolder>
  </MappedFolders>
  <LogonCommand><Command>powershell.exe -NoProfile -MTA -WindowStyle Hidden -ExecutionPolicy Bypass -File C:\ztermy-input\guest.ps1</Command></LogonCommand>
</Configuration>
"@
$instance = $null
try {
    $instance = & wsb start --config $configuration --raw | ConvertFrom-Json
    if ($LASTEXITCODE -or !$instance.Id) { throw 'Windows Sandbox could not start.' }
    & wsb connect --id $instance.Id
    if ($LASTEXITCODE) { throw 'Could not connect to the verification desktop.' }
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $completed = 0
    $report = Join-Path $results 'result.json'
    while (!(Test-Path -LiteralPath $report)) {
        $logs = [IO.Directory]::GetFiles($results, '*.log').Length
        if ($logs -gt $completed) { $completed = $logs; $timer.Restart() }
        if ($timer.Elapsed.TotalMinutes -ge 5) { throw "Installer verification stopped making progress. Logs: $results" }
        Start-Sleep -Seconds 1
    }
    $json = Get-Content -LiteralPath $report -Raw
    $json
    $receipt = $json | ConvertFrom-Json
    if (!$receipt.passed) { throw "$($receipt.error). Logs: $results" }
    Write-Output "Verification logs: $results"
} finally {
    if ($instance.Id) {
        & wsb stop --id $instance.Id
        if ($LASTEXITCODE) { throw "Could not stop verification sandbox $($instance.Id)." }
    }
    $owned = Get-Item -LiteralPath $inputs
    if ($owned.Parent.FullName -eq $run -and $owned.Name -eq 'inputs') {
        Remove-Item -LiteralPath $owned.FullName -Recurse -Force
    }
    [IO.File]::Delete($badCab)
}
