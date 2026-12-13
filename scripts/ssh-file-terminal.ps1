function Return-ToFileRow([string]$Name, [bool]$Filtered) {
    [TerminalWindowInput]::Chord($handle, @(17,16,69))
    if ($Filtered) {
        Wait-Tab '远端文件面板'
        Wait-FileFilter
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '1 / 38')) } 'one filtered report after switching tabs'
        [TerminalWindowInput]::PressKeys($handle, 40)
    }
    Wait-FileRow $Name
}

function Move-FileToTerminal([string]$Name, $Target, [switch]$Cancel) {
    $row = (Wait-For { Find-Button $Name } 'draggable file row').Current.BoundingRectangle
    $x = $Target.Left + $Target.Width / 2
    $y = $Target.Top + $Target.Height / 2
    Move-SplitItem ($row.Left + $row.Width / 2) ($row.Top + $row.Height / 2) $x $y -Cancel:$Cancel
}

function Test-InsertDirectory([string]$Directory, [string]$Selected) {
    [TerminalWindowInput]::Chord($handle, @(17,16,69))
    Focus-Terminal
    [TerminalWindowInput]::Text($handle, 'builtin ')
    $null = Wait-Text 'builtin\s*\z'
    Return-ToFileRow $Selected $false
    Invoke-Button '插入 cd 命令'
    Focus-Terminal
    $draft = "builtin cd '$Directory'" -replace '\s', ''
    $null = Wait-For { ((Read-Terminal) -replace '\s', '').EndsWith($draft) } 'cd inserted after existing input without Enter'
    Send-Line ' && printf "JUMP-%s\n" "$PWD"'
    $expected = "JUMP-$Directory" -replace '\s', ''
    $null = Wait-For { ((Read-Terminal) -replace '\s', '').Contains($expected) } 'shell reached the requested directory after Enter'
    Send-Line 'cd ~ && printf "JUMP-%s\n" HOME'
    $null = Wait-Text '(?m)^JUMP-HOME\r?$'
    Return-ToFileRow $Selected $false
    Write-Output 'PASS inserted quoted cd preserved the draft, waited for Enter and changed only the attached Shell directory'
}

function Test-ReportedDirectory([string]$RemoteHome, [string]$Parent, [string]$Selected) {
    $jump = '定位终端目录'
    [TerminalWindowInput]::Chord($handle, @(17,16,69))
    Focus-Terminal
    # Report a stale directory first. Pass the encoded path as data, not the printf format.
    Send-Line ('cd -- "$HOME/{0}" && printf "\033]7;file://%s/gone\007" "${{PWD// /%20}}"' -f $Parent)
    $null = Wait-For { Find-Button $jump } 'OSC 7 enabled directory navigation'
    Return-ToFileRow $Selected $false
    if ((Find-Button '编辑远端路径').Current.BoundingRectangle.Right -gt (Find-Button $jump).Current.BoundingRectangle.Left) {
        throw 'Remote breadcrumb overlaps the terminal directory action'
    }
    Invoke-Button $jump
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '路径不存在')) } 'stale shell directory reported'
    Wait-FileRow $Selected

    [TerminalWindowInput]::Chord($handle, @(17,16,69))
    Focus-Terminal
    # Run the bundled hook in a child shell only. Its first prompt must
    # replace the stale path without moving the file panel on its own.
    $hook = Join-Path $PSScriptRoot '../resources/ztermy.bash'
    $source = [Convert]::ToBase64String([IO.File]::ReadAllBytes($hook))
    $rc = "$Parent/.ztermy-test.bash"
    Invoke-FixtureCommand "umask 077 && printf '%s' '$source' | base64 -d > '$rc'"
    try {
        Send-Line 'HISTFILE=/dev/null bash --noprofile --rcfile ./.ztermy-test.bash -i; printf "DIR-%s\n" DONE'
        Send-Line 'declare -F __ztermy_osc7 >/dev/null && printf "DIR-%s\n" READY'
        $null = Wait-Text '(?m)^DIR-READY\r?$'
    } finally {
        Invoke-FixtureCommand "rm -- '$rc'"
    }
    Return-ToFileRow $Selected $false
    [TerminalWindowInput]::Chord($handle, @(17,16,76))
    Wait-FileRow 'nightly'
    Confirm-RemoteDirectory "$RemoteHome/$Parent"
    Invoke-Button '后退'
    Wait-FileRow $Selected

    [TerminalWindowInput]::Chord($handle, @(17,16,69))
    Focus-Terminal
    Send-Line 'exit'
    $null = Wait-Text '(?m)^DIR-DONE\r?$'
    Send-Line 'cd ~ && printf "\033]7;file://other.invalid/tmp\007"'
    $null = Wait-For { !(Find-Button $jump) } 'another host invalidated the prior directory'
    Return-ToFileRow $Selected $false
    Write-Output 'PASS OSC 7 ignored a foreign host, kept the selected file on failure and restored it after a manual directory jump'
}

