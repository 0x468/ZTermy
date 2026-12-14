#Requires -Version 5.1

function Invoke-InRemoteEditor([string]$Name, [scriptblock]$Exercise, [switch]$External, [int[]]$Keys) {
    $owner = $handle
    $null = Wait-For { (Find-Button $Name).Current.IsEnabled } "editable row $Name"
    if ($Keys) {
        [TerminalWindowInput]::Chord($handle, $Keys)
    } else {
        Open-FileMenu $Name
        $item = [System.Windows.Automation.ControlType]::MenuItem
        if ($External) {
            $rect = (Find-Control '打开方式' $item).Current.BoundingRectangle
            [TerminalWindowInput]::MovePointer($handle, ($rect.Left + $rect.Width / 2), ($rect.Top + $rect.Height / 2))
            Click-VisibleControl (Wait-For { Find-Control 'VS Code' $item } 'VS Code submenu item')
        } else {
            Click-VisibleControl (Find-Control '内置编辑器' $item)
        }
    }
    # Scope the UI helpers to the editor without switching the SSH test's workspace.
    $handle = Wait-For {
        $candidate = [TerminalWindowInput]::GetForegroundWindow()
        if ($candidate -ne $owner -and [WorkspaceWindows]::Owned($candidate, $process.Id)) { $candidate }
    } 'editor window in the test process'
    $window = $element::FromHandle($handle)
    & $Exercise
    $null = Wait-For {
        ![WorkspaceWindows]::Owned($handle, $process.Id) -and [TerminalWindowInput]::GetForegroundWindow() -eq $owner
    } 'editor closed and focus back in the originating workspace'
}

function Test-EditorShortcut([switch]$Sidebar) {
    Wait-FileRow 'binary.txt'
    [TerminalWindowInput]::Chord($handle, @(17,70))
    Wait-FileFilter
    [TerminalWindowInput]::Text($handle, '.txt')
    $null = Wait-For { !(Find-Button 'one-line.json') -and (Find-Button $doc) } 'two filtered text files'
    [TerminalWindowInput]::PressKeys($handle, 40)
    Wait-FileRow 'binary.txt'
    if ($Sidebar) {
        # Two F4 keydowns before keyup must open one editor, even before the cursor is repainted.
        $keys = @(40,115,115)
    } else {
        [TerminalWindowInput]::Chord($handle, @(17,65))
        $null = Wait-For { Find-Button '下载 (2)' } 'both filtered files selected'
        [TerminalWindowInput]::PressKeys($handle, 115)
        # Only the second file remains marked, while the cursor stays on the first.
        $row = (Find-Button 'binary.txt').Current.BoundingRectangle
        [TerminalWindowInput]::ControlClick($handle, ($row.Left + $row.Width / 2), ($row.Top + $row.Height / 2))
        $null = Wait-For {
            (Find-Button '下载') -and $element::FocusedElement.Current.Name -ceq 'binary.txt'
        } 'F4 ignored the batch and Ctrl+click left one file selected'
        $keys = @(115)
    }
    Invoke-InRemoteEditor $doc -Keys $keys {
        $null = Wait-For {
            $window.Current.Name -ceq "$doc — ztermy" -and
                $window.FindFirst($tree::Descendants, (Named '远端文本')).Current.HasKeyboardFocus
        } 'F4 opened the selected text file'
        [TerminalWindowInput]::Chord($handle, @(17,87))
    }
    if (!$Sidebar) { [TerminalWindowInput]::PressKeys($handle, 27) }
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { Find-Button 'one-line.json' } 'unfiltered editor directory'
    Write-Output 'PASS F4 opened only the selected remote file in the filtered list'
}

function Set-RemoteDraft([string]$Line) {
    $null = Wait-For {
        $body = $window.FindFirst($tree::Descendants, (Named '远端文本'))
        $body -and $body.Current.HasKeyboardFocus
    } 'editor body ready for keyboard input'
    [TerminalWindowInput]::Chord($handle, @(17,65))
    [TerminalWindowInput]::TypeAndConfirm($handle, $Line)
    $null = Wait-For { (Find-Button '保存').Current.IsEnabled } 'unsaved remote draft'
}

