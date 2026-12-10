function Test-VimPointer([string]$Directory) {
    $file = "$Directory/pointer.txt"
    Invoke-FixtureCommand "seq -f 'ROW-%03g abcdefghijklmnopqrstuvwxyz' 1 200 > $file"
    try {
        Send-Line 'printf "GRID-%s\n" "$(stty size)"'
        $grid = Wait-Text '(?m)^GRID-(\d+) (\d+)\s*$'
        $rows = [int]$grid.Groups[1].Value
        $cols = [int]$grid.Groups[2].Value
        $bounds = $window.FindFirst($tree::Descendants, (Named '终端')).Current.BoundingRectangle
        $pad = 10 * [TerminalWindowInput]::GetDpiForWindow($handle) / 96
        function Point-At([int]$Row, [int]$Col) {
            @([int]($bounds.Left + $pad + ($Col - 0.5) * ($bounds.Width - 2 * $pad) / $cols),
              [int]($bounds.Top + $pad + ($Row - 0.5) * ($bounds.Height - 2 * $pad) / $rows))
        }
        $a = Point-At 7 14
        $b = Point-At 9 17
        Send-Line "vi -N -u NONE -i NONE -n -c 'set mouse=a ttymouse=sgr mousetime=1 nowrap' $file; printf 'VIM-%s\n' DONE"
        $null = Wait-Text '(?m)^ROW-001 abcdefghijklmnopqrstuvwxyz$'
        [TerminalWindowInput]::Pointer($handle, 0x0200, $a[0], $a[1], 0)
        [TerminalWindowInput]::Pointer($handle, 0x0201, $a[0], $a[1], 1)
        [TerminalWindowInput]::Pointer($handle, 0x0202, $a[0], $a[1], 0)
        [TerminalWindowInput]::Text($handle, 'r!')
        $edit = Wait-Text '(?m)^(?:!OW-\d+ [a-z]+|ROW-\d+ [a-z]*![a-z]*)$'
        if ($edit.Value.Trim() -ne 'ROW-007 abcde!ghijklmnopqrstuvwxyz') {
            throw "Vim edited the wrong cell after clicking row 7, column 14: $($edit.Value.Trim())"
        }

        [TerminalWindowInput]::Pointer($handle, 0x0201, $a[0], $a[1], 1)
        [TerminalWindowInput]::Pointer($handle, 0x0200, $b[0], $b[1], 1)
        [TerminalWindowInput]::Pointer($handle, 0x0202, $b[0], $b[1], 0)
        [TerminalWindowInput]::Text($handle, 'd')
        $null = Wait-Text '(?m)^ROW-007 abcdejklmnopqrstuvwxyz\r?\nROW-010 '
        [TerminalWindowInput]::Pointer($handle, 0x020A, $b[0], $b[1], (-120 -shl 16))
        $vimTop = Wait-Text '\AROW-(?!001)(\d+) '
        Send-Line ':q!'
        $null = Wait-Text '(?m)^VIM-DONE\s*$'
        Send-Line "LESS= LESSHISTFILE=- less $file; printf 'LESS-%s\n' DONE"
        $null = Wait-Text '\AROW-001 '
        [TerminalWindowInput]::Pointer($handle, 0x020A, $a[0], $a[1], (-120 -shl 16))
        $lessTop = Wait-Text '\AROW-(?!001)(\d+) '
        [TerminalWindowInput]::Text($handle, 'q')
        $null = Wait-Text '(?m)^LESS-DONE\s*$'
        Send-Line "seq -f 'SCROLL-%03g' 1 100"
        $null = Wait-Text '(?m)^SCROLL-100\s*$'
        [TerminalWindowInput]::Pointer($handle, 0x020A, $a[0], $a[1], (960 -shl 16))
        $null = Wait-For {
            $screen = Read-Terminal
            $screen -match '(?m)^SCROLL-\d+' -and $screen -notmatch '(?m)^SCROLL-100'
        } 'normal shell history after both programs exited'
        Write-Output "PASS Vim click at 7:14, drag to 9:17, scroll to row $($vimTop.Groups[1]); less scroll to row $($lessTop.Groups[1]); shell history ($cols x $rows)"
    } finally {
        Invoke-FixtureCommand "rm -- $file"
    }
}
