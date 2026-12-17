#Requires -Version 5.1

function Test-DraftNavigation {
    [TerminalWindowInput]::Chord($handle, @(17,71))
    $null = Wait-For { (Read-Field '转到行') -ceq '80:4' } 'jump from the unsaved insertion'
    [TerminalWindowInput]::TypeAndConfirm($handle, '1')
    Wait-EditorPosition '行 1，列 1'

    Click-VisibleControl (Find-Button '查找')
    $null = Wait-For {
        $focused = $element::FocusedElement.Current
        $focused.ControlType -eq [System.Windows.Automation.ControlType]::Edit -and $focused.Name -ne '远端文本'
    } 'search field focused'
    [TerminalWindowInput]::Text($handle, '中文!')
    $null = Wait-For { Find-Button '行 80，列 4' } 'offscreen match in the unsaved draft'
    [TerminalWindowInput]::Chord($handle, @(17,71))
    $null = Wait-For { (Read-Field '转到行') -ceq '80:4' } 'jump from the match'
    [TerminalWindowInput]::TypeAndConfirm($handle, '999')
    Wait-EditorNotice '行号范围'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Wait-EditorPosition '行 80，列 4'
    [TerminalWindowInput]::Text($handle, '替换')
    Wait-EditorPosition '行 80，列 3'
}

