#Requires -Version 5.1
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Executable)

$ErrorActionPreference = 'Stop'
trap {
    Write-Output $_.Exception.Message
    Write-Output $_.ScriptStackTrace
    exit 1
}
. (Join-Path $PSScriptRoot 'ui-automation.ps1')
. (Join-Path $PSScriptRoot 'terminal-input.ps1')
. (Join-Path $PSScriptRoot 'split-input.ps1')
. (Join-Path $PSScriptRoot 'session-tab-window.ps1')
. (Join-Path $PSScriptRoot 'appearance-window.ps1')

Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;

public static class FrameProbe {
    [StructLayout(LayoutKind.Sequential)]
    public struct Point { public int x, y; }
    [StructLayout(LayoutKind.Sequential)]
    struct Rect { public int left, top, right, bottom; }
    [StructLayout(LayoutKind.Sequential)]
    struct GuiThreadInfo {
        public int size, flags;
        public IntPtr active, focus, capture, menuOwner, moveSize, caret;
        public Rect caretRect;
    }

    [DllImport("user32.dll", SetLastError=true)] static extern bool GetClientRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll", SetLastError=true)] static extern bool ClientToScreen(IntPtr hwnd, ref Point point);
    [DllImport("user32.dll", SetLastError=true)] static extern uint GetWindowThreadProcessId(IntPtr hwnd, IntPtr pid);
    [DllImport("user32.dll", SetLastError=true)] static extern bool GetGUIThreadInfo(uint thread, ref GuiThreadInfo info);
    [DllImport("user32.dll", SetLastError=true)] static extern IntPtr SendMessageTimeoutW(
        IntPtr hwnd, uint msg, IntPtr wParam, IntPtr lParam, uint flags, uint timeout, out IntPtr result);
    [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hwnd);
    [DllImport("user32.dll")] static extern IntPtr GetClassLongPtrW(IntPtr hwnd, int index);
    [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr hwnd, int command);
    [DllImport("user32.dll", SetLastError=true)] static extern bool PostMessageW(IntPtr hwnd, uint msg, int key, int data);

    public static bool HasApplicationIcon(IntPtr hwnd) {
        const int GCLP_HICON = -14;
        return GetClassLongPtrW(hwnd, GCLP_HICON) != IntPtr.Zero;
    }

    public static void OpenSystemMenu(IntPtr hwnd) {
        // Send Alt+Space to the test HWND only. A global launcher can otherwise take the chord.
        const uint WM_SYSKEYDOWN = 0x104;
        const int VK_SPACE = 32, altSpace = 0x20390001;
        if (!PostMessageW(hwnd, WM_SYSKEYDOWN, VK_SPACE, altSpace)) throw new Win32Exception();
    }

    public static int ClientWidth(IntPtr hwnd) {
        Rect rect;
        if (!GetClientRect(hwnd, out rect)) throw new Win32Exception();
        return rect.right;
    }

    // Kit uses square 34 DIP caption buttons aligned with the client area's right edge.
    public static Point ButtonPoint(IntPtr hwnd, double scale, int fromRight) {
        var p = new Point {
            x = ClientWidth(hwnd) - (int)Math.Round(fromRight * scale),
            y = (int)Math.Round(17 * scale)
        };
        if (!ClientToScreen(hwnd, ref p)) throw new Win32Exception();
        return p;
    }

    public static int HitTest(IntPtr hwnd, int x, int y) {
        const uint WM_NCHITTEST = 0x84, SMTO_ABORTIFHUNG = 2;
        var point = new IntPtr((x & 0xffff) | (y << 16));
        IntPtr result;
        if (SendMessageTimeoutW(hwnd, WM_NCHITTEST, IntPtr.Zero, point, SMTO_ABORTIFHUNG, 2000, out result) == IntPtr.Zero)
            throw new Win32Exception();
        return result.ToInt32();
    }

    public static bool InSystemMenu(IntPtr hwnd) {
        const int GUI_SYSTEMMENUMODE = 8;
        var info = new GuiThreadInfo { size = Marshal.SizeOf(typeof(GuiThreadInfo)) };
        var thread = GetWindowThreadProcessId(hwnd, IntPtr.Zero);
        if (thread == 0 || !GetGUIThreadInfo(thread, ref info)) throw new Win32Exception();
        return info.menuOwner == hwnd && (info.flags & GUI_SYSTEMMENUMODE) != 0;
    }
}
'@