function Test-EditorSave {
    Invoke-InRemoteEditor $doc {
        Set-RemoteDraft '第一行'
        [TerminalWindowInput]::TypeAndConfirm($handle, 'second')
        [TerminalWindowInput]::Chord($handle, @(17,83))
        $null = Wait-For {
            $window.Current.Name -ceq "$doc — ztermy" -and !(Find-Button '保存').Current.IsEnabled
        } 'clean editor after Ctrl+S'
        [TerminalWindowInput]::Chord($handle, @(17,87))
    }
    $check = "cd '$folder' && printf '\357\273\277第一行\r\nsecond\r\n' | cmp - '$doc' && stat -c %a '$doc' | grep -qx 750"
    Invoke-FixtureCommand $check

    Invoke-InRemoteEditor $doc {
        Set-RemoteDraft 'discard me'
        [TerminalWindowInput]::Chord($handle, @(18,115))
        $null = Wait-For { Find-Button '放弃更改' } 'Alt+F4 protects the unsaved draft'
        Invoke-Button '取消'
        $null = Wait-For { !(Find-Button '放弃更改') -and (Find-Button '保存').Current.IsEnabled } 'draft retained after cancelling close'
        [TerminalWindowInput]::Chord($handle, @(17,87))
        Invoke-Button '放弃更改'
    }
    Invoke-FixtureCommand $check
    Write-Output 'PASS SSH editor, Ctrl+S, UTF-8 BOM, CRLF, file mode, cancel close and discard without a second write'
    Test-ExternalEditor $check
}

function Test-ExternalEditor([string]$Before) {
    $root = Join-Path $stage 'editor-local'
    if ($process.StartInfo.EnvironmentVariables['LOCALAPPDATA'] -ne $root -or
        ![IO.File]::Exists((Join-Path $root 'Programs\Microsoft VS Code\Code.exe'))) {
        throw 'External editor regression requires New-EditorFixture before starting ztermy'
    }
    Invoke-InRemoteEditor $doc -External {
        foreach ($expected in 'in-place', 'replaced') {
            if ($expected -eq 'replaced') {
                $copy = [IO.File]::ReadAllText((Join-Path $root 'opened.txt'))
                [IO.File]::WriteAllBytes($copy, [byte[]]@(0,1))
                Wait-EditorNotice '二进制'
                if ((Find-Button '另存到本机…') -or (Find-Button '上传').Current.IsEnabled) {
                    throw 'Unreadable copy could export an obsolete preview'
                }
                [IO.File]::WriteAllText($copy, 'in-place')
                $null = Wait-For { Find-Button '另存到本机…' } 'preview recovered with the last uploaded content'
                Invoke-Button '重新打开'
            }
            $null = Wait-For {
                $window.Current.Name -ceq "● $doc — ztermy" -and (Find-Button '上传').Current.IsEnabled
            } "detected $expected save"
            Invoke-FixtureCommand $Before
            Invoke-Button '上传'
            $null = Wait-For {
                $upload = Find-Button '上传'
                $upload -and !$upload.Current.IsEnabled -and $window.Current.Name -ceq "$doc — ztermy"
            } 'external edit acknowledged'
            $Before = "cd '$folder' && printf '$expected' | cmp - '$doc' && stat -c %a '$doc' | grep -qx 750"
        }
        Invoke-FixtureCommand $Before
        [TerminalWindowInput]::Chord($handle, @(17,87))
        Invoke-Button '删除副本'
    }
    $copy = [IO.File]::ReadAllText((Join-Path $root 'opened.txt'))
    $null = Wait-For { ![IO.Directory]::Exists([IO.Path]::GetDirectoryName($copy)) } 'external copy directory removed'
    Write-Output 'PASS external editor, in-place and replacement saves uploaded only on request, temporary copy removed'
}

