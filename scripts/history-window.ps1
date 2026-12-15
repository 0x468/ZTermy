#Requires -Version 5.1
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Executable)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')
. (Join-Path $PSScriptRoot 'terminal-input.ps1')
. (Join-Path $PSScriptRoot 'split-input.ps1')
. (Join-Path $PSScriptRoot 'session-tab-window.ps1')
. (Join-Path $PSScriptRoot 'workspace-window.ps1')

Add-Type -AssemblyName System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class HistoryFrame {
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr hwnd, int command);
    [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hwnd);
}
'@

function Wait-OfflineWindow([string]$Shell) {
    $owned = [System.Windows.Automation.PropertyCondition]::new($element::ProcessIdProperty, $process.Id)
    $button = Button-Condition "启动 $Shell"
    Wait-For {
        foreach ($root in $element::RootElement.FindAll($tree::Children, $owned)) {
            $item = $root.FindFirst($tree::Descendants, $button)
            if ($item -and !$item.Current.IsOffscreen) {
                if ($root.FindFirst($tree::Descendants, $documents)) { throw "Automatic restore launched $Shell" }
                return $root
            }
        }
    } "offline $Shell window"
}

function Invoke-HistorySession([scriptblock]$Exercise, [switch]$Prompt, [switch]$CloseSplit, [switch]$Interrupt, [switch]$TwoWindows) {
    $process = [Diagnostics.Process]::Start($start)
    try {
        if ($Prompt) {
            $window = Wait-For {
                $process.Refresh()
                if ($process.MainWindowHandle -eq [IntPtr]::Zero) { return }
                $candidate = $element::FromHandle($process.MainWindowHandle)
                if ($candidate.FindFirst($tree::Descendants, (Named '恢复上次工作区？'))) { $candidate }
            } 'workspace restore prompt'
        } elseif ($TwoWindows) {
            $cmd = Wait-OfflineWindow '命令提示符'
            $window = Wait-OfflineWindow 'PowerShell'
            if ($cmd.Current.NativeWindowHandle -eq $window.Current.NativeWindowHandle) { throw 'Restored two shells in one window' }
            Close-OriginalWorkspace ([IntPtr]$cmd.Current.NativeWindowHandle)
        } else {
            $window = Wait-ForSshWindow
        }
        $handle = [IntPtr]$window.Current.NativeWindowHandle
        & $Exercise

        if ($Interrupt) {
            $process.Kill()
            if (!$process.WaitForExit(5000)) { throw 'Interrupted test process did not exit' }
            return
        }
        $process.Refresh()
        if (!$process.CloseMainWindow()) { throw 'Windows rejected the workspace close request' }
        if ($CloseSplit) {
            Wait-WindowClosePrompt 2
            Invoke-Button '全部关闭'
        }
        if (!$process.WaitForExit(5000) -or $process.ExitCode -ne 0) { throw 'Workspace did not exit normally' }
    } finally {
        if (!$process.HasExited) { $process.Kill(); $process.WaitForExit() }
        $process.Dispose()
    }
}

function Wait-HomeFrame($Expected, [switch]$Maximized) {
    $null = Wait-For {
        if ([HistoryFrame]::IsZoomed($handle) -ne $Maximized.IsPresent) { return }
        $actual = $window.Current.BoundingRectangle
        foreach ($key in 'Left', 'Top', 'Width', 'Height') {
            if ([Math]::Abs($actual.$key - $Expected.$key) -gt 1) { return }
        }
        $true
    } "home window $Expected (maximized=$Maximized, initial bounds $($window.Current.BoundingRectangle))"
}

