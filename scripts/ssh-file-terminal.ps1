function Return-ToFileRow([string]$Name, [bool]$Filtered) {
    [TerminalWindowInput]::Chord($handle, @(17,16,69))
    if ($Filtered) {
        Wait-Tab '远端文件面板'
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '1 / 38')) } 'one filtered report after switching tabs'
    }
    Wait-FileRow $Name
}

function Move-FileToTerminal([string]$Name, $Target, [switch]$Cancel) {
    $row = (Wait-For { Find-Button $Name } 'draggable file row').Current.BoundingRectangle
    $x = $Target.Left + $Target.Width / 2
    $y = $Target.Top + $Target.Height / 2
    Move-SplitItem ($row.Left + $row.Width / 2) ($row.Top + $row.Height / 2) $x $y -Cancel:$Cancel
}

function Test-EnterDirectory([string]$Directory, [string]$Selected) {
    [TerminalWindowInput]::Chord($handle, @(17,16,69))
    Focus-Terminal
    [TerminalWindowInput]::Text($handle, 'printf "STILL-%s\n" ')
    $null = Wait-Text 'STILL-%s\\n"\s*\z'
    Return-ToFileRow $Selected $false
    Invoke-Button '终端进入此目录'
    [TerminalWindowInput]::Chord($handle, @(17,16,69))
    Focus-Terminal
    Send-Line 'DRAFT'
    $null = Wait-Text '(?m)^STILL-DRAFT\r?$'
    Return-ToFileRow $Selected $false
    Invoke-Button '终端进入此目录'
    Focus-Terminal
    Send-Line 'printf "JUMP-%s\n" "$PWD"'
    $expected = "JUMP-$Directory" -replace '\s', ''
    $null = Wait-For { ((Read-Terminal) -replace '\s', '').Contains($expected) } 'one click changed the Shell directory before the next command'
    Send-Line 'cd ~ && printf "JUMP-%s\n" HOME'
    $null = Wait-Text '(?m)^JUMP-HOME\r?$'
    Return-ToFileRow $Selected $false
    Write-Output 'PASS the directory action left a draft intact and took the idle Shell to the selected directory in one click'
}

function Test-ReportedDirectory([string]$RemoteHome, [string]$Parent, [string]$Selected, [SshTestLink]$Link) {
    $toggle = '跟随终端目录'
    [TerminalWindowInput]::Chord($handle, @(17,16,69))
    Focus-Terminal
    # Report a stale directory first. Pass the encoded path as data, not the printf format.
    Send-Line ('cd -- "$HOME/{0}" && printf "\033]7;file://%s/gone\007OSC-%s\n" "${{PWD// /%20}}" READY' -f $Parent)
    $null = Wait-Text '(?m)^OSC-READY\s*$'
    Wait-DirectoryFollow $false
    Return-ToFileRow $Selected $false
    $width = Get-DockRange '远端文件面板宽度'
    $original = $width.Current.Value
    foreach ($size in $width.Current.Minimum,$original) {
        $width.SetValue($size)
        $null = Wait-For { $width.Current.Value -eq $size } 'file panel at requested width'
        $right = 0
        foreach ($action in '编辑远端路径',$toggle,'终端进入此目录','在独立 SFTP 中打开') {
            $rect = (Find-Button $action).Current.BoundingRectangle
            if ($rect.Width -le 0 -or $rect.Left -lt $right) { throw "Overlapping or missing file action '$action' at $size" }
            $right = $rect.Right
        }
    }
    # Resizing through the range control leaves focus on the divider.
    Click-VisibleButton $Selected
    Wait-FileRow $Selected
    [TerminalWindowInput]::Chord($handle, @(17,16,76))
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '路径不存在')) } 'stale shell directory reported'
    Wait-FileRow $Selected

    [TerminalWindowInput]::Chord($handle, @(17,16,69))
    Focus-Terminal
    # Run the bundled hook in a child shell only. Its first prompt must
    # replace the stale path without moving the file panel on its own.
    $hook = Join-Path $PSScriptRoot '../resources/ztermy.sh'
    # The first prompt runs after PROMPT_COMMAND. Avoid racing a second line of input
    # against the parent shell handing the terminal to the new interactive Bash.
    $init = [IO.File]::ReadAllText($hook) + "`ndeclare -F __ztermy_osc7 >/dev/null && PS1='DIR-READY>'`n"
    $source = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($init))
    $rc = "$Parent/.ztermy-test.bash"
    Invoke-FixtureCommand "umask 077 && printf '%s' '$source' | base64 -d > '$rc'"
    try {
        Send-Line 'HISTFILE=/dev/null bash --noprofile --rcfile ./.ztermy-test.bash -i; printf "DIR-%s\n" DONE'
        $null = Wait-Text '(?m)^DIR-READY>\s*\z'
    } finally {
        Invoke-FixtureCommand "rm -- '$rc'"
    }
    Return-ToFileRow $Selected $false
    [TerminalWindowInput]::Chord($handle, @(17,16,76))
    Wait-FileRow 'nightly'
    Confirm-RemoteDirectory "$RemoteHome/$Parent"
    Invoke-Button '后退'
    Wait-FileRow $Selected
    Test-FollowDirectory $Selected $Link

    [TerminalWindowInput]::Chord($handle, @(17,16,69))
    Focus-Terminal
    Send-Line 'exit'
    $null = Wait-Text '(?m)^DIR-DONE\r?$'
    Send-Line 'cd ~ && printf "\033]7;file://other.invalid/tmp\007OSC-%s\n" FOREIGN'
    $null = Wait-Text '(?m)^OSC-FOREIGN\s*$'
    Wait-DirectoryFollow $false
    Return-ToFileRow $Selected $false
    Write-Output 'PASS OSC 7 ignored a foreign host, kept the selected file on failure and restored it after a manual directory jump'
}