function Test-DiagnosticEditor([string]$Logs, [string]$Report, [SshTestLink]$Link, $Wide) {
    Invoke-FixtureCommand "cd '$Logs' && (seq 79; printf '中文abc\n'; seq 81 160) > '$Report' && printf 'one\n终点' > part-00.log"
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    function Show-ReportDiagnostic([int]$Line) {
        Send-Line ('printf "\033[2J\033[H''%s'':{1}:3: error\n" "$HOME/{0}"/report*' -f $Logs,$Line)
        $null = Wait-For { (Read-Terminal).Replace("`n", '').Contains("$Report':${Line}:3: error") } 'wrapped diagnostic with a quoted path'
    }
    function Return-ToReport([switch]$F4, [int]$Line) {
        Return-ToEditor {
            Wait-FileRow $Report
            if ($F4) {
                [TerminalWindowInput]::PressKeys($handle, 115)
            } else {
                [TerminalWindowInput]::PressKeys($handle, 27)
                Focus-Terminal
                if ($Line) { Show-ReportDiagnostic $Line }
                Invoke-OutputPath
            }
        }
    }
    Show-ReportDiagnostic 40
    $Link.HoldReplies()
    try {
        Invoke-OutputPath
        $null = Wait-For { $Link.HoldingReply -and $window.FindFirst($tree::Descendants, (Named '读取中…')) } 'diagnostic lookup waiting on SFTP'
        [TerminalWindowInput]::PressKeys($handle, 27)
        Wait-FileRow 'nightly'
        [TerminalWindowInput]::PressKeys($handle, 27)
        Focus-Terminal
    } finally { $Link.ResumeReplies() }
    Show-ReportDiagnostic 80
    Invoke-OutputPath
    Invoke-EditorWindow {
        $null = Wait-For {
            $window.Current.Name -ceq "$Report — ztermy" -and
                $window.FindFirst($tree::Descendants, (Named '行 80，列 3')) -and
                $window.FindFirst($tree::Descendants, (Named '远端文本')).Current.HasKeyboardFocus
        } 'editor focused past two Chinese characters on an offscreen line'
        [TerminalWindowInput]::Text($handle, '!')
        $null = Wait-For { (Find-Button '保存').Current.IsEnabled } 'insertion at the diagnostic column'
        Test-DraftNavigation
        Return-ToReport -Line 42
        Wait-EditorPosition '行 42，列 3'
        [TerminalWindowInput]::Chord($handle, @(16,36))
        Wait-EditorPosition '行 42，列 1'
        Return-ToReport -F4
        Wait-EditorPosition '行 42，列 1'
        [TerminalWindowInput]::Text($handle, '第二处')
        Wait-EditorPosition '行 42，列 4'
        # Returning to a draft during Save and close supersedes the close request.
        [TerminalWindowInput]::Chord($handle, @(17,87))
        $dialog = Wait-For { Find-Control '保存对远端文件的更改？' ([System.Windows.Automation.ControlType]::Window) } 'confirm close of the edited report'
        $Link.HoldReplies()
        try {
            Click-VisibleControl ($dialog.FindFirst($tree::Descendants, (Button-Condition '保存')))
            $null = Wait-For { $Link.HoldingReply } 'held remote save'
            Return-ToReport -F4
        } finally { $Link.ResumeReplies() }
        $null = Wait-For { $window.Current.Name -ceq "$Report — ztermy" -and !(Find-Button '保存').Current.IsEnabled } 'diagnostic edit saved'
        [TerminalWindowInput]::Chord($handle, @(17,87))
    }
    Wait-FileRow $Report
    Invoke-FixtureCommand "(seq 41; printf '第二处\n'; seq 43 79; printf '替换abc\n'; seq 81 160) | cmp - '$Logs/$Report'"
    # A fresh read is required after close. Retarget it before the first reply.
    $Link.HoldReplies()
    [TerminalWindowInput]::PressKeys($handle, 115)
    Invoke-EditorWindow {
        try {
            $null = Wait-For { $Link.HoldingReply } 'editor reading the report again'
            Return-ToReport
        } finally { $Link.ResumeReplies() }
        Wait-EditorPosition '行 42，列 3'
        Test-FailedReportReload $Link
        [TerminalWindowInput]::Chord($handle, @(17,87))
    }
    Wait-FileRow $Report
    Write-Output 'PASS two diagnostics shared one draft, F4 preserved selection and resumed a closing save, fresh load landed at the new target'
    [TerminalWindowInput]::Chord($handle, @(18,37))
    Wait-FileRow 'nightly'

    # The file panel is in the parent. Only the Shell reports the folder containing part-00.log.
    $narrow = $window.Current.BoundingRectangle
    [TerminalWindowInput]::Resize($handle, [int]$Wide.Width, [int]$Wide.Height)
    $null = Wait-For { Find-Control '终端' ([System.Windows.Automation.ControlType]::Document) } 'file panel next to the terminal'
    [TerminalWindowInput]::Chord($handle, @(17,16,69))
    Focus-Terminal
    Send-Line ('(cd -- "$HOME/{0}" && printf "\033]7;file://%s\007\033[2J\033[Hpart-00.log:900:999: error\n" "${{PWD// /%20}}")' -f $Logs)
    $null = Wait-Text '\Apart-00\.log:900:999: error'
    $Link.HoldReplies()
    try {
        Invoke-OutputPath
        $null = Wait-For { $Link.HoldingReply -and (Find-Control '远端路径' ([System.Windows.Automation.ControlType]::Edit)) } 'relative lookup awaiting a reply'
        [TerminalWindowInput]::Chord($handle, @(17,16,69))
        Focus-Terminal
    } finally { $Link.ResumeReplies() }
    $null = Wait-For { Find-Button 'part-00.log' } 'resolved path without opening a background editor'
    Focus-Terminal
    # The second click can use the already loaded directory.
    Invoke-OutputPath
    Invoke-EditorWindow {
        $null = Wait-For {
            $window.Current.Name -ceq 'part-00.log — ztermy' -and
                $window.FindFirst($tree::Descendants, (Named '行 2，列 3'))
        } 'relative diagnostic clamped to the end of the last line'
        [TerminalWindowInput]::Chord($handle, @(17,87))
    }
    Wait-FileRow 'part-00.log'
    [TerminalWindowInput]::Chord($handle, @(18,37))
    Wait-FileRow 'nightly'
    Test-PythonTraceback $Logs
    [TerminalWindowInput]::Resize($handle, [int]$narrow.Width, [int]$narrow.Height)
    $null = Wait-For { !(Find-Control '终端' ([System.Windows.Automation.ControlType]::Document)) } 'narrow file page after Back'
    Write-Output 'PASS SSH diagnostic cancellation, wrapped path, exact UTF-8 edit, background OSC 7 lookup, cached entry, clamping and Back'
}

