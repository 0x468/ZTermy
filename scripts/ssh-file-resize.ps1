function Read-RemoteColumns([string]$Marker, $Hint) {
    Focus-Terminal
    Send-Line ("printf '{0} '; stty size" -f $Marker)
    $size = Wait-Text "(?m)^$Marker (\d+) (\d+)\s*$"
    $cols = [int]$size.Groups[2].Value
    if ($Hint -and ($cols -ne $Hint.Columns -or [int]$size.Groups[1].Value -ne $Hint.Rows)) {
        throw "Grid hint $($Hint.Columns) x $($Hint.Rows) disagrees with stty ($($size.Value.Trim()))"
    }
    $cols
}

function Test-WidthControl($Wide, [double]$Scale) {
    [TerminalWindowInput]::PressKeys($handle, 9)
    $grip = Wait-For {
        $control = Find-Control '远端文件面板宽度' ([System.Windows.Automation.ControlType]::Slider)
        if ($control -and $control.Current.HasKeyboardFocus) { $control }
    } 'Tab from the last file to the divider'
    $width = $grip.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern)
    $default = $width.Current.Value
    [TerminalWindowInput]::PressKeys($handle, 37)
    $null = Wait-For { $width.Current.Value -gt $default } 'Left expands the panel on the right'
    $width.SetValue(404)
    $null = Wait-For { $width.Current.Value -eq 404 } 'width changed through Windows accessibility'
    [TerminalWindowInput]::Resize($handle, [int](812 * $Scale), $Wide.Height)
    $null = Wait-For { $width.Current.Value -lt 404 -and $width.Current.Value -eq $width.Current.Maximum } 'terminal keeps its space'
    [TerminalWindowInput]::Resize($handle, $Wide.Width, $Wide.Height)
    $null = Wait-For { $width.Current.Value -eq 404 } 'preferred width returns after widening'
    [TerminalWindowInput]::PressKeys($handle, 13)
    $null = Wait-For { $width.Current.Value -eq $default } 'Enter resets file panel width'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
}

function Open-NarrowFilePanel([string]$Selected) {
    [TerminalWindowInput]::Resize($handle, 540, 510)
    $null = Wait-For { Find-Button '终端面板' } 'narrow terminal and file tabs'
    Focus-Terminal
    Click-VisibleButton '远端文件面板'
    Wait-FileRow $Selected
}

function Test-FilePanelResize($Wide, [string]$Selected) {
    $role = [System.Windows.Automation.ControlType]::Document
    $scale = [TerminalWindowInput]::GetDpiForWindow($handle) / 96
    $original = Read-RemoteColumns 'SPLIT-ORIGINAL'
    $bounds = (Find-Control '终端' $role).Current.BoundingRectangle
    $x = [int]($bounds.Right + 2 * $scale)
    $y = [int]($bounds.Top + $bounds.Height / 2)
    [TerminalWindowInput]::MovePointer($handle, $x, $y)
    [TerminalWindowInput]::LeftButton($true)
    try {
        foreach ($delta in 8,24,48,72) {
            [TerminalWindowInput]::MovePointer($handle, $x - [int]($delta * $scale), $y)
            Start-Sleep -Milliseconds 25
        }
    } finally {
        [TerminalWindowInput]::LeftButton($false)
    }
    $resized = Wait-For {
        $rect = (Find-Control '终端' $role).Current.BoundingRectangle
        if ([Math]::Abs($bounds.Width - $rect.Width - 72 * $scale) -le 2) { $rect }
    } 'file panel follows the horizontal drag'
    $hint = Wait-For { Get-GridHints } 'grid dimensions after dragging the file panel' 2
    $reduced = Read-RemoteColumns 'SPLIT-REDUCED' $hint
    if ($reduced -ge $original) { throw "Remote PTY did not shrink after dragging ($original to $reduced)" }

    Open-NarrowFilePanel $Selected
    [TerminalWindowInput]::Resize($handle, $Wide.Width, $Wide.Height)
    $restored = Wait-For {
        $rect = (Find-Control '终端' $role).Current.BoundingRectangle
        if ($rect.Width -eq $resized.Width) { $rect }
    } 'custom file width after returning from the narrow window'
    [TerminalWindowInput]::MovePointer($handle, [int]($restored.Right + 2 * $scale), $y)
    foreach ($click in 1..2) {
        [TerminalWindowInput]::LeftButton($true)
        [TerminalWindowInput]::LeftButton($false)
    }
    $null = Wait-For { (Find-Control '终端' $role).Current.BoundingRectangle.Width -eq $bounds.Width } 'double click restores default width'
    Wait-FileRow $Selected
    Test-WidthControl $Wide $scale
    $reset = Read-RemoteColumns 'SPLIT-RESET'
    if ($reset -ne $original) { throw "Remote PTY reset to $reset columns instead of $original" }
    Write-Output "PASS file panel drag, narrow return, double click, focus and SSH columns $original -> $reduced -> $reset"
}
