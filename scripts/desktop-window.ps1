#Requires -Version 5.1
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Executable, [switch]$Wsl)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')
. (Join-Path $PSScriptRoot 'terminal-input.ps1')
. (Join-Path $PSScriptRoot 'workspace-window.ps1')
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class DesktopWindow {
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern int GetWindowLong(IntPtr hwnd, int index);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string title);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out int pid);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr hwnd, uint msg, int wp, int lp);
    public static bool Pinned(IntPtr window) { return (GetWindowLong(window, -20) & 8) != 0; }

    // Exercise the registered icon callback without moving any other taskbar icons.
    public static bool TrayClick(int pid) {
        IntPtr w = IntPtr.Zero;
        while ((w = FindWindowEx(IntPtr.Zero, w, "tray_icon_app", null)) != IntPtr.Zero) {
            int owner;
            GetWindowThreadProcessId(w, out owner);
            if (owner == pid) return PostMessage(w, 6002, 0, 0x0202);
        }
        return false;
    }
}
'@

$stage = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ('zt-desktop-' + [guid]::NewGuid()))).FullName
try {
    $start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Executable).ProviderPath)
    $start.UseShellExecute = $false
    $start.WorkingDirectory = $stage
    $start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $stage
    $start.EnvironmentVariables['ZTERMY_TEST_ISOLATED_SHELLS'] = '1'
    $process = [Diagnostics.Process]::Start($start)
    $window = Wait-ForSshWindow
    $handle = [IntPtr]$window.Current.NativeWindowHandle
    Click-VisibleButton '置顶当前窗口'
    $null = Wait-For { [DesktopWindow]::Pinned($handle) -and (Find-Button '取消置顶') } 'pin original window'
    $tab = (Find-Tab '新建连接').Current.BoundingRectangle
    $plus = (Find-Button '新建标签页').Current.BoundingRectangle
    [TerminalWindowInput]::MovePointer($handle, [int](($tab.Right + $plus.Left) / 2), [int]($tab.Top + $tab.Height / 2))
    foreach ($i in 1..2) {
        [TerminalWindowInput]::LeftButton($true)
        [TerminalWindowInput]::LeftButton($false)
    }
    Wait-Tab '新建连接 · 2'
    $original = $handle
    [TerminalWindowInput]::Chord($handle, @(17,18,16,78))
    Wait-Workspace $original
    if ([DesktopWindow]::Pinned($handle)) { throw 'Detached window inherited pin' }
    # The pinned original can cover the detached window. Toggle its pin through UI Automation.
    foreach ($label in '置顶当前窗口', '取消置顶') {
        $button = Wait-For { Find-Button $label } "detached window $label"
        $button.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
        $null = Wait-For { [DesktopWindow]::Pinned($handle) -eq ($label -eq '置顶当前窗口') } $label
    }
    if (![DesktopWindow]::Pinned($original)) { throw 'Unpinning detached window affected original' }
    [WorkspaceWindows]::Close($handle, $process.Id)
    Wait-Workspace $handle
    Wait-Tab '新建连接'
    Invoke-Button '关闭标签页'
    $null = Wait-For { Find-Button '连接' } 'home after last close'
    if ($Wsl) {
        Select-Shell 'WSL'
        Focus-Terminal
        $null = Wait-Text '(?m)[#$]\s*$' 25
        Send-Line 'printf "ZT-WSL-%s\n" "$(uname -s)"'
        $null = Wait-Text '(?m)^ZT-WSL-Linux\s*$'
        'PASS default WSL distribution under ConPTY'
    }
    Click-VisibleButton '设置'
    Click-VisibleButton '关闭窗口时收至托盘'
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { !(Find-Button '关闭窗口时收至托盘') } 'dismiss settings before hiding'
    if (!$process.CloseMainWindow()) { throw 'Window close failed' }
    $null = Wait-For { ![DesktopWindow]::IsWindowVisible($handle) } 'window hidden in tray'
    if (![DesktopWindow]::TrayClick($process.Id)) { throw 'Missing tray callback window' }
    $null = Wait-For { [DesktopWindow]::IsWindowVisible($handle) } 'restored from tray'
    if (![DesktopWindow]::Pinned($handle) -or !(Find-Button '取消置顶')) { throw 'Tray restore lost pin' }
    if ($Wsl) {
        Focus-Terminal
        Send-Line 'printf "ZT-RETURN-%s\n" "$(uname -s)"'
        $null = Wait-Text '(?m)^ZT-RETURN-Linux\s*$'
        Click-VisibleButton '关闭标签页'
        Wait-Tab '新建连接'
    }
    Click-VisibleButton '设置'
    Click-VisibleButton '关闭窗口时收至托盘'
    Click-VisibleButton '关闭窗口'
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { !(Find-Button '关闭窗口时收至托盘') } 'dismiss settings before closing'
    Invoke-Button '关闭标签页'
    if (!$process.WaitForExit(5000) -or $process.ExitCode -ne 0) { throw 'Last tab did not close window' }
    $process = [Diagnostics.Process]::Start($start)
    $window = Wait-ForSshWindow
    $handle = [IntPtr]$window.Current.NativeWindowHandle
    if ([DesktopWindow]::Pinned($handle) -or !(Find-Button '置顶当前窗口')) { throw 'Pin survived restart' }
    if (!$process.CloseMainWindow() -or !$process.WaitForExit(5000) -or $process.ExitCode -ne 0) { throw 'Restarted window did not exit cleanly' }
    'PASS double-click blank tab space, last-tab choices, independent window pins, tray restore and unpinned restart'
} finally {
    if ($process -and !$process.HasExited) { $process.Kill(); $process.WaitForExit() }
    [IO.Directory]::Delete($stage, $true)
}
