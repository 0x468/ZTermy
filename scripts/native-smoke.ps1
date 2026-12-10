#Requires -Version 5.1
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [switch]$Measure
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')

$stage = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString('N')))).FullName
$testExe = Join-Path $stage 'ztermy.exe'
try {
    Copy-Item -LiteralPath $Executable -Destination $testExe
    $modes = if ($Measure) { @('sample') * 5 } else { 'workspace', 'system-close' }
    foreach ($mode in $modes) {
        $start = [Diagnostics.ProcessStartInfo]::new($testExe)
        $start.UseShellExecute = $false
        $start.WorkingDirectory = $stage
        $start.CreateNoWindow = $true
        $launch = [Diagnostics.Stopwatch]::StartNew()
        $process = [Diagnostics.Process]::Start($start)
        try {
            $window = Wait-ForSshWindow
            if ($Measure) {
                $readyMs = $launch.Elapsed.TotalMilliseconds
                Start-Sleep -Milliseconds 900
                $process.Refresh()
                $initialCpu = $process.TotalProcessorTime
                $idle = [Diagnostics.Stopwatch]::StartNew()
                Start-Sleep -Milliseconds 3000
                $process.Refresh()
                [pscustomobject]@{
                    ready_ms = [math]::Round($readyMs, 1)
                    private_mib = [math]::Round($process.PrivateMemorySize64 / 1MB, 1)
                    working_set_mib = [math]::Round($process.WorkingSet64 / 1MB, 1)
                    idle_cpu_one_core_pct = [math]::Round(100 * ($process.TotalProcessorTime - $initialCpu).TotalSeconds / $idle.Elapsed.TotalSeconds, 2)
                } | ConvertTo-Json -Compress
            }
            if ($mode -eq 'workspace') {
                Invoke-Button '连接'
                $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '请输入主机地址')) } 'validation message'
                Invoke-Button '新建标签页'
                $null = Wait-For { -not $window.FindFirst($tree::Descendants, (Named '请输入主机地址')) } 'new tab'
                Invoke-Button '关闭标签页'
                $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '请输入主机地址')) } 'original tab'
                Invoke-Button '关闭标签页'
            } else {
                $process.Refresh()
                if (-not $process.CloseMainWindow()) { throw 'Windows rejected the close request' }
            }
            if (-not $process.WaitForExit(5000)) { throw "Application did not exit after $mode" }
            if ($process.ExitCode -ne 0) { throw "Application exited with code $($process.ExitCode)" }
            if (-not $Measure) { Write-Output "PASS $mode (exit 0)" }
        } finally {
            if (-not $process.HasExited) { $process.Kill(); $process.WaitForExit() }
            $process.Dispose()
        }
    }
} finally {
    if (Test-Path -LiteralPath $testExe) { Remove-Item -LiteralPath $testExe }
    [IO.Directory]::Delete($stage)
}