function Test-EditorConflict {
    Invoke-InRemoteEditor $doc {
        Set-RemoteDraft 'my local draft'
        # Change only the contents. Size and mtime cannot detect this conflict.
        Invoke-FixtureCommand "cd '$folder' && cp -p '$doc' stamp && printf '\357\273\277new\r\n' > '$doc' && touch -r stamp '$doc'"
        [TerminalWindowInput]::Chord($handle, @(17,83))
        Wait-EditorNotice '远端文件已变化'
        [TerminalWindowInput]::Chord($handle, @(17,87))
        Invoke-Button '放弃更改'
    }
    Invoke-FixtureCommand "cd '$folder' && printf '\357\273\277new\r\n' | cmp - '$doc' && ! find . -name '*.part' | grep -q ."

    foreach ($file in 'binary.txt', 'oversize.log', 'one-line.json') {
        Invoke-InRemoteEditor $file {
            if ($file -eq 'binary.txt') { Wait-EditorNotice '二进制' }
            elseif ($file -eq 'one-line.json') { Wait-EditorNotice '16 KiB' }
            else { Wait-EditorNotice '1 MiB' }
            if ((Find-Button '保存').Current.IsEnabled) { throw 'Unsupported file was writable' }
            [TerminalWindowInput]::Chord($handle, @(18,115))
        }
    }
    Write-Output 'PASS SFTP editor, retained remote concurrent change and local draft, binary and oversized files unavailable for editing'
}

function Wait-EditorNotice([string]$Message) {
    $text = [System.Windows.Automation.PropertyCondition]::new($element::ControlTypeProperty, [System.Windows.Automation.ControlType]::Text)
    $null = Wait-For {
        foreach ($label in $window.FindAll($tree::Descendants, $text)) {
            if ($label.Current.Name.Contains($Message)) { return $true }
        }
    } "editor notice $Message"
}

function Test-RemoteEditor([string]$RemoteDir, [switch]$Sidebar) {
    $doc = '远端 配置.txt'
    $folder = "$RemoteDir/editor"
    Invoke-FixtureCommand "mkdir '$folder' && cd '$folder' && printf '\357\273\277old\r\n' > '$doc' && chmod 750 '$doc' && printf 'first\000second' > binary.txt && yes | head -c 1048577 > oversize.log && yes a | tr -d '\n' | head -c 1048576 > one-line.json"
    try {
        Invoke-Button '编辑远端路径'
        $null = Wait-RemoteAddress
        Submit-RemoteAddress "~/$folder"
        $null = Wait-For { Find-Button $doc } 'remote editor fixture directory'
        Test-EditorShortcut -Sidebar:$Sidebar
        if ($Sidebar) { Test-EditorSave } else { Test-EditorConflict }
        Invoke-Button '上一级'
        Wait-FileRow 'editor'
    } finally {
        Invoke-FixtureCommand "cd '$folder' && rm -f -- '$doc' stamp binary.txt oversize.log one-line.json && cd .. && rmdir editor"
    }
    Invoke-Button '刷新'
    $null = Wait-For { !(Find-Button 'editor') -and (Find-Button '刷新').Current.IsEnabled } 'editor fixture removed from the current listing'
}

function Test-EditorDisconnect([string]$RemoteDir, [SshTestLink]$Connection) {
    $doc = 'offline.txt'
    $export = Join-Path $stage $doc
    Invoke-FixtureCommand "printf 'original' > '$RemoteDir/$doc'"
    try {
        Invoke-Button '刷新'
        Invoke-InRemoteEditor $doc {
            Set-RemoteDraft '离线草稿'
            $Connection.Dispose()
            [TerminalWindowInput]::Chord($handle, @(17,83))
            Wait-EditorNotice '远端'
            Invoke-Button '另存到本机…'
            Complete-FilePicker $export -Save -ExpectedName $doc
            $null = Wait-For { [IO.File]::Exists($export) -and (Find-Button '保存').Current.IsEnabled } 'save editable draft locally after connection loss'
            if ([IO.File]::ReadAllText($export) -cne "离线草稿`n") { throw 'Exported content differs from the unsaved draft' }
            [TerminalWindowInput]::Chord($handle, @(17,87))
            Invoke-Button '放弃更改'
        }
        Invoke-FixtureCommand "printf 'original' | cmp - '$RemoteDir/$doc'"
        Write-Output 'PASS remote editor kept the draft through disconnect and exported it locally'
    } finally {
        [IO.File]::Delete($export)
        Invoke-FixtureCommand "rm -f -- '$RemoteDir/$doc'"
    }
}