function Move-ToFrameArea([int]$FromRight, [int]$Expected, [string]$Name) {
    if ($FromRight) {
        $point = [FrameProbe]::ButtonPoint($handle, [TerminalWindowInput]::GetDpiForWindow($handle) / 96, $FromRight)
    } else {
        $point = Wait-For {
            # The HWND can reach its restored size before UIA publishes the corresponding layout.
            $frame = $window.Current.BoundingRectangle
            $menu = (Find-Button '关于菜单').Current.BoundingRectangle
            $switcher = (Find-Button '切换标签页').Current.BoundingRectangle
            if ($menu -and $switcher -and $switcher.Left -gt $menu.Right -and
                [Math]::Abs($switcher.Left + $switcher.Width / 2 - $frame.Left - $frame.Width / 2) -le 2) {
                [pscustomobject]@{ x = [int](($menu.Right + $switcher.Left) / 2); y = [int]($menu.Top + $menu.Height / 2) }
            }
        } 'draggable space between the menus and tab switcher'
    }
    [TerminalWindowInput]::MovePointer($handle, $point.x, $point.y)
    $null = Wait-For { [FrameProbe]::HitTest($handle, $point.x, $point.y) -eq $Expected } "$Name at $($point.x),$($point.y)"
    $point
}

function Test-FrameHitTargets($Caption) {
    # Keep the pointer stationary. Windows may ask about any point before delivering a mouse move.
    foreach ($name in '外观菜单', '关于菜单', '切换标签页', '自定义布局', '置顶当前窗口', '设置') {
        $bounds = (Find-Button $name).Current.BoundingRectangle
        $x = [int]($bounds.Left + $bounds.Width / 2)
        $y = [int]($bounds.Top + $bounds.Height / 2)
        $null = Wait-For {
            [FrameProbe]::HitTest($handle, $x, $y) -eq 1 -and
                [FrameProbe]::HitTest($handle, $Caption.x, $Caption.y) -eq 2
        } "HTCLIENT for $name beside HTCAPTION"
    }
    $scale = [TerminalWindowInput]::GetDpiForWindow($handle) / 96
    foreach ($button in @(@(85, 8), @(51, 9), @(17, 20))) {
        $point = [FrameProbe]::ButtonPoint($handle, $scale, $button[0])
        $null = Wait-For {
            [FrameProbe]::HitTest($handle, $point.x, $point.y) -eq $button[1]
        } "caption button at $($button[0]) DIP from the right"
    }
}

function Click-FrameArea([int]$FromRight, [int]$Expected, [string]$Name, [int]$Count = 1) {
    $null = Move-ToFrameArea $FromRight $Expected $Name
    for ($i = 0; $i -lt $Count; ++$i) {
        [TerminalWindowInput]::LeftButton($true)
        [TerminalWindowInput]::LeftButton($false)
    }
}

function Wait-MaximizedFrame([int]$RestoredWidth, [string]$Action) {
    # IsZoomed can change before the caption buttons move to the new right edge.
    $null = Wait-For {
        [FrameProbe]::IsZoomed($handle) -and [FrameProbe]::ClientWidth($handle) -gt $RestoredWidth
    } $Action
}

function Test-FrameMovement {
    $before = $window.Current.BoundingRectangle
    $restoredWidth = [FrameProbe]::ClientWidth($handle)
    $point = Move-ToFrameArea 0 2 'HTCAPTION'
    Move-SplitItem $point.x $point.y ($point.x + 55) ($point.y + 24)
    $moved = Wait-For {
        $rect = $window.Current.BoundingRectangle
        if ($rect.Left -gt $before.Left + 20 -and $rect.Top -gt $before.Top -and
            $rect.Width -eq $before.Width -and $rect.Height -eq $before.Height) { $rect }
    } 'native caption drag without resizing'

    Click-FrameArea 0 2 'HTCAPTION' 2
    Wait-MaximizedFrame $restoredWidth 'double-click maximized'
    Click-FrameArea 0 2 'maximized HTCAPTION' 2
    $null = Wait-For { ![FrameProbe]::IsZoomed($handle) -and $window.Current.BoundingRectangle -eq $moved } 'double-click restored placement'
    Click-FrameArea 51 9 'HTMAXBUTTON'
    Wait-MaximizedFrame $restoredWidth 'maximize button'
    Click-FrameArea 51 9 'restore HTMAXBUTTON'
    $null = Wait-For { ![FrameProbe]::IsZoomed($handle) -and $window.Current.BoundingRectangle -eq $moved } 'restore button'

    $null = Move-ToFrameArea 0 2 'HTCAPTION'
    [TerminalWindowInput]::RightClick()
    Click-FrameMenuItem '最大化'
    Wait-MaximizedFrame $restoredWidth 'maximize from the caption context menu'
    $null = Move-ToFrameArea 0 2 'maximized HTCAPTION'
    [TerminalWindowInput]::RightClick()
    Click-FrameMenuItem '还原'
    $null = Wait-For { ![FrameProbe]::IsZoomed($handle) -and $window.Current.BoundingRectangle -eq $moved } 'restore from the caption context menu'

    Click-FrameArea 85 8 'HTMINBUTTON'
    $null = Wait-For { [FrameProbe]::IsIconic($handle) } 'minimize button'
    if (![FrameProbe]::ShowWindowAsync($handle, 9)) { throw 'Windows rejected SW_RESTORE' }
    $null = Wait-For {
        ![FrameProbe]::IsIconic($handle) -and [TerminalWindowInput]::GetForegroundWindow() -eq $handle
    } 'restored window receives input'
    Write-Output 'PASS caption drag, double-click restore, native maximize hit target, minimize and restore'
}

