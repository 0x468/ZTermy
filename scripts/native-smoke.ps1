#Requires -Version 5.1
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$PackageVersion
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$tree = [System.Windows.Automation.TreeScope]
$element = [System.Windows.Automation.AutomationElement]

function Named([string]$Name) {
    [System.Windows.Automation.PropertyCondition]::new($element::NameProperty, $Name)
}

function Wait-For([scriptblock]$Read, [string]$Description) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        if ($process.HasExited) { throw "Application exited before $Description (code $($process.ExitCode))" }
        $result = & $Read
        if ($result) { return $result }
        Start-Sleep -Milliseconds 40
    } while ($timer.Elapsed.TotalSeconds -lt 12)
    $process.Refresh()
    throw "Timed out waiting for $Description (window '$($process.MainWindowTitle)', handle $($process.MainWindowHandle))"
}

function Find-Button([string]$Name) {
    $role = [System.Windows.Automation.PropertyCondition]::new(
        $element::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
    $condition = [System.Windows.Automation.AndCondition]::new((Named $Name), $role)
    $window.FindFirst($tree::Descendants, $condition)
}

function Invoke-Button([string]$Name) {
    $button = Wait-For {
        $candidate = Find-Button $Name
        if ($candidate -and $candidate.Current.IsEnabled -and -not $candidate.Current.IsOffscreen) { $candidate }
    } "$Name (visible and enabled)"
    $button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
}

$stage = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString('N')))).FullName
$testExe = Join-Path $stage 'ztermy.exe'
try {
    Copy-Item -LiteralPath $Executable -Destination $testExe
    foreach ($mode in 'dialog', 'system-close') {
        $start = [Diagnostics.ProcessStartInfo]::new($testExe)
        $start.UseShellExecute = $false
        $start.WorkingDirectory = $stage
        $start.CreateNoWindow = $true
        $process = [Diagnostics.Process]::Start($start)
        try {
            $owner = [System.Windows.Automation.PropertyCondition]::new($element::ProcessIdProperty, [int]$process.Id)
            $match = [System.Windows.Automation.AndCondition]::new($owner, (Named 'ztermy'))
            $window = Wait-For { $element::RootElement.FindFirst($tree::Children, $match) } 'application window'
            $null = Wait-For { $window.FindFirst($tree::Descendants, (Named "版本 $PackageVersion")) } 'version label'
            if ($mode -eq 'dialog') {
                foreach ($attempt in 1..2) {
                    Invoke-Button '构建信息'
                    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '界面框架  GPUI + GPUI Kit')) } 'framework detail'
                    Invoke-Button '返回'
                    $null = Wait-For { -not (Find-Button '返回') } 'dialog dismissal'
                }
                Invoke-Button '关闭窗口'
            } else {
                $process.Refresh()
                if (-not $process.CloseMainWindow()) { throw 'Windows rejected the close request' }
            }
            if (-not $process.WaitForExit(5000)) { throw "Application did not exit after $mode" }
            if ($process.ExitCode -ne 0) { throw "Application exited with code $($process.ExitCode)" }
            Write-Output "PASS $mode (exit 0)"
        } finally {
            if (-not $process.HasExited) { $process.Kill(); $process.WaitForExit() }
            $process.Dispose()
        }
    }
} finally {
    if (Test-Path -LiteralPath $testExe) { Remove-Item -LiteralPath $testExe }
    [IO.Directory]::Delete($stage)
}
