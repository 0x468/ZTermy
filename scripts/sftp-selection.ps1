#Requires -Version 5.1

function Test-SftpDoubleClick([string]$Folder) {
    $name = 'double-click.txt'
    $source = Join-Path $Folder $name
    $child = [IO.Directory]::CreateDirectory((Join-Path $Folder 'saved')).FullName
    $saved = Join-Path $child $name
    try {
        [IO.File]::WriteAllText($source, 'round trip')
        Set-SftpLocalDirectory ([IO.Path]::GetPathRoot($Folder))
        if (Find-Button '本机上级目录') { throw 'The drive root offered another parent' }
        Set-SftpLocalDirectory $Folder
        $row = (Find-Button $name).Current.BoundingRectangle
        [TerminalWindowInput]::ControlClick($handle, ($row.Left + $row.Width / 2), ($row.Top + $row.Height / 2))
        Click-VisibleButton $name
        Wait-FileRow $name
        Click-VisibleButton 'saved'
        Wait-FileRow 'saved'
        Invoke-FixtureCommand "test ! -e '$remote/targets/$name'"

        Invoke-ButtonDoubleClick $name
        $null = Wait-For {
            $window.FindAll($tree::Descendants, (Button-Condition $name)).Count -eq 2
        } 'double-click uploaded the local file'
        Invoke-ButtonDoubleClick 'saved'
        $null = Wait-For {
            (Find-Button "本机目录 · $child") -and (Find-Button '本机上级目录') -and
                $window.FindAll($tree::Descendants, (Button-Condition $name)).Count -eq 1
        } 'empty local folder still exposes its parent'
        Click-VisibleButton $name
        Wait-FileRow $name
        Click-VisibleButton '本机上级目录'
        Wait-FileRow '本机上级目录'
        if ([IO.Directory]::GetFiles($child).Length -or (Find-Button '取消传输')) { throw 'Single click started a download' }
        Invoke-ButtonDoubleClick $name
        $null = Wait-For {
            $window.FindAll($tree::Descendants, (Button-Condition $name)).Count -eq 2
        } 'double-click downloaded the remote file'
        if ([IO.File]::ReadAllText($saved) -cne 'round trip') { throw 'Double-click transfer changed the file' }
        Invoke-ButtonDoubleClick '本机上级目录'
        $null = Wait-For { (Find-Button "本机目录 · $Folder") -and (Find-Button 'saved') } 'local parent restored'
        Wait-FileRow 'saved'
        Click-VisibleButton '设置'
        Click-VisibleButton '单击'
        [TerminalWindowInput]::PressKeys($handle, 27)
        $null = Wait-For { !(Find-Button '单击') } 'dismissed settings'
        Click-VisibleButton 'saved'
        $null = Wait-For { Find-Button "本机目录 · $child" } 'single click opened the local directory'
        Click-VisibleButton '本机上级目录'
        $null = Wait-For { Find-Button "本机目录 · $Folder" } 'single click on parent'
        Click-VisibleButton '设置'
        Click-VisibleButton '双击'
        [TerminalWindowInput]::PressKeys($handle, 27)
        $null = Wait-For { !(Find-Button '双击') } 'restored double click'
        Write-Output 'PASS SFTP selection, double-click upload and download, local navigation and single-click preference'
    } finally {
        [IO.File]::Delete($saved)
        [IO.Directory]::Delete($child)
        [IO.File]::Delete($source)
    }
}