function Test-HomePlacement {
    # Use physical coordinates for both WinForms screen enumeration and SetWindowPos.
    $previous = [HistoryFrame]::SetThreadDpiAwarenessContext([IntPtr](-4))
    try {
        $target = [Windows.Forms.Screen]::AllScreens | Sort-Object Primary | Select-Object -First 1
        $area = $target.WorkingArea
        $normal = Invoke-HistorySession {
            [WorkspaceWindows]::Place($handle, $process.Id, $area.Left + 48, $area.Top + 36, 720, 512)
            $null = Wait-For {
                [Windows.Forms.Screen]::FromHandle($handle).DeviceName -eq $target.DeviceName
            } "home on $($target.DeviceName)"
            $window.Current.BoundingRectangle
        }
        if (!([IO.File]::ReadAllText($placement) | ConvertFrom-Json).display.uuid) {
            throw 'No monitor identity recorded for the home window'
        }
        $zoomed = Invoke-HistorySession {
            Wait-HomeFrame $normal
            if (![HistoryFrame]::ShowWindowAsync($handle, 3)) { throw 'Windows rejected SW_MAXIMIZE' }
            Wait-For {
                $rect = $window.Current.BoundingRectangle
                if ([HistoryFrame]::IsZoomed($handle) -and $rect.Width -gt $normal.Width) { $rect }
            } 'maximized home window'
        }
        Invoke-HistorySession {
            Wait-HomeFrame $zoomed -Maximized
            if (![HistoryFrame]::ShowWindowAsync($handle, 6)) { throw 'Windows rejected SW_MINIMIZE' }
            $null = Wait-For { [HistoryFrame]::IsIconic($handle) } 'minimized home window'
        }
        Invoke-HistorySession {
            Wait-HomeFrame $zoomed -Maximized
            if (![HistoryFrame]::ShowWindowAsync($handle, 9)) { throw 'Windows rejected SW_RESTORE' }
            Wait-HomeFrame $normal
        }
        "PASS home on $($target.DeviceName) (primary=$($target.Primary)) restored $normal and $zoomed even after minimizing without session history"
    } finally {
        $null = [HistoryFrame]::SetThreadDpiAwarenessContext($previous)
    }
}

