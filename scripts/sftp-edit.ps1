#Requires -Version 5.1

function Invoke-InRemoteEditor([string]$Name, [scriptblock]$Exercise, [switch]$External, [int[]]$Keys) {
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
    Invoke-EditorWindow $Exercise
}

function Invoke-EditorWindow([scriptblock]$Exercise) {
    # Scope the UI helpers to the editor without switching the SSH test's workspace.
    $owner = $handle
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

function Wait-EditorPosition([string]$Name) {
    $null = Wait-For {
        (Find-Button $Name) -and $window.FindFirst($tree::Descendants, (Named '远端文本')).Current.HasKeyboardFocus
    } "editor focused at $Name"
}

function Return-ToEditor([scriptblock]$Action) {
    $editor = $handle
    $native = $window.GetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern)
    $native.SetWindowVisualState([System.Windows.Automation.WindowVisualState]::Minimized)
    $handle = $owner
    $window = $element::FromHandle($handle)
    $null = Wait-For { [TerminalWindowInput]::GetForegroundWindow() -eq $handle } 'file panel after minimizing the editor'
    & $Action
    $null = Wait-For { [TerminalWindowInput]::GetForegroundWindow() -eq $editor } 'original editor restored and activated'
}

function Test-IndependentEditors([string]$Title) {
    Click-VisibleButton 'anchor.txt'
    Wait-FileRow 'anchor.txt'
    Invoke-InRemoteEditor 'anchor.txt' -Keys @(115) {
        Set-RemoteDraft 'sidebar only'
        # Save enables on the first character. Wait for the final Enter before changing windows.
        Wait-EditorPosition '行 2，列 1'
        Return-ToEditor {
            Select-TabItem "SFTP · $Title"
            Wait-SftpWorkspace $Title
            Click-VisibleButton 'anchor.txt'
            Wait-FileRow 'anchor.txt'
            Invoke-InRemoteEditor 'anchor.txt' -Keys @(115) {
                if ($handle -eq $editor) { throw 'Standalone SFTP inherited the sidebar draft' }
                Wait-EditorPosition '行 1，列 1'
                [TerminalWindowInput]::Chord($handle, @(17,87))
            }
            Select-TabItem "$Title · 2"
            Wait-SessionStatus $Title
            Click-VisibleButton 'anchor.txt'
            Wait-FileRow 'anchor.txt'
            [TerminalWindowInput]::PressKeys($handle, 115)
        }
        Wait-EditorPosition '行 2，列 1'
        [TerminalWindowInput]::Chord($handle, @(17,87))
        Invoke-Button '放弃更改'
    }
    Write-Output 'PASS the sidebar and standalone SFTP kept separate drafts for the same path'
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
    Write-Output 'PASS F4 opened only the selected remote file in the filtered list'
}

function Test-NewRemoteEditor([switch]$Sidebar) {
    if ($Sidebar) { Click-VisibleControl (Find-Button '新建文件') } else { [TerminalWindowInput]::Chord($handle, @(17,78)) }
    Set-Field '文件名称' $created
    [TerminalWindowInput]::PressKeys($handle, 13)
    Invoke-EditorWindow {
        Set-RemoteDraft '中文=ok'
        [TerminalWindowInput]::Chord($handle, @(17,83))
        $null = Wait-For { $window.Current.Name -ceq "$created — ztermy" -and !(Find-Button '保存').Current.IsEnabled } 'new file saved'
        [TerminalWindowInput]::Chord($handle, @(17,87))
    }
    $null = Wait-For { (Find-Button '刷新').Current.IsEnabled } 'listing refreshed after first save'
    Wait-FileRow $created
    $filter = Find-Control '筛选文件名' ([System.Windows.Automation.ControlType]::Edit)
    if ([bool]$filter -ne $Sidebar.IsPresent) { throw 'Only a filter hiding the created file should close' }
    Invoke-FixtureCommand "cd '$folder' && printf '中文=ok\n' | cmp - '$created' && stat -c %a '$created' | grep -qx 600"
    Write-Output 'PASS created and saved a UTF-8 file and returned to its row'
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

function Set-EditorPreference([string]$Choice) {
    [TerminalWindowInput]::Chord($handle, @(17,188))
    $dialog = Wait-For { Find-Control '设置' ([System.Windows.Automation.ControlType]::Window) } 'settings dialog'
    Click-VisibleControl (Wait-For { $dialog.FindFirst($tree::Descendants, (Button-Condition '文件管理')) } 'file settings')
    $null = Wait-For { (Find-Button '内置') -and !(Find-Button '选中即复制') } 'file settings after category switch'
    Click-VisibleButton $Choice
    [TerminalWindowInput]::PressKeys($handle, 27)
    Wait-FileRow $doc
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

    Click-VisibleButton $doc
    Wait-FileRow $doc
    Set-EditorPreference 'VS Code'
    Invoke-InRemoteEditor $doc -Keys @(115) {
        $null = Wait-For {
            $window.Current.Name -ceq "● $doc — ztermy" -and (Find-Button '上传').Current.IsEnabled
        } 'F4 launched the configured VS Code fixture'
        [TerminalWindowInput]::Chord($handle, @(17,87))
        Invoke-Button '删除副本'
    }
    Set-EditorPreference '恢复默认编辑器'
    Invoke-InRemoteEditor $doc -Keys @(115) {
        Set-RemoteDraft 'discard me'
        [TerminalWindowInput]::Chord($handle, @(18,115))
        $null = Wait-For { Find-Button '放弃更改' } 'Alt+F4 protects the unsaved draft'
        Invoke-Button '取消'
        $null = Wait-For { !(Find-Button '放弃更改') -and (Find-Button '保存').Current.IsEnabled } 'draft retained after cancelling close'
        [TerminalWindowInput]::Chord($handle, @(17,87))
        Invoke-Button '放弃更改'
    }
    Invoke-FixtureCommand $check
    Write-Output 'PASS SSH editor, Ctrl+S, UTF-8 BOM, CRLF, file mode, F4 switched to VS Code and back, both drafts discarded without upload'
    Test-ExternalEditor $check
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
            if ($label.Current.Name -clike "*$Message*") { return $true }
        }
    } "editor notice $Message"
}

function Test-RemoteEditor([string]$RemoteDir, [switch]$Sidebar) {
    $doc = '远端 配置.txt'
    $created = if ($Sidebar) { '新建 配置.txt' } else { '新建 配置.ini' }
    $folder = "$RemoteDir/editor"
    Invoke-FixtureCommand "mkdir '$folder' && cd '$folder' && printf '\357\273\277old\r\n' > '$doc' && chmod 750 '$doc' && printf 'first\000second' > binary.txt && yes | head -c 1048577 > oversize.log && yes a | tr -d '\n' | head -c 1048576 > one-line.json"
    try {
        Invoke-Button '编辑远端路径'
        $null = Wait-RemoteAddress
        Submit-RemoteAddress "~/$folder"
        $null = Wait-For { Find-Button $doc } 'remote editor fixture directory'
        Test-EditorShortcut -Sidebar:$Sidebar
        Test-NewRemoteEditor -Sidebar:$Sidebar
        if ($Sidebar) { Test-EditorSave } else { Test-EditorConflict }
        Invoke-Button '上一级'
        Wait-FileRow 'editor'
    } finally {
        Invoke-FixtureCommand "cd '$folder' && rm -f -- '$doc' '$created' stamp binary.txt oversize.log one-line.json && cd .. && rmdir editor"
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