function Test-SystemMenu {
    [FrameProbe]::OpenSystemMenu($handle)
    $null = Wait-For { [FrameProbe]::InSystemMenu($handle) } 'Alt+Space entered the native system menu'
    # Windows first collapses the popup, then exits system-menu mode.
    [TerminalWindowInput]::PressKeys($handle, @(27,27))
    $null = Wait-For { ![FrameProbe]::InSystemMenu($handle) } 'Escape dismissed the system menu'
}

function Get-FrameMenuItem([string]$Name) {
    Wait-For {
        $item = Find-Control $Name ([System.Windows.Automation.ControlType]::MenuItem)
        if ($item -and $item.Current.IsEnabled -and !$item.Current.IsOffscreen) { $item }
    } "available frame menu item $Name"
}

function Click-FrameMenuItem([string]$Name) {
    $item = Get-FrameMenuItem $Name
    Assert-VisibleControl $item
    $rect = $item.Current.BoundingRectangle
    [TerminalWindowInput]::MovePointer($handle, ($rect.Left + $rect.Width / 2), ($rect.Top + $rect.Height / 2))
    [TerminalWindowInput]::LeftButton($true)
    [TerminalWindowInput]::LeftButton($false)
}

function Test-FrameSwitcher {
    $frame = $window.Current.BoundingRectangle
    $border = $frame.Width - [FrameProbe]::ClientWidth($handle)
    $scale = [TerminalWindowInput]::GetDpiForWindow($handle) / 96
    $previous = $null
    # Straddle each breakpoint far enough for the centered UIA bounds to distinguish consecutive frames.
    foreach ($width in 764, 756, 608, 600, 536, 528, 455) {
        $target = [int]($width * $scale + $border)
        [TerminalWindowInput]::Resize($handle, $target, $frame.Height)
        $null = Wait-For { $window.Current.BoundingRectangle.Width -eq $target } "client width $width DIP"
        $null = Move-ToFrameArea 0 2 "HTCAPTION at $width DIP"
        $switcher = (Find-Button '切换标签页').Current.BoundingRectangle
        if ($previous) {
            $shrink = $previous.Width - $switcher.Width
            if ($shrink -lt -2 -or $shrink -gt ($previousTarget - $target + 2)) {
                throw "Switcher jumped from $($previous.Width) to $($switcher.Width) px at $width DIP"
            }
        }
        $previous = $switcher
        $previousTarget = $target
    }
    $layout = (Find-Button '自定义布局').Current.BoundingRectangle
    if ($switcher.Width -lt (Find-Button '标签页菜单').Current.BoundingRectangle.Width -or $switcher.Right -gt $layout.Left) {
        throw "Narrow switcher lost title space or overlapped layout controls ($switcher, $layout)"
    }
    Click-VisibleButton '置顶当前窗口'
    $null = Wait-For { Find-Button '取消置顶' } 'pin from narrow caption'
    $null = Move-ToFrameArea 0 2 'narrow HTCAPTION'
    [TerminalWindowInput]::RightClick()
    $pin = Get-FrameMenuItem '窗口置顶'
    if ($pin.GetCurrentPropertyValue([System.Windows.Automation.TogglePattern]::ToggleStateProperty) -ne [System.Windows.Automation.ToggleState]::On) {
        throw 'Caption menu did not reflect the title bar pin'
    }
    Click-FrameMenuItem '窗口置顶'
    $null = Wait-For { Find-Button '置顶当前窗口' } 'unpin from narrow caption'
    Click-VisibleButton '关于菜单'
    Click-FrameMenuItem '关于 ztermy'
    Click-VisibleButton '版本信息'
    Assert-VisibleControl (Wait-For { Find-Button '复制版本信息' } 'version details at minimum width')
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { !(Find-Button '复制版本信息') -and !(Find-Button '版本信息') } 'close version details and About'
    Focus-Terminal
}

