function Test-SshSelectionScroll {
    Send-Line "seq -f 'SELECT-%03g /srv/logs/job.log' 1 200"
    $null = Wait-Text '(?m)^SELECT-200 '
    function First-LogRow {
        $match = [regex]::Match((Read-Terminal), '(?m)^SELECT-(\d+) ')
        if ($match.Success) { [int]$match.Groups[1].Value }
    }
    $bottom = First-LogRow
    $bounds = $window.FindFirst($tree::Descendants, (Named '终端')).Current.BoundingRectangle
    $x = [int]($bounds.Left + 100)
    $inside = [int]($bounds.Top + 60)
    $above = [int]($bounds.Top + 1)
    $below = [int]($bounds.Bottom - 2)
    [TerminalWindowInput]::MovePointer($handle, $x, $inside)
    [TerminalWindowInput]::LeftButton($true)
    try {
        [TerminalWindowInput]::MovePointer($handle, $x, $above)
        $upper = Wait-For { $n = First-LogRow; if ($n -and $n -le $bottom - 12) { $n } } 'drag into earlier SSH output'
        [TerminalWindowInput]::MovePointer($handle, $x, $below)
        $lower = Wait-For { $n = First-LogRow; if ($n -ge $upper + 5) { $n } } 'reverse the same selection toward newer output'
    } finally {
        [TerminalWindowInput]::LeftButton($false)
    }
    Start-Sleep -Milliseconds 100
    $released = First-LogRow
    Start-Sleep -Milliseconds 200
    if ((First-LogRow) -ne $released) { throw 'The released SSH selection kept scrolling' }
    Write-Output "PASS SSH drag top row $bottom to $upper, reversed to $lower, released at $released"
}

function Test-SshGlyphSelection {
    $columns = Read-RemoteColumns 'GLYPH-GRID'
    Send-Line 'printf "\033[2J\033[HA\347\225\214B\n"'
    $null = Wait-Text '\AA界B'
    $bounds = (Find-Control '终端' ([System.Windows.Automation.ControlType]::Document)).Current.BoundingRectangle
    $pad = 10 * [TerminalWindowInput]::GetDpiForWindow($handle) / 96
    $cell = ($bounds.Width - 2 * $pad) / $columns
    $x = $bounds.Left + $pad
    $y = $bounds.Top + 2 * $pad
    # Read back the selection via the search field without touching the clipboard.
    foreach ($drag in @(0.1, 1.75, 'A'), @(2.25, 0.1, 'A界'), @(1.15, 2.85, '界'), @(2.85, 1.15, '界')) {
        [TerminalWindowInput]::MovePointer($handle, ($x + $drag[0] * $cell), $y)
        [TerminalWindowInput]::LeftButton($true)
        try {
            [TerminalWindowInput]::MovePointer($handle, ($x + $drag[1] * $cell), $y)
        } finally { [TerminalWindowInput]::LeftButton($false) }
        [TerminalWindowInput]::Chord($handle, @(17,16,114))
        $field = Wait-FindField
        $query = $field.GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty)
        if ($query -cne $drag[2]) { throw 'SSH drag crossed the wrong half of a wide character' }
        [TerminalWindowInput]::PressKeys($handle, 27)
        Focus-Terminal
    }
    'PASS wide character boundaries in both SSH drag directions'
}

function Test-SshTabCompletion {
    Focus-Terminal
    [TerminalWindowInput]::Text($handle, "printf 'COMPLETED<%s>\n' /dev/nul")
    $null = Wait-Text '/dev/nul\s*$'
    [TerminalWindowInput]::PressKeys($handle, 9)
    $null = Wait-For {
        if (!(Find-Control '终端' ([System.Windows.Automation.ControlType]::Document)).Current.HasKeyboardFocus) {
            throw 'Tab moved focus out of the SSH terminal'
        }
        (Read-Terminal) -match '/dev/null\s*$'
    } 'remote shell completed the file name'
    [TerminalWindowInput]::Enter($handle)
    $null = Wait-Text '(?m)^COMPLETED</dev/null>\s*$'
    Write-Output 'PASS SSH Tab completed the file name and kept terminal focus'
}

function Test-SshHistoryKeys {
    Send-Line 'saved=$(stty -g); stty -echo; printf "\033[?1049h\033[H%s" KEYS-READY; IFS= read -r keys; stty "$saved"; printf "\033[?1049l\nKEYS<"; printf %s "$keys" | od -An -tx1 | tr -d " \n"; printf ">\n"'
    $null = Wait-Text '\AKEYS-READY\s*$'
    if (Find-Control '终端历史位置' ([System.Windows.Automation.ControlType]::Slider)) { throw 'Shell history was exposed over the alternate screen' }
    [TerminalWindowInput]::PressKeys($handle, 9)
    [TerminalWindowInput]::Chord($handle, @(16,9))
    foreach ($key in @(36,35,33,34)) { [TerminalWindowInput]::Chord($handle, @(17,16,$key)) }
    [TerminalWindowInput]::Chord($handle, @(17,18,39))
    [TerminalWindowInput]::PressKeys($handle, @(115,13))
    $packet = (Wait-Text '(?m)^KEYS<([0-9a-f\s]*)>').Groups[1].Value -replace '\s'
    if ($packet -ne '091b5b5a1b5b313b36481b5b313b36461b5b353b367e1b5b363b367e1b5b313b37431b4f53') { throw "SSH key bytes: $packet" }
    Write-Output 'PASS SSH received Tab, Shift+Tab, modified Home, End, Page Up, Page Down, Ctrl+Alt+Right and F4'
}
