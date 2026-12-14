. (Join-Path $PSScriptRoot 'ssh-file-resize.ps1')
. (Join-Path $PSScriptRoot 'ssh-file-breadcrumbs.ps1')
. (Join-Path $PSScriptRoot 'ssh-file-terminal.ps1')

function Wait-RemoteAddress {
    Wait-For {
        $field = Find-Control '远端路径' ([System.Windows.Automation.ControlType]::Edit)
        if ($field -and $field.Current.HasKeyboardFocus) { $field }
    } 'focused remote address'
}

function Edit-RemoteAddress {
    [TerminalWindowInput]::Chord($handle, [int[]](17,76))
    $null = Wait-RemoteAddress
}

function Wait-AddressSelection([string]$Expected) {
    $field = Wait-RemoteAddress
    $pattern = $field.GetCurrentPattern([Windows.Automation.TextPattern]::Pattern)
    $null = Wait-For {
        $selection = $pattern.GetSelection()
        $selection.Length -eq 1 -and $selection[0].GetText(-1) -ceq $Expected
    } 'selected text in the remote address'
}

function Submit-RemoteAddress([string]$Path) {
    Set-Field '远端路径' $Path
    [TerminalWindowInput]::PressKeys($handle, 13)
}

function Wait-FileRow([string]$Name) {
    Wait-PanelButton $Name -Focused
}

function Test-ParentPosition([string]$ParentButton) {
    [TerminalWindowInput]::PressKeys($handle, 35)
    Wait-FileRow 'row-59'
    [TerminalWindowInput]::PressKeys($handle, @(38,38,38,38,38))
    Wait-FileRow 'row-54'
    $top = (Find-Button 'row-54').Current.BoundingRectangle.Top
    foreach ($keyboard in $true,$false) {
        [TerminalWindowInput]::Enter($handle)
        $null = Wait-For { Find-Button 'inside.log' } 'inside the short child listing'
        if ($keyboard) { [TerminalWindowInput]::Chord($handle, @(18,38)) }
        else { Invoke-ButtonDoubleClick $ParentButton }
        Wait-FileRow 'row-54'
        $returned = (Find-Button 'row-54').Current.BoundingRectangle.Top
        if ($returned -ne $top) { throw "$ParentButton moved row-54 from $top to $returned" }
    }
    Write-Output "PASS $ParentButton kept row-54 at $top after Alt+Up and double-click"
}

function Test-FileHistoryPosition {
    [TerminalWindowInput]::PressKeys($handle, @(38,38,38,38,38))
    $name = 'part-31.log'
    Wait-FileRow $name
    $before = (Find-Button $name).Current.BoundingRectangle.Top
    $bar = (Find-Button '编辑远端路径').Current.BoundingRectangle
    # WM_XBUTTONDOWN / WM_XBUTTONUP over the remote address bar.
    foreach ($side in 1,2) {
        $button = $side -shl 16
        [TerminalWindowInput]::Pointer($handle, 0x020B, $bar.X+10, $bar.Y+6, ($button -bor ($side -shl 5)))
        [TerminalWindowInput]::Pointer($handle, 0x020C, $bar.X+10, $bar.Y+6, $button)
        if ($side -eq 1) { Wait-FileRow 'build outputs' } else { Wait-FileRow $name }
    }
    $after = (Find-Button $name).Current.BoundingRectangle.Top
    if ($after -ne $before) { throw "History moved $name from $before to $after in the same viewport" }
    Write-Output "PASS mouse Back and Forward kept $name at the same height in the list"
}

function Test-FileListResize($Wide, [string]$Last, [string]$Previous) {
    [TerminalWindowInput]::PressKeys($handle, 35)
    Wait-FileRow $Last
    Open-FileMenu
    [TerminalWindowInput]::Resize($handle, $Wide.Width, 420)
    $null = Wait-For {
        $row = Find-Button $Last
        if ($row -and $row.Current.HasKeyboardFocus) {
            $rect = $row.Current.BoundingRectangle
            [TerminalWindowInput]::Contains($handle, $rect.Left, $rect.Top, $rect.Width, $rect.Height)
        }
    } 'resizing dismisses the menu and restores the last row inside the shorter file list'
    [TerminalWindowInput]::PressKeys($handle, 38)
    Wait-FileRow $Previous
    [TerminalWindowInput]::Resize($handle, $Wide.Width, $Wide.Height)
    $null = Wait-For { $window.Current.BoundingRectangle.Height -eq $Wide.Height -and (Find-Button $Previous).Current.HasKeyboardFocus } 'restored height with focused file row'
}