function Test-FailedReportReload([SshTestLink]$Link) {
    [TerminalWindowInput]::Text($handle, '!')
    Wait-EditorPosition '行 42，列 4'
    Invoke-FixtureCommand "printf '\000' > '$Logs/$Report'"
    [TerminalWindowInput]::Chord($handle, @(17,83))
    Wait-EditorNotice '远端文件已变化'
    Invoke-Button '重新载入'
    $null = Wait-For { Find-Button '放弃更改' } 'confirm reload after conflict'
    $Link.HoldReplies()
    try {
        Invoke-Button '放弃更改'
        $null = Wait-For { $Link.HoldingReply } 'reloading the changed report'
        Return-ToReport
    } finally { $Link.ResumeReplies() }
    Wait-EditorNotice '二进制'
    Wait-EditorPosition '行 42，列 3'
    [TerminalWindowInput]::Chord($handle, @(17,90))
    $null = Wait-For { $window.Current.Name -ceq "$Report — ztermy" } 'undo remained available in the retained draft'
    Write-Output 'PASS failed reload kept the draft and undo history and applied the pending diagnostic'
}

function Test-PythonTraceback([string]$Logs) {
    $file = 'trace case.py'
    $source = '# original\n\nraise RuntimeError\n'
    Invoke-FixtureCommand "cd '$Logs' && printf '$source' > '$file' && cp '$file' '../$file'"
    try {
        [TerminalWindowInput]::Chord($handle, @(17,16,69))
        Focus-Terminal
        # compile() preserves the relative filename on Python versions that absolutize script names.
        $run = 'python3 -IS -c ''import sys; p = sys.argv[1]; exec(compile(open(p).read(), p, "exec"))'' "{0}" 2>&1 | grep -F ''File "{0}"''' -f $file
        $report = 'printf "\033]7;file://%s\007" "${PWD// /%20}"'
        Send-Line ('(cd -- "$HOME/{0}" && {1} && printf "\033[2J\033[H" && {2} && cd .. && {1} && echo MOVED)' -f $Logs,$report,$run)
        $null = Wait-Text '\A  File "trace case\.py", line 3, in <module>\r?\nMOVED'
        $bounds = (Find-Control '终端' ([System.Windows.Automation.ControlType]::Document)).Current.BoundingRectangle
        $pad = 10 * [TerminalWindowInput]::GetDpiForWindow($handle) / 96
        [TerminalWindowInput]::ControlClick($handle, [int]($bounds.Left + 12 * $pad), [int]($bounds.Top + $pad + 4))
        Invoke-EditorWindow {
            Wait-EditorPosition '行 3，列 1'
            [TerminalWindowInput]::Text($handle, '#')
            Wait-EditorPosition '行 3，列 2'
            [TerminalWindowInput]::Chord($handle, @(17,83))
            $null = Wait-For { $window.Current.Name -ceq "$file — ztermy" -and !(Find-Button '保存').Current.IsEnabled } 'traceback edit saved'
            [TerminalWindowInput]::Chord($handle, @(17,87))
        }
        Wait-FileRow $file
        Invoke-FixtureCommand "cd '$Logs' && printf '# original\n\n#raise RuntimeError\n' | cmp - '$file' && printf '$source' | cmp - '../$file'"
        # Only the diagnostic should use the old directory. The live jump must use the new one.
        [TerminalWindowInput]::Chord($handle, @(17,16,76))
        Wait-FileRow 'nightly'
        Write-Output 'PASS Python traceback used the original OSC 7 directory and line after cd, leaving the namesake untouched'
    } finally {
        Invoke-FixtureCommand "cd '$Logs' && rm -f -- '$file' '../$file'"
    }
}
