#Requires -Version 5.1
Add-Type -AssemblyName System.Drawing
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System;
using System.Drawing;
using System.Runtime.InteropServices;

public static class GuestAppearance {
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    public static extern IntPtr SendMessageTimeoutW(IntPtr window, uint message, IntPtr data,
        string value, uint flags, uint timeout, out IntPtr result);
    [DllImport("user32.dll", SetLastError=true)]
    public static extern bool ClientToScreen(IntPtr window, ref Point point);
}
'@

function Set-GuestAppearance([bool]$Light) {
    if ($env:USERNAME -ne 'WDAGUtilityAccount') { throw 'Appearance changes require Windows Sandbox.' }
    $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
    if (!(Test-Path -LiteralPath $key)) { $null = New-Item -Path $key -Force }
    $null = New-ItemProperty -LiteralPath $key -Name AppsUseLightTheme -Value ([int]$Light) -PropertyType DWord -Force
    $result = [IntPtr]::Zero
    $null = [GuestAppearance]::SendMessageTimeoutW([IntPtr]0xffff, 0x1A, [IntPtr]::Zero, 'ImmersiveColorSet', 2, 500, [ref]$result)
}

function Confirm-GuestAppearance([bool]$Light) {
    $settings = [Windows.UI.ViewManagement.UISettings,Windows.UI.ViewManagement,ContentType=WindowsRuntime]::new()
    $foreground = [Windows.UI.ViewManagement.UIColorType,Windows.UI.ViewManagement,ContentType=WindowsRuntime]::Foreground
    $point = [Drawing.Point]::new(20, 3)
    if (![GuestAppearance]::ClientToScreen($handle, [ref]$point)) { throw 'Could not locate the tab bar.' }
    $pixel = [Drawing.Bitmap]::new(1, 1)
    $graphics = [Drawing.Graphics]::FromImage($pixel)
    try {
        $bar = Wait-For {
            if ([TerminalWindowInput]::GetForegroundWindow() -ne $handle) { return }
            $fg = $settings.GetColorValue($foreground)
            $graphics.CopyFromScreen($point, [Drawing.Point]::Empty, $pixel.Size)
            $color = $pixel.GetPixel(0, 0)
            $windowsLight = (5 * $fg.G + 2 * $fg.R + $fg.B) -le 1024
            $barLight = (5 * $color.G + 2 * $color.R + $color.B) -gt 1024
            if ($windowsLight -eq $Light -and $barLight -eq $Light) { $color }
        } "the installed tab bar to match Windows (light=$Light)"
        '{0:X6}' -f ($bar.ToArgb() -band 0xFFFFFF)
    } finally {
        $graphics.Dispose()
        $pixel.Dispose()
    }
}

function Test-InstalledAppearance {
    Invoke-Button '查找终端内容'
    $null = Wait-FindField
    Set-Field '查找终端内容' 'LOCAL-AMD64'
    Wait-FindCount '1 / 1'
    $cold = Confirm-GuestAppearance $false
    Set-GuestAppearance $true
    $light = Confirm-GuestAppearance $true
    $null = Wait-FindField
    Wait-FindCount '1 / 1'
    Set-GuestAppearance $false
    $dark = Confirm-GuestAppearance $false
    $null = Wait-FindField
    Wait-FindCount '1 / 1'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    Send-Line 'echo AFTER-THEME-%PROCESSOR_ARCHITECTURE%'
    $null = Wait-Text '(?m)^AFTER-THEME-AMD64\s*$'
    [ordered]@{ cold_dark = $cold; changed_to_light = $light; changed_to_dark = $dark }
}