function Wait-FileFilter {
    $null = Wait-For {
        $field = Find-Control '筛选文件名' ([System.Windows.Automation.ControlType]::Edit)
        $field -and $field.Current.HasKeyboardFocus
    } 'focused file name filter'
}

function Open-FileMenu([string]$Name) {
    if ($Name) {
        Invoke-ControlRightClick (Find-Button $Name)
    } else {
        [TerminalWindowInput]::Chord($handle, @(16,121))
    }
    $null = Wait-For {
        Find-Control '复制路径' ([System.Windows.Automation.ControlType]::MenuItem)
    } 'file context menu'
}

function Test-FileFilter([string]$LocalPath, [string]$ReportPath, [string]$Sample, [SshTestLink]$Link) {
    $Report = [IO.Path]::GetFileName($ReportPath)
    [TerminalWindowInput]::PressKeys($handle, 36)
    Wait-FileRow 'part-00.log'
    Scroll-PastRow 'part-00.log'
    [TerminalWindowInput]::PressKeys($handle, 13)
    [TerminalWindowInput]::Chord($handle, @(17,70))
    Wait-FileFilter
    [TerminalWindowInput]::PressKeys($handle, 27)
    Wait-FileRow 'part-00.log'
    [TerminalWindowInput]::PressKeys($handle, 35)
    Wait-FileRow 'z-last.log'
    [TerminalWindowInput]::PressKeys($handle, 38)
    Wait-FileRow $Report
    [TerminalWindowInput]::Chord($handle, @(17,70))
    Wait-FileFilter
    [TerminalWindowInput]::Text($handle, 'no-such-file')
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '没有匹配的文件')) } 'no matching files'
    if (Find-Button '远端上级目录') { throw 'The parent row leaked into the search results' }
    [TerminalWindowInput]::PressKeys($handle, @(13,27))
    $null = Wait-For { Find-Button $Report } 'Escape clears the filter and reveals the original item'
    Wait-FileFilter
    [TerminalWindowInput]::PressKeys($handle, 27)
    Wait-FileRow $Report
    [TerminalWindowInput]::Chord($handle, @(17,70))
    Wait-FileFilter
    [TerminalWindowInput]::Text($handle, 'PART-1')
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '10 / 38')) } 'ten of thirty-eight entries'
    Click-VisibleButton '远端按名称排序'
    Wait-FileFilter
    [TerminalWindowInput]::PressKeys($handle, 40)
    Wait-FileRow 'part-19.log'
    [TerminalWindowInput]::PressKeys($handle, 40)
    Wait-FileRow 'part-18.log'
    $Link.HoldReplies()
    try {
        Invoke-Button '刷新'
        $null = Wait-For { $Link.HoldingReply } 'filtered listing reply held'
        [TerminalWindowInput]::Chord($handle, @(17,16,84))
        Wait-Tab '新建连接'
        [TerminalWindowInput]::Chord($handle, @(17,16,87))
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '读取中…')) } 'return to the pending filtered listing'
    } finally { $Link.ResumeReplies() }
    Wait-FileRow 'part-18.log'
    Click-VisibleButton '远端按名称排序'
    Wait-FileRow 'part-18.log'
    [TerminalWindowInput]::PressKeys($handle, 36)
    Wait-FileRow 'part-10.log'
    [TerminalWindowInput]::PressKeys($handle, 34)
    $null = Wait-For {
        $element::FocusedElement.Current.Name -match '^part-1[2-9]\.log$'
    } 'Page Down moves several rows within the filtered files'
    [TerminalWindowInput]::PressKeys($handle, 33)
    Wait-FileRow 'part-10.log'
    [TerminalWindowInput]::PressKeys($handle, 40)
    Wait-FileRow 'part-11.log'
    Open-FileMenu 'part-10.log'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Wait-FileRow 'part-10.log'
    Open-FileMenu
    [TerminalWindowInput]::PressKeys($handle, 27)
    Wait-FileRow 'part-10.log'
    [TerminalWindowInput]::Chord($handle, @(17,70))
    Wait-FileFilter
    [TerminalWindowInput]::Text($handle, '汇总.LOG')
    $null = Wait-For { (Find-Button $Report) -and !(Find-Button 'part-11.log') } 'new filter replacing the prior query'
    Invoke-ButtonDoubleClick $Report
    Complete-FilePicker $LocalPath -Save
    $null = Wait-For { [IO.File]::Exists($LocalPath) -and [IO.File]::ReadAllText($LocalPath) -ceq $Sample } 'content of the filtered report'
    Wait-FileRow $Report
    Test-FileTerminal $ReportPath 'KEY'
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { !(Find-Control '筛选文件名' ([System.Windows.Automation.ControlType]::Edit)) } 'return to unfiltered files'
    Wait-FileRow $Report
    'PASS empty result, filter reset, keyboard row mapping, exact filtered download and focus after clearing'
}

