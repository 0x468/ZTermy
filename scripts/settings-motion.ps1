#Requires -Version 5.1
# Run on an interactive desktop using powershell.exe -NoProfile -MTA.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [string]$ScreenshotDirectory
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')
. (Join-Path $PSScriptRoot 'terminal-input.ps1')
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;

public static class SettingsFrame {
    public struct Rect { public int left, top, right, bottom; }
    [DllImport("user32.dll", SetLastError=true)]
    public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll", SetLastError=true)]
    static extern bool GetClientRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr hwnd, IntPtr dc, uint flags);
    public static Rect Client(IntPtr hwnd) {
        Rect rect;
        if (!GetClientRect(hwnd, out rect)) throw new Win32Exception();
        return rect;
    }
    public static void PrintClient(IntPtr hwnd, IntPtr dc) {
        const uint clientOnly = 1, renderFullContent = 2;
        if (!PrintWindow(hwnd, dc, clientOnly | renderFullContent))
            throw new InvalidOperationException("Could not capture settings client area.");
    }
}
'@

function Save-SettingsView([string]$Name) {
    if (!$ScreenshotDirectory) { return }
    Start-Sleep -Milliseconds 500
    $client = [SettingsFrame]::Client($handle)
    $image = [Drawing.Bitmap]::new($client.right, $client.bottom, [Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $graphics = [Drawing.Graphics]::FromImage($image)
    try {
        # The optional PNG comes only from the isolated window, even if another window overlaps it.
        $dc = $graphics.GetHdc()
        try { [SettingsFrame]::PrintClient($handle, $dc) }
        finally { $graphics.ReleaseHdc($dc) }
        $colors = @{}
        for ($x = 0; $x -lt $image.Width; $x++) {
            $colors[$image.GetPixel($x, [int]($image.Height / 2)).ToArgb()] = $true
        }
        if ($colors.Count -lt 2) { throw "Empty settings capture for $Name" }
        $path = Join-Path $ScreenshotDirectory "$Name.png"
        $stream = [IO.File]::Open($path, [IO.FileMode]::CreateNew)
        try { $image.Save($stream, [Drawing.Imaging.ImageFormat]::Png) }
        finally { $stream.Dispose() }
        "Saved $path ($($image.Width)x$($image.Height))"
    } finally {
        $graphics.Dispose()
        $image.Dispose()
    }
}

function Get-ThumbCenter($Scan, [int]$Fill, [double]$ExpectedWidth) {
    # A cross-fade can have a moving color centroid. Only count a connected patch of moving fill.
    $width = $Scan.Width
    $longest = $length = 0
    for ($x = 0; $x -lt $width; $x++) {
        if ($Scan.GetPixel($x, 0).ToArgb() -ne $Fill) {
            $length = 0
        } elseif (++$length -gt $longest) {
            $longest = $length
            $center = $x + 1 - $length / 2
        }
    }
    if ($longest -gt $ExpectedWidth * 0.55 -and $longest -lt $ExpectedWidth * 1.3) { $center }
}

function Measure-SettingsMotion([string]$From, [string]$To, [switch]$Instant) {
    $source = Wait-For { Find-Button $From } "button $From"
    $target = Wait-For { Find-Button $To } "button $To"
    Assert-VisibleControl $source
    Assert-VisibleControl $target
    $a = $source.Current.BoundingRectangle
    $b = $target.Current.BoundingRectangle
    $left = [int][Math]::Min($a.Left, $b.Left)
    $width = [int]([Math]::Max($a.Right, $b.Right) - $left)
    if ($From -eq $To) {
        # Switch thumb centers follow the two rounded ends of the track.
        $y = [int]($a.Top + $a.Height / 2)
        $begin = $a.Height / 2
        $end = $width - $begin
        $thumb = $a.Height
    } else {
        # Scan above the labels, using the actual option bounds for unequal-width segments.
        $y = [int]($a.Top + $a.Height * 0.17)
        $begin = $a.Left - $left + $a.Width / 2
        $end = $b.Left - $left + $b.Width / 2
        $thumb = ($a.Width + $b.Width) / 2
    }
    if ($end -eq $begin -or ![TerminalWindowInput]::Contains($handle, $left, $y, $width, 1)) {
        throw "Invalid motion bounds for $To"
    }

    $scan = [Drawing.Bitmap]::new($width, 1)
    $graphics = [Drawing.Graphics]::FromImage($scan)
    try {
        $graphics.CopyFromScreen($left, $y, 0, 0, $scan.Size)
        $fill = $scan.GetPixel([int]$begin, 0).ToArgb()
        $startX = Get-ThumbCenter $scan $fill $thumb
        $tolerance = [Math]::Max(1.5, [Math]::Abs($end - $begin) * 0.03)
        if ($null -eq $startX -or [Math]::Abs($startX - $begin) -gt $tolerance) {
            throw "Missing starting thumb at $From (expected $begin, found $startX, width $width)"
        }
        $middle = $stableSince = $null
        Click-VisibleControl $target
        $clock = [Diagnostics.Stopwatch]::StartNew()
        do {
            if ([TerminalWindowInput]::GetForegroundWindow() -ne $handle) { throw 'Settings lost focus' }
            $graphics.CopyFromScreen($left, $y, 0, 0, $scan.Size)
            $x = Get-ThumbCenter $scan $fill $thumb
            $ms = $clock.ElapsedMilliseconds
            if ($null -ne $x -and [Math]::Abs($x - $end) -le $tolerance) {
                if ($null -eq $stableSince) { $stableSince = $ms }
                if ($ms - $stableSince -ge 150) { break }
            } else {
                $stableSince = $null
                if ($null -ne $x) {
                    if ($Instant -and [Math]::Abs($x - $begin) -gt $tolerance) {
                        throw "Unexpected intermediate thumb position $x for $To with motion off"
                    }
                    $progress = ($x - $begin) / ($end - $begin)
                    if ($progress -gt 0.25 -and $progress -lt 0.75) { $middle = $x }
                }
            }
        } while ($ms -lt 3000)
        if ($null -eq $stableSince -or $ms - $stableSince -lt 150) {
            throw "Thumb did not settle at $To (expected $end, found $x, width $width)"
        }
        if ($Instant) {
            "PASS $To with motion off, $startX -> $x px, no intermediate position observed"
        } else {
            if ($null -eq $middle) { throw "No intermediate thumb position seen for $To" }
            "PASS $To thumb centers $startX -> $middle -> $x px, stable from $stableSince ms"
        }
    } finally {
        $graphics.Dispose()
        $scan.Dispose()
    }
}

function Wait-Preference([string]$Name, $Value) {
    $null = Wait-For {
        [IO.File]::Exists($settings) -and ([IO.File]::ReadAllText($settings) | ConvertFrom-Json).$Name -ceq $Value
    } "saved $Name = $Value"
}

function Close-SettingsWindow {
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { !(Find-Button '常规') } 'settings closed'
    if (!$process.CloseMainWindow() -or !$process.WaitForExit(5000) -or $process.ExitCode -ne 0) {
        throw 'Settings motion test window did not close normally'
    }
}

$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Executable).ProviderPath)
$start.UseShellExecute = $false
$start.EnvironmentVariables['ZTERMY_TEST_ISOLATED_SHELLS'] = '1'
if ($ScreenshotDirectory) {
    $ScreenshotDirectory = [IO.Directory]::CreateDirectory($PSCmdlet.GetUnresolvedProviderPathFromPSPath($ScreenshotDirectory)).FullName
}
$stage = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ('ztermy-motion-' + [guid]::NewGuid().ToString('N')))).FullName
$start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $stage
$settings = Join-Path $stage 'settings.json'
$process = $null
$previousDpi = [SettingsFrame]::SetThreadDpiAwarenessContext([IntPtr](-4))
try {
    if ($previousDpi -eq [IntPtr]::Zero) { throw 'Could not enable per-monitor DPI awareness' }
    $process = [Diagnostics.Process]::Start($start)
    $window = Wait-ForSshWindow
    $handle = [IntPtr]$window.Current.NativeWindowHandle
    Click-VisibleButton '设置'
    $null = Wait-For { Find-Control '设置' ([System.Windows.Automation.ControlType]::Window) } 'named settings dialog'
    $null = Wait-For { Find-Button '不恢复' } 'startup options'
    [TerminalWindowInput]::Chord($handle, @(17,70))
    [TerminalWindowInput]::Text($handle, 'motion')
    $null = Wait-For { !(Find-Button '不恢复') -and (Find-Button '始终开启') } 'motion filter'
    Save-SettingsView 'search'
    [TerminalWindowInput]::Enter($handle)
    [TerminalWindowInput]::PressKeys($handle, 9)
    $null = Wait-For { (Find-Button '始终开启').Current.HasKeyboardFocus } 'motion choice focus'
    [TerminalWindowInput]::Enter($handle)
    Wait-Preference 'motion' 'on'
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { Find-Button '不恢复' } 'Escape returned to all settings'
    'PASS Enter focused the first match and activated the next choice without dismissing settings'
    Start-Sleep -Milliseconds 500
    Click-VisibleButton '始终关闭'
    Wait-Preference 'motion' 'off'
    Measure-SettingsMotion '不恢复' '自动恢复' -Instant
    Wait-Preference 'startup' 'restore'
    Measure-SettingsMotion '自动恢复' '不恢复' -Instant
    Wait-Preference 'startup' 'off'
    Click-VisibleButton '始终开启'
    Wait-Preference 'motion' 'on'
    Measure-SettingsMotion '不恢复' '自动恢复'
    Wait-Preference 'startup' 'restore'
    Measure-SettingsMotion '自动恢复' '不恢复'
    Wait-Preference 'startup' 'off'
    if ($ScreenshotDirectory) {
        Click-VisibleButton '浅色'
        Wait-Preference 'appearance' 'light'
        Save-SettingsView 'light'
        Click-VisibleButton '深色'
        Wait-Preference 'appearance' 'dark'
        Save-SettingsView 'dark'
    }
    Select-SettingsCategory '终端'
    Start-Sleep -Milliseconds 350
    Measure-SettingsMotion '选中即复制' '选中即复制'
    Wait-Preference 'copy_on_select' $true
    $null = Wait-For {
        (Find-Button '选中即复制').GetCurrentPropertyValue([System.Windows.Automation.TogglePattern]::ToggleStateProperty) -eq
            [System.Windows.Automation.ToggleState]::On
    } 'checked copy-on-select switch'
    if ($ScreenshotDirectory) {
        Save-SettingsView 'terminal'
        Select-SettingsCategory '文件管理'
        Save-SettingsView 'files'
        Click-VisibleButton '常规'
        $null = Wait-For { Find-Button '不恢复' } 'all settings'
        $scale = [TerminalWindowInput]::GetDpiForWindow($handle) / 96
        [TerminalWindowInput]::Resize($handle, [int](455 * $scale), [int](420 * $scale))
        Save-SettingsView 'compact'
    }
    Click-VisibleButton '常规'
    Click-VisibleButton '始终关闭'
    Wait-Preference 'motion' 'off'
    Close-SettingsWindow
    $process.Dispose()
    $process = $null
    $process = [Diagnostics.Process]::Start($start)
    $window = Wait-ForSshWindow
    $handle = [IntPtr]$window.Current.NativeWindowHandle
    Click-VisibleButton '设置'
    $null = Wait-For { Find-Button '不恢复' } 'startup options after restart'
    # UIA publishes the buttons before the compositor presents the reopened dialog.
    Start-Sleep -Milliseconds 350
    Measure-SettingsMotion '不恢复' '自动恢复' -Instant
    Wait-Preference 'startup' 'restore'
    'PASS disabled motion persisted across a clean restart'
    Close-SettingsWindow
} finally {
    if ($previousDpi -ne [IntPtr]::Zero) { $null = [SettingsFrame]::SetThreadDpiAwarenessContext($previousDpi) }
    if ($process) {
        if (!$process.HasExited) { $process.Kill(); $process.WaitForExit() }
        $process.Dispose()
    }
    [IO.File]::Delete($settings)
    [IO.File]::Delete((Join-Path $stage 'workspace.json'))
    Remove-TestWindowState $stage -RemoveDirectory
}
