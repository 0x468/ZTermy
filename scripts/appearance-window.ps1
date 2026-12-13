function Test-LightCaption($Point) {
    Add-Type -AssemblyName System.Drawing
    $pixel = [Drawing.Bitmap]::new(1, 1)
    $capture = [Drawing.Graphics]::FromImage($pixel)
    try {
        $capture.CopyFromScreen($Point.x, $Point.y, 0, 0, $pixel.Size)
        $pixel.GetPixel(0, 0).GetBrightness() -gt 0.5
    } finally {
        $capture.Dispose()
        $pixel.Dispose()
    }
}

function Test-FrameAppearance {
    [TerminalWindowInput]::Chord($handle, @(17,16,77))
    $null = Get-FrameMenuItem '新建 SSH 连接'
    [TerminalWindowInput]::PressKeys($handle, 37)
    $null = Get-FrameMenuItem '跟随系统'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal

    $point = Move-ToFrameArea 0 2 'empty caption beside the appearance menu'
    Test-FrameHitTargets $point
    # Leave the frame opposite its original color before returning to the system.
    $light = Test-LightCaption $point
    $modes = if ($light) { '浅色', '深色' } else { '深色', '浅色' }
    $values = @{ '浅色' = 'light'; '深色' = 'dark'; '跟随系统' = 'system' }
    foreach ($mode in ($modes + '跟随系统')) {
        Click-VisibleButton '外观菜单'
        Click-FrameMenuItem $mode
        Focus-Terminal
        $null = Wait-For {
            !(Find-Control $mode ([System.Windows.Automation.ControlType]::MenuItem)) -and
                (Test-LightCaption $point) -eq $light -and [IO.File]::Exists($appearance) -and
                ([IO.File]::ReadAllText($appearance) | ConvertFrom-Json) -ceq $values[$mode]
        } "caption and saved appearance after $mode"
        $light = !$light
    }
}

function Test-AppearanceRecovery {
    # Start once with a damaged preference, then reopen after retrying a denied write.
    [IO.File]::WriteAllText($appearance, 'invalid')
    foreach ($retry in $false, $true) {
        $process = [Diagnostics.Process]::Start($start)
        try {
            $window = Wait-ForSshWindow
            $handle = [IntPtr]$window.Current.NativeWindowHandle
            $point = Move-ToFrameArea 0 2 'caption after restart'
            if (!$retry) {
                $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '无法读取外观设置，已跟随系统')) } 'visible fallback for invalid preference'
                $systemLight = Test-LightCaption $point
                $pin = if ($systemLight) { '深色' } else { '浅色' }
                Set-Field '主机' 'appearance.example'
                $lock = [IO.File]::Open($appearance, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
                try {
                    Click-VisibleButton '外观菜单'
                    Click-FrameMenuItem $pin
                    $null = Wait-For {
                        (Test-LightCaption $point) -ne $systemLight -and
                            $window.FindFirst($tree::Descendants, (Named '外观未保存，仅本次生效。请检查数据目录后重试'))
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
                $null = Wait-For { (Test-LightCaption $point) -ne $systemLight } 'pinned appearance after restart'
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
