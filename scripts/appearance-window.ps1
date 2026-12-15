function Get-FramePixel($Point) {
    Add-Type -AssemblyName System.Drawing
    $pixel = [Drawing.Bitmap]::new(1, 1)
    $capture = [Drawing.Graphics]::FromImage($pixel)
    try {
        $capture.CopyFromScreen($Point.x, $Point.y, 0, 0, $pixel.Size)
        $pixel.GetPixel(0, 0)
    } finally {
        $capture.Dispose()
        $pixel.Dispose()
    }
}

function Test-LightPixel($Point) {
    (Get-FramePixel $Point).GetBrightness() -gt 0.5
}

function Test-TerminalBackground {
    $area = $window.FindFirst($tree::Descendants,(Named '终端')).Current.BoundingRectangle
    # Sample the padding so command text and the cursor cannot cover the pixel.
    $point = @{ x = [int]$area.Left + 4; y = [int]$area.Bottom - 24 }
    $original = (Get-FramePixel $point).Name
    Send-Line '[Console]::Write("$([char]27)]11;#235851$([char]7)")'
    $null = Wait-For { (Get-FramePixel $point).Name -eq 'ff235851' } 'OSC 11 background'
    Send-Line '[Console]::Write("$([char]27)]111$([char]7)")'
    $null = Wait-For { (Get-FramePixel $point).Name -eq $original } 'OSC 111 restored the theme'
}

function Get-FrameShellColumns([string]$Label, [string[]]$Buttons) {
    if ($Buttons) {
        Click-VisibleButton '外观菜单'
        foreach ($button in $Buttons) { Click-VisibleButton $button }
        [TerminalWindowInput]::PressKeys($handle, 27)
        Focus-Terminal
    }
    Send-Line "'FRAME-$Label=' + [Console]::WindowWidth"
    [int](Wait-Text "(?m)^FRAME-$Label=(\d+)\s*$").Groups[1].Value
}

function Test-FrameZoom {
    $initial = Get-FrameShellColumns 'BASE'
    $larger = Get-FrameShellColumns 'LARGE' '放大字号'
    # Both clicks must work in a single popup, then Escape must restore shell input.
    $smaller = Get-FrameShellColumns 'SMALL' '重置字号', '缩小字号'
    $reset = Get-FrameShellColumns 'RESET' '重置字号'
    if ($larger -ge $initial -or $smaller -le $initial -or $reset -ne $initial) {
        throw "Unexpected PowerShell columns after zoom: $initial -> $larger -> $smaller -> $reset"
    }
}

function Test-FrameAppearance {
    [TerminalWindowInput]::Chord($handle, @(17,16,77))
    $null = Get-FrameMenuItem '新建 SSH 连接'
    [TerminalWindowInput]::PressKeys($handle, 37)
    $null = Get-FrameMenuItem '关于 ztermy'
    [TerminalWindowInput]::PressKeys($handle, 37)
    $null = Get-FrameMenuItem '跟随系统'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal

    $point = Move-ToFrameArea 0 2 'empty caption beside the appearance menu'
    Test-FrameHitTargets $point
    # Leave the frame opposite its original color before returning to the system.
    $light = Test-LightPixel $point
    $area = $window.FindFirst($tree::Descendants,(Named '终端')).Current.BoundingRectangle
    $output = @{ x = [int]($area.Left + $area.Width * 0.6); y = [int]($area.Top + $area.Height * 0.75) }
    $modes = if ($light) { '浅色', '深色' } else { '深色', '浅色' }
    $values = @{ '浅色' = 'light'; '深色' = 'dark'; '跟随系统' = 'system' }
    # Click the menu while the switcher is still fading out. The shell
    # must keep its draft and regain input after the menu closes.
    Click-VisibleButton '切换标签页'
    $null = Wait-TabSwitcher
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    foreach ($mode in ($modes + '跟随系统')) {
        Click-VisibleButton '外观菜单'
        Click-FrameMenuItem $mode
        $null = Wait-For {
            !(Find-Control $mode ([System.Windows.Automation.ControlType]::MenuItem)) -and
                (Test-LightPixel $point) -eq $light -and (Test-LightPixel $output) -eq $light -and
                [IO.File]::Exists($settings) -and
                ([IO.File]::ReadAllText($settings) | ConvertFrom-Json).appearance -ceq $values[$mode]
        } "caption and saved appearance after $mode"
        Focus-Terminal
        if ($mode -eq '浅色') {
            foreach ($palette in '始终深色', '跟随程序') {
                Click-VisibleButton '设置'
                Click-VisibleButton $palette
                $follow = $palette -eq '跟随程序'
                $null = Wait-For {
                    ([IO.File]::ReadAllText($settings) | ConvertFrom-Json).follow_theme -eq $follow
                } "saved $palette"
                [TerminalWindowInput]::PressKeys($handle, 27)
                $null = Wait-For { !(Find-Button $palette) } "closed settings after $palette"
                Focus-Terminal
                $null = Wait-For {
                    (Test-LightPixel $point) -and (Test-LightPixel $output) -eq $follow -and
                        ([IO.File]::ReadAllText($settings) | ConvertFrom-Json).appearance -ceq 'light'
                } "independent terminal colors with $palette"
            }
        }
        $light = !$light
    }
}

function Test-AppearanceRecovery {
    # Start once with a damaged preference, then reopen after retrying a denied write.
    [IO.File]::WriteAllText($settings, 'invalid')
    foreach ($retry in $false, $true) {
        $process = [Diagnostics.Process]::Start($start)
        try {
            $window = Wait-ForSshWindow
            $handle = [IntPtr]$window.Current.NativeWindowHandle
            $point = Move-ToFrameArea 0 2 'caption after restart'
            if (!$retry) {
                $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '无法读取设置，已使用默认值')) } 'visible fallback for invalid preference'
                $systemLight = Test-LightPixel $point
                $pin = if ($systemLight) { '深色' } else { '浅色' }
                Set-Field '主机' 'appearance.example'
                $lock = [IO.File]::Open($settings, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
                try {
                    Click-VisibleButton '外观菜单'
                    Click-FrameMenuItem $pin
                    $null = Wait-For {
                        (Test-LightPixel $point) -ne $systemLight -and
                            $window.FindFirst($tree::Descendants, (Named '设置未保存，仅本次生效。请检查数据目录后重试'))
                    } 'temporary appearance and visible failure while locked'
                } finally { $lock.Dispose() }
                $field = Find-Control '主机' ([System.Windows.Automation.ControlType]::Edit)
                if ($field.GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty) -cne 'appearance.example') {
                    throw 'Appearance change lost the connection draft'
                }
                Click-VisibleButton '外观菜单'
                Click-FrameMenuItem $pin
                $null = Wait-For { !(Find-Control $pin ([System.Windows.Automation.ControlType]::MenuItem)) } 'retry dismissed the menu'
            } else {
                $null = Wait-For { (Test-LightPixel $point) -ne $systemLight } 'pinned appearance after restart'
            }
            Click-FrameArea 17 20 'HTCLOSE'
            if (!$process.WaitForExit(5000) -or $process.ExitCode -ne 0) { throw 'Appearance check did not exit normally' }
        } finally {
            if (!$process.HasExited) { $process.Kill(); $process.WaitForExit() }
            $process.Dispose()
        }
    }
    Write-Output 'PASS corrupt appearance, failed write kept the draft, retry persisted across restart'
}