function Wait-DirectoryFollow([bool]$Enabled) {
    $null = Wait-For {
        $button = Find-Button '跟随终端目录'
        if (!$button -or !$button.Current.IsEnabled) { return $false }
        $toggle = $button.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
        ($toggle.Current.ToggleState -eq 'On') -eq $Enabled
    } "directory follow toggle set to $Enabled"
    if (Find-Button '终端目录选项') { throw 'Redundant directory menu is still visible' }
}

function Switch-DirectoryFollow([bool]$Enable) {
    Wait-DirectoryFollow (!$Enable)
    Click-VisibleButton '跟随终端目录'
    Wait-DirectoryFollow $Enable
}

function Test-FollowDirectory([string]$Selected, [SshTestLink]$Link) {
    # Each prompt comes after the Bash hook and only changes if the command succeeded.
    function Send-FollowStep([string]$Command, [string]$Prompt) {
        [TerminalWindowInput]::Chord($handle, @(17,16,69))
        Focus-Terminal
        [TerminalWindowInput]::TypeAndConfirm($handle, ('{0} && PS1="{1}>"' -f $Command,$Prompt))
        $null = Wait-Text "(?m)^$Prompt>\s*\z"
    }

    Switch-DirectoryFollow $true
    Wait-FileRow 'nightly'
    Invoke-Button '后退'
    Wait-FileRow $Selected
    Send-FollowStep ':' 'SAME'
    Return-ToFileRow $Selected $false

    Invoke-Button '收起文件'
    $null = Wait-For { !(Find-Button '上传') } 'file panel hidden'
    Focus-Terminal
    Send-Line 'cd .. && PS1="PARENT>"'
    $null = Wait-Text '(?m)^PARENT>\s*\z'
    Invoke-Button '远端文件'
    Wait-FileRow 'build outputs'
    Invoke-Button '后退'
    Wait-FileRow $Selected

    Edit-RemoteAddress
    Set-Field '远端路径' 'unfinished/path'
    Send-FollowStep 'cd "build outputs"' 'FIRST'
    $null = Wait-For { (Find-Button '编辑远端路径') -and (Find-Button 'nightly') } 'follow resumed after the address lost focus'
    Focus-Terminal
    Invoke-Button '后退'
    Wait-FileRow $Selected
    Send-FollowStep 'cd ..' 'LATEST'
    Return-ToFileRow 'build outputs' $false
    Invoke-Button '后退'
    Wait-FileRow $Selected

    [TerminalWindowInput]::Chord($handle, @(17,70))
    Wait-FileFilter
    Set-Field '筛选文件名' '汇总.log'
    $one = Named '1 / 38'
    $null = Wait-For { $window.FindFirst($tree::Descendants, $one) } 'one matching report'
    Send-FollowStep 'cd "build outputs"' 'FILTER'
    [TerminalWindowInput]::Chord($handle, @(17,16,69))
    Wait-FileFilter
    if (!$window.FindFirst($tree::Descendants, $one) -or !(Find-Button $Selected)) {
        throw 'A directory report disturbed the filtered list'
    }
    [TerminalWindowInput]::PressKeys($handle, @(27,27))
    Wait-FileRow 'nightly'
    Invoke-Button '后退'
    Wait-FileRow $Selected

    # Leave one directory read outstanding while the next prompt is in transit.
    # Back must return directly to the original list, skipping the late result.
    function Start-SlowFollow([string]$Command) {
        # Never match the previous prompt before the new command arrives.
        Send-FollowStep $Command ('SLOW-' + [guid]::NewGuid().ToString('N').Substring(0, 6))
        $Link.HoldReplies()
        $null = Wait-For { $Link.HoldingReply -and (Find-Button $Selected).Current.IsEnabled } 'directory read pending with the previous list still usable'
        Wait-DirectoryFollow $true
    }
    $Link.PacketDelayMs = 110
    try {
        Start-SlowFollow 'cd ..'
        $Link.ResumeReplies()
        Send-Line 'cd "build outputs" && PS1="FAST>"'
        $null = Wait-Text '(?m)^FAST>\s*\z'
        $null = Wait-For { (Find-Button 'nightly').Current.IsEnabled } 'latest directory won the delayed read'
        Focus-Terminal
        Invoke-Button '后退'
        Wait-FileRow $Selected
        Start-SlowFollow 'cd ..'
        # The SFTP reply is held until the menu takes focus.
        Open-FileRowMenu $Selected
        $Link.ResumeReplies()
        Wait-DirectoryFollow $true
        if (!(Find-Control '插入路径' ([System.Windows.Automation.ControlType]::MenuItem)) -or !(Find-Button $Selected)) {
            throw 'A late directory reply replaced the context menu target'
        }
        [TerminalWindowInput]::PressKeys($handle, 27)
        Wait-FileRow 'build outputs'
        Invoke-Button '后退'
        Wait-FileRow $Selected
        Start-SlowFollow 'cd "build outputs"'
        Return-ToFileRow $Selected $false
        [TerminalWindowInput]::Chord($handle, @(17,16,76))
        Switch-DirectoryFollow $false
    } finally {
        $Link.PacketDelayMs = 0
        $Link.ResumeReplies()
    }
    Wait-FileRow $Selected
    Send-FollowStep 'cd ..' 'OFF'
    Return-ToFileRow $Selected $false
    Write-Output 'PASS follow resumed after address blur and respected Back, shell focus, filter, row menu, superseded and cancelled reads'
}

function Open-FileRowMenu([string]$Name) {
    $row = (Find-Button $Name).Current.BoundingRectangle
    [TerminalWindowInput]::MovePointer($handle, ($row.Left + $row.Width / 2), ($row.Top + $row.Height / 2))
    [TerminalWindowInput]::RightClick()
    $null = Wait-For { Find-Control '插入路径' ([System.Windows.Automation.ControlType]::MenuItem) } 'file row menu'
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
            Open-FileRowMenu $name
            Click-VisibleControl (Find-Control '插入路径' ([System.Windows.Automation.ControlType]::MenuItem))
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
        Invoke-Button '终端进入此目录'
        [TerminalWindowInput]::Chord($handle, @(17,13))
        [TerminalWindowInput]::Chord($handle, @(17,16,69))
        Focus-Terminal
        Send-Line '7'
        $null = Wait-Text "(?m)^GOT-$mode-7\r?$"
        Return-ToFileRow $Name $false
    }
    Write-Output 'PASS plain input and the alternate screen received only typed text'
}
