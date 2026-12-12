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

function Test-SshHistoryKeys {
    Send-Line 'saved=$(stty -g); stty -echo; printf "\033[?1049h\033[H%s" KEYS-READY; IFS= read -r keys; stty "$saved"; printf "\033[?1049l\nKEYS<"; printf %s "$keys" | od -An -tx1 | tr -d " \n"; printf ">\n"'
    $null = Wait-Text '\AKEYS-READY\s*$'
    if (Find-Control '终端历史位置' ([System.Windows.Automation.ControlType]::Slider)) { throw 'Shell history was exposed over the alternate screen' }
    foreach ($key in @(36,35,33,34)) { [TerminalWindowInput]::Chord($handle, @(17,16,$key)) }
    [TerminalWindowInput]::Chord($handle, @(17,18,39))
    [TerminalWindowInput]::PressKeys($handle, 13)
    $packet = (Wait-Text '(?m)^KEYS<([0-9a-f\s]*)>').Groups[1].Value -replace '\s'
    if ($packet -ne '1b5b313b36481b5b313b36461b5b353b367e1b5b363b367e1b5b313b3743') { throw "SSH navigation key bytes: $packet" }
    Write-Output 'PASS single SSH pane received modified Home, End, Page Up, Page Down and Ctrl+Alt+Right'
}