function Test-FileTerminal([string]$Path, [string]$Method) {
    $name = [IO.Path]::GetFileName($Path)
    $narrow = $Method -eq 'KEY'
    if (!$narrow) {
        $role = [System.Windows.Automation.ControlType]::Document
        $bounds = (Wait-For { Find-Control '终端' $role } 'terminal alongside files').Current.BoundingRectangle
    }
    [TerminalWindowInput]::Chord($handle, @(17,16,69))
    Focus-Terminal
    if ($narrow) {
        Wait-Tab '终端面板'
        if (!(Find-Tab '远端文件面板')) { throw 'Switching to the terminal closed the file panel' }
        # Returning without typing must not reapply the original terminal selection.
        Return-ToFileRow $name $true
        [TerminalWindowInput]::Chord($handle, @(17,16,69))
        Focus-Terminal
    } elseif (!(Find-Button $name) -or (Find-Control '终端' $role).Current.BoundingRectangle -ne $bounds) {
        throw 'Switching focus changed the wide file layout'
    }

    $prefix = "printf '$Method-%s\n' "
    [TerminalWindowInput]::Text($handle, $prefix)
    $null = Wait-For { ((Read-Terminal) -replace '\s', '').EndsWith(($prefix -replace '\s', '')) } 'unfinished printf command'
    Return-ToFileRow $name $narrow
    switch ($Method) {
        # Repeat Enter before releasing Ctrl. Focus has already moved to the shell.
        'KEY' { [TerminalWindowInput]::Chord($handle, @(17,13,13)) }
        'DROP' { Move-FileToTerminal $name $bounds }
        'MENU' {
            # Cancel over a valid target, then insert from the menu. Only one path should appear.
            Move-FileToTerminal $name $bounds -Cancel
            Wait-FileRow $name
            $row = (Find-Button $name).Current.BoundingRectangle
            [TerminalWindowInput]::MovePointer($handle, ($row.Left + $row.Width / 2), ($row.Top + $row.Height / 2))
            [TerminalWindowInput]::RightClick()
            Click-VisibleControl (Wait-For { Find-Control '插入路径' ([System.Windows.Automation.ControlType]::MenuItem) } 'insert path')
        }
    }
    Focus-Terminal
    if ($narrow) { Wait-Tab '终端面板' }
    # A trailing space would make 7 a separate printf argument. UIA breaks wrapped lines.
    [TerminalWindowInput]::Text($handle, '7')
    $draft = "$prefix'$Path'7" -replace '\s', ''
    $null = Wait-For { ((Read-Terminal) -replace '\s', '').EndsWith($draft) } "$Method left a quoted path at the cursor"
    [TerminalWindowInput]::Enter($handle)
    $expected = "$Method-$($Path)7" -replace '\s', ''
    $null = Wait-For { ((Read-Terminal) -replace '\s', '').Contains($expected) } "$Method single path argument"
    Return-ToFileRow $name $narrow
    Write-Output "PASS $Method quoted file path, no Enter or trailing space, Ctrl+Shift+E restored focus"
}

function Test-RejectedFilePath([string]$Name) {
    foreach ($mode in 'MAIN','ALT') {
        [TerminalWindowInput]::Chord($handle, @(17,16,69))
        Focus-Terminal
        $begin, $end = if ($mode -eq 'MAIN') { '\033[?2004l','' } else { '\033[?1049h\033[?2004h','\033[?2004l\033[?1049l' }
        Send-Line ('printf "{0}\r\nREAD-{1}\n"; IFS= read -r line; printf "{2}\r\nGOT-{1}-%s\n" "$line"' -f $begin,$mode,$end)
        $null = Wait-Text "(?m)^READ-$mode\r?$"
        Return-ToFileRow $Name $false
        [TerminalWindowInput]::Chord($handle, @(17,13))
        [TerminalWindowInput]::Chord($handle, @(17,16,69))
        Focus-Terminal
        Send-Line '7'
        $null = Wait-Text "(?m)^GOT-$mode-7\r?$"
        Return-ToFileRow $Name $false
    }
    Write-Output 'PASS plain input and the alternate screen received only typed text'
}
