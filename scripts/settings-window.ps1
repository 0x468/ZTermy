#Requires -Version 5.1
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Executable)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')
. (Join-Path $PSScriptRoot 'terminal-input.ps1')
. (Join-Path $PSScriptRoot 'split-input.ps1')

$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Executable).ProviderPath)
$start.UseShellExecute = $false
$start.EnvironmentVariables['ZTERMY_TEST_ISOLATED_SHELLS'] = '1'
$stage = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ('ztermy-settings-' + [guid]::NewGuid().ToString('N')))).FullName
$start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $stage
try {
    $process = [Diagnostics.Process]::Start($start)
    $window = Wait-ForSshWindow
    $handle = [IntPtr]$window.Current.NativeWindowHandle
    Select-Shell 'PowerShell'
    $null = Wait-Text '>\s*$'
    # Leave just the shell so its exit must create a fresh home page.
    Select-TabItem '新建连接'
    Wait-Tab '新建连接'
    Invoke-Button '关闭标签页'
    Wait-Tab 'PowerShell'
    Focus-Terminal
    Send-Line '"ORIGINAL-$PID"'
    $original = (Wait-Text '(?m)^ORIGINAL-(\d+)\s*$').Groups[1].Value
    [TerminalWindowInput]::Text($handle, '"SURVIVED-')
    $null = Wait-Text 'SURVIVED-\s*$'
    [TerminalWindowInput]::Chord($handle, @(17,188))
    Click-VisibleButton '关闭窗格'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal

    [TerminalWindowInput]::Chord($handle, @(18,16,187))
    $null = Wait-For {
        $panes = Get-SplitPanes
        $panes -and $panes[1].Current.HasKeyboardFocus -and
            $panes[1].GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty) -match '>\s*$'
    } 'second PowerShell ready on the right'
    Send-Line 'exit'
    $null = Wait-For { $window.FindAll($tree::Descendants, $documents).Count -eq 1 } 'only the exited split closed'
    Focus-Terminal
    Send-Line '$PID"'
    $null = Wait-Text "(?m)^SURVIVED-$original\s*$"
    Send-Line 'exit'
    Wait-Tab '新建连接'
    $null = Wait-For { (Find-Button '连接') -and !(Find-Tab 'PowerShell') } 'home after the last shell exited'
    'PASS Ctrl+, and Escape preserved the original PowerShell draft, closing only the exited pane and returning home after the last exit'

    Select-Shell '命令提示符'
    $null = Wait-Text '>\s*$'
    Click-VisibleButton '设置'
    Click-VisibleButton '保留窗格'
    $toggle = [System.Windows.Automation.PropertyCondition]::new($element::IsTogglePatternAvailableProperty, $true)
    $keep = [System.Windows.Automation.AndCondition]::new((Named '保留终端内容'), $toggle)
    $outputSwitch = Wait-For {
        $item = $window.FindFirst($tree::Descendants, $keep)
        if ($item -and $item.Current.IsEnabled) { $item }
    } 'enabled output retention switch'
    Click-VisibleControl $outputSwitch
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    Send-Line 'echo REMOVE-%PROCESSOR_ARCHITECTURE%'
    $null = Wait-Text '(?m)^REMOVE-AMD64\s*$'
    Send-Line 'exit /b 17'
    Wait-Tab '命令提示符 · Shell 已退出 · 17'
    $null = Wait-For { (Find-Button '重新打开') -and (Read-Terminal) -notmatch '\S' } 'exited CMD with a blank screen'
    Click-VisibleButton '重新打开'
    Wait-Tab '命令提示符'
    Focus-Terminal
    $null = Wait-Text '>\s*$'
    Send-Line 'echo REOPENED-%PROCESSOR_ARCHITECTURE%'
    $null = Wait-Text '(?m)^REOPENED-AMD64\s*$'
    if ((Read-Terminal) -match 'REMOVE-AMD64') { throw 'Reopening restored discarded text' }
    $process.Refresh()
    if (!$process.CloseMainWindow() -or !$process.WaitForExit(5000) -or $process.ExitCode -ne 0) {
        throw 'Settings test window did not close normally'
    }
    'PASS title bar settings kept a cleared CMD pane and reopened an interactive shell'
} finally {
    if ($process) {
        if (!$process.HasExited) { $process.Kill(); $process.WaitForExit() }
        $process.Dispose()
    }
    [IO.File]::Delete((Join-Path $stage 'settings.json'))
    [IO.Directory]::Delete($stage)
}