function Test-SftpSelection {
    $send = [IO.Directory]::CreateDirectory((Join-Path $stage 'multi-send')).FullName
    $receive = [IO.Directory]::CreateDirectory((Join-Path $stage 'multi-receive')).FullName
    $child = [IO.Directory]::CreateDirectory((Join-Path $receive 'into')).FullName
    $a, $b, $c, $d = 'pack-a.log', 'pack-b.bin', 'pack-c.log', 'pack-d.bin'
    try {
        foreach ($name in $a, $b, $c, $d) { [IO.File]::WriteAllText((Join-Path $send $name), $name) }
        Invoke-FixtureCommand "mkdir -p '$remote/multi/folder.log' && printf hidden > '$remote/multi/$b'"
        Invoke-Button '刷新'
        $null = Wait-For { (Find-Button 'multi').Current.IsEnabled } 'multi-file drop directory'
        Set-SftpLocalDirectory $send
        Click-VisibleButton $a
        Wait-FileRow $a
        $row = (Find-Button $c).Current.BoundingRectangle
        [TerminalWindowInput]::ControlClick($handle, ($row.Left + $row.Width / 2), ($row.Top + $row.Height / 2))
        $null = Wait-For { Find-Button '上传 (2)' } 'Ctrl+click adds a nonadjacent local file'
        Invoke-Button '本机按名称排序'
        Wait-SftpRowOrder $d $a
        Move-SftpFile $a 'multi'
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '已上传 2 个文件')) } 'dragging a selection after reversing the order'
        Invoke-FixtureCommand "cd '$remote/multi' && printf '$a' | cmp - '$a' && printf '$c' | cmp - '$c' && printf hidden | cmp - '$b' && test ! -e '$d' && test ! -e '../$a' && test ! -e '../$c'"
        Invoke-Button '本机按名称排序'
        Wait-SftpRowOrder $a $d

        Set-SftpLocalDirectory $receive
        Invoke-Button 'multi'
        Click-VisibleButton $a
        Wait-FileRow $a
        [TerminalWindowInput]::Chord($handle, @(16,35))
        $null = Wait-For { Find-Button '下载 (3)' } 'Shift+End extends the remote selection'
        if ([IO.Directory]::GetFiles($receive).Length -or (Find-Button '取消传输')) { throw 'Selecting a range triggered a download' }
        [TerminalWindowInput]::Chord($handle, @(17,70))
        Wait-FileFilter
        [TerminalWindowInput]::Text($handle, '.log')
        $null = Wait-For { !(Find-Button $b) -and (Find-Button '下载 (2)') } 'filter excludes the selected binary'
        $export = @{ $a = [IO.File]::ReadAllBytes((Join-Path $send $a)); $c = [IO.File]::ReadAllBytes((Join-Path $send $c)) }
        foreach ($cancel in 'Escape', 'Right') {
            Invoke-SftpExport -Row $a -Expected $export -Cancel $cancel
            $null = Wait-For { (Find-Button '下载 (2)').Current.IsEnabled } "selection after $cancel cancelled export"
        }
        Invoke-SftpExport -Row $c -Expected $export
        $null = Wait-For { (Find-Button '下载 (2)').Current.IsEnabled } 'selection after virtual file export'
        if ([IO.Directory]::GetFiles($receive).Length) { throw 'External drop copied to the internal local pane' }
        Write-Output 'PASS filtered two-file OLE export by index, Escape and right-click cancellation'

        [IO.File]::WriteAllText((Join-Path $child $a), 'keep')
        Move-SftpFile $c 'into'
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '已下载 1 · 跳过同名 1')) } 'skip existing child file and continue'
        if ([IO.File]::ReadAllText((Join-Path $child $a)) -cne 'keep' -or
            [IO.File]::ReadAllText((Join-Path $child $c)) -cne $c -or [IO.File]::Exists((Join-Path $child $b))) {
            throw 'Filtered drag overwrote the original, omitted the next file or included a hidden file'
        }

        (Find-Button '文件传输').SetFocus()
        $null = Wait-For { (Find-Button '文件传输').Current.HasKeyboardFocus } 'transfer trigger focused'
        [TerminalWindowInput]::Enter($handle)
        $download = Wait-For { Find-Button "在文件夹中显示 · $child\$c" } 'completed file in the drop directory'
        Assert-VisibleControl $download
        if (Find-Button "在文件夹中显示 · $child\$a") { throw 'History offered the skipped local file' }
        Invoke-Button '清除记录'
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '暂无传输')) } 'empty history after clear'
        [TerminalWindowInput]::PressKeys($handle, 27)
        $null = Wait-For {
            (Find-Button '文件传输').Current.HasKeyboardFocus -and (Find-Button '下载 (2)')
        } 'Escape restored keyboard focus and preserved the filtered selection'

        $invalid = 'z:stream.log'
        Invoke-FixtureCommand "touch '$remote/multi/$invalid'"
        Invoke-Button '刷新'
        $null = Wait-For { (Find-Button $invalid).Current.IsEnabled -and (Find-Button '下载 (2)') } 'refresh kept the two visible selections'
        Click-VisibleButton 'into'
        Wait-FileRow 'into'
        Click-VisibleButton $a
        Wait-FileRow $a
        [TerminalWindowInput]::Chord($handle, @(17,70))
        Wait-FileFilter
        [TerminalWindowInput]::PressKeys($handle, 40)
        Wait-FileRow $a
        [TerminalWindowInput]::PressKeys($handle, 117)
        Wait-FileRow 'into'
        [TerminalWindowInput]::PressKeys($handle, 117)
        Wait-FileRow $a
        [TerminalWindowInput]::Chord($handle, @(17,65))
        $null = Wait-For {
            (Find-Button '下载 (4)').Current.IsEnabled -and (Find-Button $a).Current.HasKeyboardFocus
        } 'Ctrl+A includes the matching folder and keeps focus on the first file'
        [TerminalWindowInput]::PressKeys($handle, 13)
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '“z:stream.log”无法在 Windows 中保存，请单独另存')) } 'identified the incompatible name before writing'
        if ([IO.Directory]::GetFiles($receive).Length -or [IO.Directory]::Exists((Join-Path $receive 'folder.log'))) {
            throw 'Downloaded a prefix of an invalid selection'
        }

        $row = (Find-Button $invalid).Current.BoundingRectangle
        [TerminalWindowInput]::ControlClick($handle, ($row.Left + $row.Width / 2), ($row.Top + $row.Height / 2))
        $null = Wait-For { Find-Button '下载 (3)' } 'excluded the incompatible file'
        $row = (Find-Button 'folder.log').Current.BoundingRectangle
        [TerminalWindowInput]::ControlClick($handle, ($row.Left + $row.Width / 2), ($row.Top + $row.Height / 2))
        $null = Wait-For { Find-Button '下载 (2)' } 'excluded the folder without losing the two files'
        $origin.HoldReplies()
        try {
            [TerminalWindowInput]::PressKeys($handle, 13)
            $null = Wait-For { $origin.HoldingReply -and (Find-Button '取消传输') } 'Enter started only the selected files'
            Invoke-Button '取消传输'
            $null = Wait-For { !(Find-Button '取消传输').Current.IsEnabled } 'cancelled the download batch'
        } finally { $origin.ResumeReplies() }
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '传输已取消')) } 'finished cancellation'
        if ([IO.Directory]::GetFiles($receive).Length) { throw 'Cancelled batch left a file or started the next download' }

        $origin.HoldReplies()
        try {
            Invoke-Button '下载 (2)'
            $null = Wait-For { $origin.HoldingReply -and (Find-Button '取消传输') } 'retry in progress'
            Invoke-Button "本机目录 · $receive"
            Set-Field '本机路径' 'draft'
        } finally { $origin.ResumeReplies() }
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '已下载 2 个文件')) } 'downloaded both files into the original directory'
        $address = Find-Control '本机路径' ([System.Windows.Automation.ControlType]::Edit)
        if ($address.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value -cne 'draft') { throw 'Download replaced a local path draft' }
        [TerminalWindowInput]::PressKeys($handle, 27)
        $null = Wait-For { $window.FindAll($tree::Descendants, (Button-Condition $a)).Count -eq 2 } 'local list refreshed after Escape'
        if ([IO.File]::ReadAllText((Join-Path $receive $a)) -cne $a -or
            [IO.File]::ReadAllText((Join-Path $receive $c)) -cne $c -or [IO.File]::Exists((Join-Path $receive $b))) {
            throw 'Ctrl+A transferred the wrong files'
        }
        Invoke-Button '上一级'
        $null = Wait-For { (Find-Button 'anchor.txt').Current.IsEnabled } 'parent directory after multi-selection'
        Write-Output 'PASS SFTP multi-select, sort, filtered range, two-way drag, collision, invalid name, cancelled download and path draft'
    } finally {
        foreach ($folder in $send, $child, $receive) {
            foreach ($name in $a, $b, $c, $d) { [IO.File]::Delete((Join-Path $folder $name)) }
            [IO.Directory]::Delete($folder)
        }
    }
}
