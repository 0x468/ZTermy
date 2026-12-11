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
