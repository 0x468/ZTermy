function Test-VimPointer([string]$Directory) {
    $file = "$Directory/pointer.txt"
    Invoke-FixtureCommand "seq -f 'ROW-%03g abcdefghijklmnopqrstuvwxyz' 1 200 | sed '2s!abcdefghijklmnopqrstuvwxyz!/tmp/ztermy-mouse!' > $file"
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
        Send-Line "vi -N -u NONE -i NONE -n -c 'set mouse=a ttymouse=sgr mousetime=1 nowrap' -c 'nnoremap <C-LeftMouse> 2G0r!' -c 'nnoremap <RightMouse> 3G0r@' $file; printf 'VIM-%s\n' DONE"
        $null = Wait-Text '(?m)^ROW-001 abcdefghijklmnopqrstuvwxyz$'
        $pathCell = Point-At 2 12
        [TerminalWindowInput]::ControlClick($handle, $pathCell[0], $pathCell[1])
        $null = Wait-Text '(?m)^!OW-002 /tmp/ztermy-mouse$'
        [TerminalWindowInput]::RightClick()
        $null = Wait-Text '(?m)^@OW-003 abcdefghijklmnopqrstuvwxyz$'
        Focus-Terminal
        $original = "${cols}x${rows}"
        $bottom = 'ROW-{0:D3} ' -f ($rows - 1)
        $null = Wait-Text "(?m)^$bottom"
        [TerminalWindowInput]::ControlWheel($handle, [int]($bounds.Left + 24), [int]($bounds.Top + 24), 120)
        $null = Wait-For { $page = Read-Terminal; $page -match '\AROW-001 ' -and !$page.Contains($bottom) } 'Vim redrawing fewer rows without scrolling'
        Send-Line ':set columns? lines?'
        $zoomed = Wait-Text 'columns=(\d+)\s+lines=(\d+)'
        $cols = [int]$zoomed.Groups[1].Value
        $rows = [int]$zoomed.Groups[2].Value
        if ($cols -ge [int]$grid.Groups[2].Value -or $rows -ge [int]$grid.Groups[1].Value) { throw "Vim reported ${cols}x${rows} after enlarging $original" }
        [TerminalWindowInput]::Enter($handle)
        $null = Wait-Text '\AROW-001 '
        $a = Point-At 7 14
        $b = Point-At 9 17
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
        [TerminalWindowInput]::Chord($handle, [int[]](17,48))
        $null = Wait-For { ((Read-Terminal) -split "`n").Count -eq [int]$grid.Groups[1].Value } 'redrawn scrollback at the original height'
        Send-Line 'printf "RESET-%s\n" "$(stty size)"'
        $reset = Wait-Text '(?m)^RESET-(\d+) (\d+)\s*$'
        $reported = "$($reset.Groups[2])x$($reset.Groups[1])"
        if ($reported -ne $original) { throw "Ctrl+0 restored $reported, expected $original" }
        Write-Output "PASS Vim Ctrl+wheel $original to ${cols}x${rows}, click 7:14, drag 9:17, scroll to $($vimTop.Groups[1]); less scroll to $($lessTop.Groups[1]); Ctrl+0 restored $original"
    } finally {
        Invoke-FixtureCommand "rm -- $file"
    }
}

function Test-VimFocus([string]$Directory) {
    $file = "$Directory/focus.txt"
    $away = "$Directory/last-focus-loss.txt"
    Invoke-FixtureCommand "printf 'FIRST\n' > $file && touch -t 202501010000 -- $file"
    try {
        Send-Line "vi -N -u NONE -i NONE -n -c 'set autoread' -c 'autocmd FocusGained * .checktime' -c 'autocmd FocusLost * silent write! $away' $file; printf 'FOCUS-%s\n' DONE"
        $null = Wait-Text '(?m)^FIRST\s*$'
        Invoke-Button '新建标签页'
        $null = Wait-For { Find-Button '连接' } 'another tab owns keyboard input'
        Invoke-FixtureCommand "printf 'CHANGED-WHILE-IN-ANOTHER-TAB\n' > $file && touch -t 202501010001 -- $file"
        Invoke-Button '关闭标签页'
        $null = Wait-Text '(?m)^CHANGED-WHILE-IN-ANOTHER-TAB\s*$'

        $native = $window.GetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern)
        $native.SetWindowVisualState([System.Windows.Automation.WindowVisualState]::Minimized)
        $null = Wait-For { [TerminalWindowInput]::GetForegroundWindow() -ne $handle } 'terminal window deactivated'
        $null = Wait-For { (Invoke-FixtureCommand "test ! -f $away || cat -- $away") -eq 'CHANGED-WHILE-IN-ANOTHER-TAB' } 'Vim observing focus loss while still minimized'
        Invoke-FixtureCommand "printf 'CHANGED-WHILE-MINIMIZED\n' > $file"
        $native.SetWindowVisualState([System.Windows.Automation.WindowVisualState]::Normal)
        $null = Wait-For { [TerminalWindowInput]::GetForegroundWindow() -eq $handle } 'terminal window active again'
        $null = Wait-Text '(?m)^CHANGED-WHILE-MINIMIZED\s*$'
        Send-Line ':q'
        $null = Wait-Text '(?m)^FOCUS-DONE\s*$'
        Write-Output 'PASS Vim reread externally changed files after switching tabs and restoring the window, without typing in the editor'
    } finally {
        Invoke-FixtureCommand "rm -f -- $file $away"
    }
}
