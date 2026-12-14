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
    [TerminalWindowInput]::PressKeys($handle, 39)
    $null = Wait-For { $width.Current.Value -gt $default } 'Right expands the panel on the left'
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
    $null = Wait-For { Find-Tab '终端面板' } 'narrow terminal and file tabs'
    Focus-Terminal
    Click-VisibleTab '远端文件面板'
    Wait-FileRow $Selected
}

function Test-ReadlineResize($Wide, [double]$Scale, [int]$Columns, [SshTestLink]$Link) {
    $document = Find-Control '终端' ([System.Windows.Automation.ControlType]::Document)
    $width = $document.Current.BoundingRectangle.Width
    Send-Line 'PS1="GRID>" PROMPT_COMMAND= HISTFILE=/dev/null INPUTRC=/dev/null bash --noprofile --norc -i; echo GRID-DONE'
    $null = Wait-Text '(?m)^GRID>\s*\z'
    Send-Line 'printf "\033[2J\033[4;1HGRID-KEEP\n"'
    $null = Wait-Text '(?m)^GRID-KEEP\r?\nGRID>\s*\z'

    # Start on one row and leave room for both keystrokes after resizing.
    $prefix = 'GRID>echo '
    $argument = 'q' * ($Columns - $prefix.Length - 4)
    [TerminalWindowInput]::Text($handle, "echo $argument")
    $null = Wait-Text "(?m)^$prefix$argument\s*\z"
    # Let the PTY receive each resize while its first redraw is still in flight.
    $Link.HoldReplies()
    try {
        foreach ($narrow in $true, $false, $true) {
            $target = if ($narrow) { [int](812 * $Scale) } else { $Wide.Width }
            [TerminalWindowInput]::Resize($handle, $target, $Wide.Height)
            $null = Wait-For {
                ($document.Current.BoundingRectangle.Width -lt $width) -eq $narrow
            } 'SSH terminal followed the resize'
            $null = Wait-For { $Link.HoldingReply } 'Bash redraw in flight'
        }
    } finally { $Link.ResumeReplies() }
    # Wait for Bash's echo, since the local grid reflows before the remote redraw.
    [TerminalWindowInput]::Text($handle, '7')
    $screen = (Wait-Text '(?s)\A.*7\s*\z').Value.Trim()
    if (($screen -split '\r?\n').Count -lt 3 -or ($screen -replace '[\r\n]') -cne "GRID-KEEP$prefix${argument}7") {
        throw 'Resizing SSH duplicated the Bash prompt or damaged the preceding output or draft'
    }

    [TerminalWindowInput]::Resize($handle, $Wide.Width, $Wide.Height)
    $null = Wait-For { $document.Current.BoundingRectangle.Width -eq $width } 'restored SSH terminal'
    Send-Line '8'
    $null = Wait-Text "(?m)^GRID-KEEP\r?\n$prefix${argument}78\r?\n${argument}78\r?\nGRID>\s*\z"
    Send-Line 'exit'
    $null = Wait-Text '(?m)^GRID-DONE\r?$'
    Write-Output 'PASS SSH shrink and restore preserved the preceding output, a single Bash prompt and the executed argument'
}

function Test-FilePanelResize($Wide, [string]$Selected, [SshTestLink]$Link) {
    $role = [System.Windows.Automation.ControlType]::Document
    $scale = [TerminalWindowInput]::GetDpiForWindow($handle) / 96
    $original = Read-RemoteColumns 'SPLIT-ORIGINAL'
    $banner = 'GRID-' + ('0' * ($original - 10)) + '-END'
    Send-Line ('printf "\033[2J\033[H%s\n" {0}' -f $banner)
    $null = Wait-Text "\A$banner\r?\n"
    $bounds = (Find-Control '终端' $role).Current.BoundingRectangle
    $x = [int]($bounds.Left - 2 * $scale)
    $y = [int]($bounds.Top + $bounds.Height / 2)
    [TerminalWindowInput]::MovePointer($handle, $x, $y)
    [TerminalWindowInput]::LeftButton($true)
    try {
        foreach ($delta in 8,24,48,72) {
            [TerminalWindowInput]::MovePointer($handle, $x + [int]($delta * $scale), $y)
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
    $null = Wait-Text "\A$($banner.Substring(0, $hint.Columns))\r?\n$($banner.Substring($hint.Columns))\r?\n"
    $reduced = Read-RemoteColumns 'SPLIT-REDUCED' $hint
    if ($reduced -ge $original) { throw "Remote PTY did not shrink after dragging ($original to $reduced)" }

    Open-NarrowFilePanel $Selected
    [TerminalWindowInput]::Resize($handle, $Wide.Width, $Wide.Height)
    $restored = Wait-For {
        $rect = (Find-Control '终端' $role).Current.BoundingRectangle
        if ($rect.Width -eq $resized.Width) { $rect }
    } 'custom file width after returning from the narrow window'
    [TerminalWindowInput]::MovePointer($handle, [int]($restored.Left - 2 * $scale), $y)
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
    Test-ReadlineResize $Wide $scale $reset $Link
}