function Test-FrameMenu {
    Click-VisibleButton '会话菜单'
    Click-FrameMenuItem 'PowerShell'
    Wait-Tab 'PowerShell'
    Focus-Terminal
    $null = Wait-Text '>\s*$'
    # Check that caption commands return to the same PowerShell process.
    Send-Line '"FRAME-PID=$PID"'
    $script:shell = Get-Process -Id (Wait-Text '(?m)^FRAME-PID=(\d+)\s*$').Groups[1].Value
    [TerminalWindowInput]::Text($handle, '"FRAME-SHELL')
    $null = Wait-Text 'FRAME-SHELL'
    Test-SystemMenu
    Focus-Terminal
    $null = Edit-SessionName
    Set-Field '标签页名称' '构建'
    [TerminalWindowInput]::Chord($handle, @(17,16,77))
    $null = Get-FrameMenuItem '新建 SSH 连接'
    Wait-Tab '构建'
    [TerminalWindowInput]::PressKeys($handle, 39)
    $null = Get-FrameMenuItem '重命名标签页'
    [TerminalWindowInput]::PressKeys($handle, 39)
    $null = Get-FrameMenuItem '深色'
    [TerminalWindowInput]::PressKeys($handle, 39)
    $null = Get-FrameMenuItem '关于 ztermy'
    Click-FrameMenuItem '版本信息'
    Assert-VisibleControl (Wait-For { Find-Button '复制版本信息' } 'version details opened directly')
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    # Pin while the dialog is fading out, then finish the draft without refocusing.
    Click-VisibleButton '置顶当前窗口'
    $null = Wait-For { Find-Button '取消置顶' } 'pin after closing version details'
    [TerminalWindowInput]::Text($handle, '=')
    $null = Wait-Text 'FRAME-SHELL='
    Click-VisibleButton '取消置顶'

    # Test menu handoff without sending Ctrl+Shift+Space to a system-wide hotkey owner.
    Click-VisibleButton '选择终端类型'
    $null = Get-FrameMenuItem 'SSH 连接'
    [TerminalWindowInput]::Chord($handle, @(17,16,77))
    $null = Get-FrameMenuItem '新建 SSH 连接'
    [TerminalWindowInput]::Chord($handle, @(17,16,80))
    $null = Wait-TabSwitcher
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    if (Find-Control 'PowerShell' ([System.Windows.Automation.ControlType]::MenuItem)) { throw 'A stale menu remained over the terminal' }
    Test-FrameSwitcher
    Test-FrameAppearance
    Send-Line '$PID"'
    $childId = (Wait-Text '(?m)^FRAME-SHELL=(\d+)\s*$').Groups[1].Value
    if ($childId -ne $shell.Id) { throw 'Caption menu changed the active shell' }
    Test-TerminalBackground
    Test-FrameZoom
}

$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Executable).ProviderPath)
$start.UseShellExecute = $false
$start.EnvironmentVariables['ZTERMY_TEST_ISOLATED_SHELLS'] = '1'
$stage = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString('N')))).FullName
$start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $stage
# A failed assertion can close the window before the shell PID is known.
# Keep its working directory separate from the disposable appearance settings.
$start.WorkingDirectory = [IO.Path]::GetTempPath()
$settings = Join-Path $stage 'settings.json'
try {
    $process = [Diagnostics.Process]::Start($start)
    $window = Wait-ForSshWindow
    $handle = [IntPtr]$window.Current.NativeWindowHandle
    if (![FrameProbe]::HasApplicationIcon($handle)) { throw 'Window class is missing the application icon' }
    Test-SystemMenu
    Test-FrameMovement
    Test-FrameMenu
    Write-Output 'PASS narrow caption tracks appearance, PowerShell keeps focus and OSC 11 resets to the theme'
    Write-Output 'PASS session menu, targeted Alt+Space, keyboard menus and the resizable caption switcher kept the PowerShell draft and focus'
    Select-Shell '命令提示符'
    $null = Wait-Text '>\s*$'
    $null = Move-ToFrameArea 0 2 'HTCAPTION'
    [TerminalWindowInput]::RightClick()
    Click-FrameMenuItem '关闭窗口'
    Wait-WindowClosePrompt 2
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    $null = Wait-For { !(Find-Button '全部关闭') } 'first confirmation dismissed'
    Click-FrameArea 17 20 'HTCLOSE'
    Wait-WindowClosePrompt 2
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    Send-Line 'exit /b 17'
    Wait-Tab '命令提示符 · Shell 已退出 · 17'
    Click-FrameArea 17 20 'HTCLOSE'
    if (!$process.WaitForExit(5000) -or $process.ExitCode -ne 0) { throw 'Caption button did not close the application normally' }
    Remove-TestWindowState $stage
    Test-AppearanceRecovery
} finally {
    if ($process) {
        if (!$process.HasExited) {
            $process.Kill()
            $process.WaitForExit()
        }
        $process.Dispose()
    }
    if ($shell) {
        if (!$shell.WaitForExit(5000)) { throw 'Caption close left the shell running' }
        $shell.Dispose()
    }
    [IO.File]::Delete($settings)
    Remove-TestWindowState $stage -RemoveDirectory
}
Write-Output 'PASS caption close protected both live terminals, then ignored the exited shell and empty form'