$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Executable).ProviderPath)
$start.UseShellExecute = $false
$start.EnvironmentVariables['ZTERMY_TEST_ISOLATED_SHELLS'] = '1'
$stage = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ('ztermy-history-' + [guid]::NewGuid().ToString('N')))).FullName
$start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $stage
$settings = Join-Path $stage 'settings.json'
$snapshot = Join-Path $stage 'workspace.json'
$placement = Join-Path $stage 'window.json'
try {
    Invoke-HistorySession -CloseSplit {
        Click-VisibleButton '设置'
        Click-VisibleButton '询问'
        [TerminalWindowInput]::PressKeys($handle, 27)
        $null = Wait-For { !(Find-Button '询问') } 'closed settings'
        Select-Shell 'PowerShell'
        $null = Wait-Text '>\s*$'
        Send-Line '"HISTORY-" + "SCREEN"'
        $null = Wait-Text '(?m)^HISTORY-SCREEN\s*$'
        $null = Edit-SessionName
        Set-Field '标签页名称' '构建检查'
        [TerminalWindowInput]::Enter($handle)
        Wait-Tab '构建检查'

        Select-Shell '命令提示符'
        $null = Wait-Text '>\s*$'
        [TerminalWindowInput]::Text($handle, 'HISTORY-DRAFT')
        $null = Wait-Text 'HISTORY-DRAFT\s*$'
        $source = (Find-Tab '构建检查').Current.BoundingRectangle
        $target = $window.FindFirst($tree::Descendants, $documents).Current.BoundingRectangle
        Move-SplitItem ($source.Left + $source.Width / 2) ($source.Top + $source.Height / 2) ($target.Left + $target.Width * 0.85) ($target.Top + $target.Height / 2)
        Wait-Tab '构建检查'
        $null = Wait-For {
            $panes = Get-SplitPanes
            $panes -and $panes[1].Current.HasKeyboardFocus -and
                $panes[0].GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty) -match 'HISTORY-DRAFT'
        } 'active PowerShell to the right of the CMD draft'
    }
    if (([IO.File]::ReadAllText($settings) | ConvertFrom-Json).startup -ne 'ask') { throw 'Startup preference was not saved' }
    if ([IO.File]::ReadAllText($snapshot).Contains('HISTORY-')) { throw 'Workspace recorded terminal text' }

    Invoke-HistorySession -Prompt {
        Click-VisibleButton '恢复'
        Wait-Tab '构建检查 · 未启动'
        $null = Wait-For {
            $cmd = Find-Button '启动 命令提示符'
            $ps = Find-Button '启动 PowerShell'
            $cmd -and $ps -and $cmd.Current.BoundingRectangle.Right -lt $ps.Current.BoundingRectangle.Left
        } 'offline CMD and PowerShell in their original left and right panes'
        if ($window.FindFirst($tree::Descendants, $documents)) { throw 'Restoring the layout launched a shell' }
        [TerminalWindowInput]::Chord($handle, @(17,18,37))
        Wait-Tab '命令提示符 · 未启动'
        [TerminalWindowInput]::Chord($handle, @(17,18,39))
        Wait-Tab '构建检查 · 未启动'
        Click-VisibleButton '启动 PowerShell'
        Wait-Tab '构建检查'
        Focus-Terminal
        $null = Wait-Text '>\s*$'
        Send-Line '"STARTED-$PID"'
        $null = Wait-Text '(?m)^STARTED-\d+\s*$'
        if ((Read-Terminal) -match 'HISTORY-' -or !(Find-Button '启动 命令提示符') -or
            $window.FindAll($tree::Descendants, $documents).Count -ne 1) {
            throw 'Starting one pane restored old output or launched its neighbor'
        }
    }
    'PASS offline split, renamed active pane, no saved terminal text and explicit PowerShell startup'

    Invoke-HistorySession -Prompt {
        Click-VisibleButton '跳过'
        $null = Wait-For { !(Find-Button '跳过') -and (Find-Button '连接') } 'blank home after skipping restore'
        Wait-Tab '新建连接'
    }
    Invoke-HistorySession {
        $null = Wait-For {
            (Find-Control '主机' ([System.Windows.Automation.ControlType]::Edit)).Current.HasKeyboardFocus
        } 'home ready for input without a repeated prompt'
        if ((Find-Button '恢复') -or (Find-Tab '构建检查 · 未启动')) { throw 'A skipped workspace returned' }
    }
    'PASS skipping restore leaves the next launch on a fresh home page'

    Invoke-HistorySession {
        $null = [IO.Directory]::CreateDirectory($snapshot)
        try {
            Select-Shell '命令提示符'
            $null = Wait-Text '>\s*$'
            $null = Wait-For {
                $window.FindFirst($tree::Descendants, (Named '无法更新工作区记录，请检查数据目录'))
            } 'warning after a blocked snapshot write'
        } finally {
            [IO.Directory]::Delete($snapshot)
        }
    }
    Invoke-HistorySession -Prompt {
        $original = [IO.File]::ReadAllText($snapshot)
        Invoke-HistorySession {
            Wait-Tab '新建连接'
            Select-Shell 'PowerShell'
            $null = Wait-Text '>\s*$'
        }
        if ($original -cne [IO.File]::ReadAllText($snapshot)) { throw 'Second process replaced the workspace' }
        [TerminalWindowInput]::Enter($handle)
        Wait-Tab '命令提示符 · 未启动'
        if ($window.FindFirst($tree::Descendants, $documents)) { throw 'Enter launched a restored shell' }
    }
    'PASS save retry on close, concurrent launches and keyboard restore'

    [IO.File]::WriteAllText($settings, '{"startup":"restore"}')
    [IO.File]::Delete($snapshot)
    Invoke-HistorySession -Interrupt {
        Select-Shell '命令提示符'
        $null = Wait-Text '>\s*$'
        Select-Shell 'PowerShell'
        $null = Wait-Text '>\s*$'
        [TerminalWindowInput]::Chord($handle, @(17,18,16,78))
        Wait-Tab '命令提示符'
        $null = Wait-For {
            [IO.File]::Exists($snapshot) -and ([IO.File]::ReadAllText($snapshot) | ConvertFrom-Json).Count -eq 2
        } 'both workspace windows saved before forced exit'
    }
    Invoke-HistorySession -TwoWindows {
        Wait-Tab 'PowerShell · 未启动'
    }
    Invoke-HistorySession -TwoWindows {
        Click-VisibleButton '设置'
        Click-VisibleButton '不恢复'
        $null = Wait-For { ![IO.File]::Exists($snapshot) } 'workspace removed when restore is disabled'
        [TerminalWindowInput]::PressKeys($handle, 27)
    }
    if ([IO.File]::Exists($snapshot)) { throw 'Window close recreated disabled workspace history' }
    'PASS offline windows survived forced exit and successive closes, disabling restore removed the snapshot'

    [IO.File]::Delete($settings)
    [IO.File]::Delete($placement)
    Test-HomePlacement
} finally {
    [IO.File]::Delete($placement)
    [IO.File]::Delete($snapshot)
    [IO.File]::Delete($settings)
    [IO.Directory]::Delete($stage)
}