function Confirm-RemoteDirectory([string]$Path) {
    Wait-PanelButton '编辑远端路径'
    Invoke-Button '编辑远端路径'
    $address = Wait-RemoteAddress
    $value = $address.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value
    if ($value -cne $Path) { throw "Expected remote directory '$Path', got '$value'" }
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { Find-Button '编辑远端路径' } 'return to remote breadcrumbs'
}

function Test-FileLinks([string]$RemoteHome, [string]$Directory, [string]$StagePath, [SshTestLink]$Link) {
    $root = "$Directory/links"
    $latest = 'latest 日志.log'
    $local = Join-Path $StagePath $latest
    $prepare = @'
umask 077 && mkdir -p '{0}/release' && cd '{0}' && old=$(printf 'old-\377.log') && printf FIRST > "release/$old" && printf NEXT > release/new.log && ln -s release current && ln -s "current/$old" '{1}' && ln -s missing broken && mkfifo queue && ln -s queue queue-link
'@
    try {
        Invoke-FixtureCommand ($prepare -f $root,$latest)
        Invoke-Button '远端文件'
        Edit-RemoteAddress
        Submit-RemoteAddress "~/$root"
        Wait-FileRow 'release'
        Invoke-Button 'current · 符号链接'
        Wait-FileRow 'new.log'
        Confirm-RemoteDirectory "$RemoteHome/$root/release"
        Invoke-Button '后退'
        Wait-FileRow 'current · 符号链接'
        Invoke-FixtureCommand ("mv -- '{0}/release' '{0}/parked'" -f $root)
        Invoke-Button '刷新'
        $null = Wait-For { Find-Button 'parked' } 'renamed directory after refreshing'
        Wait-FileRow 'current · 符号链接'
        Invoke-Button '前进'
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '路径不存在')) } 'missing forward destination'
        Wait-FileRow 'current · 符号链接'
        Invoke-FixtureCommand ("mv -- '{0}/parked' '{0}/release'" -f $root)
        Invoke-Button '前进'
        Wait-FileRow 'new.log'
        Write-Output 'PASS Back restores the link, refresh preserves Forward, and a missing directory can be retried'
        [TerminalWindowInput]::Chord($handle, @(18,38))
        Wait-FileRow 'release'

        Invoke-Button 'broken · 符号链接'
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '链接目标不存在')) } 'missing link target'
        Wait-FileRow 'broken · 符号链接'
        Invoke-FixtureCommand ("ln -s release '{0}/missing'" -f $root)
        [TerminalWindowInput]::PressKeys($handle, 13)
        Wait-FileRow 'new.log'
        [TerminalWindowInput]::Chord($handle, @(18,38))
        Wait-FileRow 'release'
        Invoke-Button 'queue-link · 符号链接'
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '目标不是目录或普通文件')) } 'link to a named pipe'

        $wide = $window.Current.BoundingRectangle
        [TerminalWindowInput]::Resize($handle, 540, 510)
        Invoke-Button "$latest · 符号链接"
        $null = Wait-For { Find-FilePicker } 'file link opens Save As'
        Invoke-FixtureCommand ("ln -sfn release/new.log '{0}/{1}'" -f $root,$latest)
        Complete-FilePicker $local -Save -ExpectedName $latest
        $null = Wait-For { [IO.File]::Exists($local) -and [IO.File]::ReadAllText($local) -ceq 'FIRST' } 'download of the originally resolved file'
        Wait-FileRow "$latest · 符号链接"

        $Link.HoldReplies()
        try {
            [TerminalWindowInput]::PressKeys($handle, 13)
            $null = Wait-For { $Link.HoldingReply -and $window.FindFirst($tree::Descendants, (Named '读取中…')) } 'held file link resolution'
            [TerminalWindowInput]::PressKeys($handle, 27)
            Invoke-Button '远端文件'
            Wait-FileRow "$latest · 符号链接"
        } finally { $Link.ResumeReplies() }
        Edit-RemoteAddress
        Submit-RemoteAddress '~'
        $null = Wait-For { Find-Button $Directory } 'account home before removing the link fixture'
        [TerminalWindowInput]::PressKeys($handle, 27)
        Focus-Terminal
        Send-Line 'printf "LINKS-%s\n" DONE'
        $null = Wait-Text '(?m)^LINKS-DONE\s*$'
        if (Find-FilePicker) { throw 'A dismissed file link opened Save As over the Shell' }
        [TerminalWindowInput]::Resize($handle, [int]$wide.Width, [int]$wide.Height)
        Write-Output 'PASS directory link, repaired target, FIFO, original bytes and suggested name after rotation, Shell input after dismissing a delayed link'
    } finally {
        [IO.File]::Delete($local)
        Invoke-FixtureCommand ("find '{0}' -depth -delete" -f $root)
    }
}

function Wait-ExposedTerminal {
    # Keyboard focus returns before the outgoing file panel stops covering the terminal.
    Wait-For {
        $rect = (Find-Control '终端' ([System.Windows.Automation.ControlType]::Document)).Current.BoundingRectangle
        $close = Find-Button '关闭远端文件面板'
        if ($rect -and (!$close -or !$rect.IntersectsWith($close.Current.BoundingRectangle))) { $rect }
    } 'terminal output clear of the file panel'
}

function Invoke-OutputPath {
    $bounds = Wait-ExposedTerminal
    $pad = 10 * [TerminalWindowInput]::GetDpiForWindow($handle) / 96
    [TerminalWindowInput]::ControlClick($handle, [int]($bounds.Left + 3 * $pad), [int]($bounds.Top + $pad + 4))
}

function Test-FileNavigation([string]$RemoteHome, [string]$Directory, [string]$StagePath, [SshTestLink]$Link) {
    $root = "$Directory/build outputs"
    $logs = "$root/nightly"
    $report = 'report windows-x64-nightly-2026-12-12-汇总.log'
    $last = 'z-last.log'
    $local = Join-Path $StagePath 'navigation-download.log'
    $sample = 'ztermy-remote-file-49'
    $prepare = @'
umask 077 && mkdir -p '{0}' && for n in $(seq -w 0 35); do touch '{0}'/part-$n.log; done && printf '%s' '{3}' > '{0}/{1}' && touch '{0}/{2}'
'@
    try {
        Invoke-FixtureCommand ($prepare -f $logs,$report,$last,$sample)
        $wide = $window.Current.BoundingRectangle
        $pad = 10 * [TerminalWindowInput]::GetDpiForWindow($handle) / 96
        $document = Find-Control '终端' ([System.Windows.Automation.ControlType]::Document)
        $bounds = $document.Current.BoundingRectangle
        Send-Line ('printf "\033[2J\033[H%s\n" "~/{0}"' -f $Directory)
        $null = Wait-Text ("\A~/" + [regex]::Escape($Directory))
        [TerminalWindowInput]::ControlClick($handle, [int]($bounds.Left + $pad + 2), [int]($bounds.Top + $pad + 4))
        Wait-FileRow 'build outputs'
        [TerminalWindowInput]::PressKeys($handle, 38)
        Wait-FileRow '远端上级目录'
        [TerminalWindowInput]::PressKeys($handle, 40)
        Wait-FileRow 'build outputs'
        Invoke-Button 'build outputs'
        Wait-FileRow 'nightly'
        Invoke-ButtonDoubleClick 'nightly'
        Wait-FileRow 'part-00.log'
        Invoke-Button '远端按名称排序'
        Wait-FileRow $last
        Invoke-FileSort '远端' '大小'
        Wait-FileRow $report
        Invoke-Button '远端按名称排序'
        Wait-FileRow 'part-00.log'
        Click-VisibleButton 'part-01.log'
        Wait-FileRow 'part-01.log'
        Click-VisibleButton '远端上级目录'
        Wait-FileRow '远端上级目录'
        [TerminalWindowInput]::PressKeys($handle, 40)
        Wait-FileRow 'part-00.log'
        [TerminalWindowInput]::PressKeys($handle, 40)
        Wait-FileRow 'part-01.log'
        Invoke-ButtonDoubleClick '远端上级目录'
        Wait-FileRow 'nightly'
        [TerminalWindowInput]::Chord($handle, @(18,37))
        Wait-FileRow 'part-01.log'
        Write-Output 'PASS Invoke, double-click, .. and Back restored the selected file'
        [TerminalWindowInput]::Chord($handle, @(18,37))
        Wait-FileRow 'nightly'
        (Find-Control '终端' ([System.Windows.Automation.ControlType]::Document)).SetFocus()
        Focus-Terminal
        [TerminalWindowInput]::Chord($handle, @(18,37))
        [TerminalWindowInput]::Chord($handle, [int[]](17,76))
        $null = Wait-For { (Read-Terminal) -notmatch [regex]::Escape("~/$Directory") } 'Ctrl+L cleared the path from the Shell'
        Send-Line 'printf "NAV-FOCUS-%s\n" SHELL'
        $null = Wait-Text '(?m)^NAV-FOCUS-SHELL\s*$'
        Test-FilePanelResize $wide 'nightly' $Link
        Open-NarrowFilePanel 'nightly'
        [TerminalWindowInput]::Chord($handle, @(18,37))
        Wait-FileRow 'build outputs'
        [TerminalWindowInput]::PressKeys($handle, 27)
        Focus-Terminal
        Send-Line ('printf "\033[2J\033[H%s\n" "$HOME/{0}"/report*' -f $logs)
        $null = Wait-For { (Read-Terminal).Replace("`n", '').StartsWith("$RemoteHome/$logs/$report") } 'wrapped report path in the narrow SSH terminal'
        $bounds = Wait-ExposedTerminal
        [TerminalWindowInput]::MovePointer($handle, [int]($bounds.Left + $pad + 2), [int]($bounds.Top + $pad + 4))
        foreach ($click in 1..3) {
            [TerminalWindowInput]::LeftButton($true)
            [TerminalWindowInput]::LeftButton($false)
        }
        [TerminalWindowInput]::Chord($handle, [int[]](17,16,69))
        Wait-FileRow $report
        if ((Find-Button '前进').Current.IsEnabled) { throw 'Opening a different directory kept the old forward destination' }
        $reportPath = "$RemoteHome/$logs/$report"
        Test-FileFilter $local $reportPath $sample $Link
        $Link.HoldReplies()
        try {
            [TerminalWindowInput]::Chord($handle, @(18,37))
            $null = Wait-For { $Link.HoldingReply -and $window.FindFirst($tree::Descendants, (Named '读取中…')) } 'Back awaiting the directory listing'
            [TerminalWindowInput]::PressKeys($handle, 27)
            Invoke-Button '远端文件'
            Wait-FileRow $report
        } finally { $Link.ResumeReplies() }
        [TerminalWindowInput]::Chord($handle, @(18,37))
        Wait-FileRow 'build outputs'
        [TerminalWindowInput]::Chord($handle, @(18,39))
        Wait-FileRow $report
        Write-Output 'PASS Shell keeps Alt+Left, output navigation replaces Forward, cancelled Back retries and Forward restores the downloaded report'
        [TerminalWindowInput]::Resize($handle, [int]$wide.Width, [int]$wide.Height)
        Test-FileListResize $wide $last $report
        Test-EnterDirectory "$RemoteHome/$logs" $report
        Test-ReportedDirectory $RemoteHome $root $report $Link
        Test-FileTerminal $reportPath 'DROP'
        Test-FileTerminal $reportPath 'MENU'
        Test-RejectedFilePath $report
        Test-FileHistoryPosition
        [TerminalWindowInput]::PressKeys($handle, 35)
        Wait-FileRow $last
        Invoke-FileSort '远端' '大小'
        Wait-FileRow $last
        Edit-RemoteAddress
        $Link.HoldReplies()
        try {
            Submit-RemoteAddress $report
            Wait-FileRow $report
        } finally { $Link.ResumeReplies() }
        Invoke-Button '远端按名称排序'
        Wait-FileRow $report
        Test-FileBreadcrumbs "$RemoteHome/$Directory" $report
        Test-ChildDirectories "$RemoteHome/$root" $report $Link
        Edit-RemoteAddress
        $Link.HoldReplies()
        try {
            Submit-RemoteAddress '..'
            $null = Wait-For { $Link.HoldingReply -and $window.FindFirst($tree::Descendants, (Named '读取中…')) } 'server reply held during SFTP navigation'
            [TerminalWindowInput]::PressKeys($handle, 27)
            Wait-FileRow $report
        } finally { $Link.ResumeReplies() }
        Edit-RemoteAddress
        Submit-RemoteAddress '../missing folder'
        $null = Wait-For {
            $edit = Find-Control '远端路径' ([System.Windows.Automation.ControlType]::Edit)
            $edit -and $edit.Current.HasKeyboardFocus -and $edit.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value -ceq '../missing folder' -and
                $window.FindFirst($tree::Descendants, (Named '路径不存在'))
        } 'failed address retained next to the original listing'
        [TerminalWindowInput]::PressKeys($handle, 27)
        Wait-FileRow $report
        [TerminalWindowInput]::Chord($handle, [int[]](18,38))
        Wait-FileRow 'nightly'

        [TerminalWindowInput]::Resize($handle, 540, 510)
        $null = Wait-For { !(Find-Control '终端' ([System.Windows.Automation.ControlType]::Document)) } 'file-only narrow window'
        [TerminalWindowInput]::PressKeys($handle, 27)
        Focus-Terminal
        Send-Line ('printf "\033[2J\033[H''%s''\n" "$HOME/{0}"/report*' -f $logs)
        $null = Wait-For { (Read-Terminal).Replace("`n", '').StartsWith("'$reportPath'") } 'quoted report across wrapped rows'
        # Click inside the first word. Splitting at the first space would look for a nonexistent "build".
        Invoke-OutputPath
        Wait-FileRow $report
        [TerminalWindowInput]::Chord($handle, @(18,37))
        Wait-FileRow 'nightly'
        Write-Output 'PASS Ctrl+click followed a quoted, wrapped report path with spaces and Back restored its parent'
        . (Join-Path $PSScriptRoot 'sftp-edit.ps1')
        . (Join-Path $PSScriptRoot 'ssh-diagnostic.ps1')
        Test-DiagnosticEditor $logs $report $Link $wide

        Edit-RemoteAddress
        $draft = "nightly/$report-"
        Set-Field '远端路径' $draft
        $null = Wait-For { (Read-Field '远端路径') -ceq $draft } 'draft before opening a new tab'
        [TerminalWindowInput]::PressKeys($handle, 35)
        [TerminalWindowInput]::Chord($handle, @(16,37))
        # UIA Invoke can overtake the injected Shift+Left. Observe the selection first.
        Wait-AddressSelection '-'
        Invoke-Button '新建标签页'
        Wait-Tab '新建连接'
        $null = Wait-For { Find-Button '连接' } 'SSH form on the new tab'
        Invoke-Button '关闭标签页'
        Wait-AddressSelection '-'
        [TerminalWindowInput]::PressKeys($handle, 46)
        $null = Wait-For { (Read-Field '远端路径') -ceq "nightly/$report" } 'Delete removed only the selected suffix after switching tabs'
        [TerminalWindowInput]::Enter($handle)
        Wait-FileRow $report
        Edit-RemoteAddress
        Submit-RemoteAddress '/'
        $null = Wait-For { (Find-Button '子目录 · /').Current.IsEnabled -and !(Find-Button '远端上级目录') } 'remote root without a parent'
        Confirm-RemoteDirectory '/'
        Edit-RemoteAddress
        Submit-RemoteAddress '~'
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named "远端目录 · $RemoteHome")) } 'current account home'
        Confirm-RemoteDirectory $RemoteHome
        [TerminalWindowInput]::PressKeys($handle, 27)
        $null = Wait-For { $doc = Find-Control '终端' ([System.Windows.Automation.ControlType]::Document); $doc -and $doc.Current.HasKeyboardFocus } 'Escape returns to the SSH terminal'
        [TerminalWindowInput]::Resize($handle, [int]$wide.Width, [int]$wide.Height)
        Write-Output 'PASS Ctrl+click opens remote directory, Ctrl+Shift+E locates wrapped Unicode report in narrow SSH, exact download, address cancellation, relative paths and return to Shell'
    } finally {
        [IO.File]::Delete($local)
        Invoke-FixtureCommand ("find '{0}' -maxdepth 1 -type f \( -name 'part-*.log' -o -name '{1}' -o -name '{2}' \) -delete && rmdir -- '{0}' '{3}'" -f $logs,$report,$last,$root)
    }
}
