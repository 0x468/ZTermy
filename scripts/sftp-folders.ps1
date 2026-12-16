#Requires -Version 5.1

function Test-SftpFolderPicker {
    $name = '侧栏 目录'
    $case = [IO.Directory]::CreateDirectory((Join-Path $stage 'folder-picker')).FullName
    $source = Join-Path $case $name
    $outside = Join-Path $case 'outside'
    $receive = Join-Path $case 'download'
    $saved = Join-Path $receive $name
    $incoming = Join-Path $source 'junction'
    $outgoing = Join-Path $saved 'link'
    try {
        foreach ($path in $source, $outside, $saved) { $null = [IO.Directory]::CreateDirectory($path) }
        [IO.File]::WriteAllText((Join-Path $source 'original.txt'), 'expected')
        [IO.File]::WriteAllText((Join-Path $outside 'other.txt'), 'outside')
        $null = New-Item -ItemType Junction -Path $incoming -Target $outside
        $null = New-Item -ItemType Junction -Path $outgoing -Target $outside
        Invoke-Button '上传文件夹'
        Complete-FilePicker $source -Folder
        $null = Wait-For { (Find-Button $name).Current.IsEnabled } 'sidebar folder upload'
        $origin.HoldReplies(1)
        try {
            Invoke-SftpExport -Row $name -Reject -AfterDrop {
                $null = Wait-For { $origin.HoldingReply -and (Find-Button '取消传输') } 'blocked folder enumeration'
                Invoke-Button '取消传输'
            }
        } finally { $origin.ResumeReplies() }
        Invoke-FixtureCommand "cd '$remote/$name' && printf second > ORIGINAL.txt"
        Invoke-SftpExport -Row $name -Reject
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named 'Windows 路径重名，请先重命名')) } 'Windows name collision'
        Invoke-ButtonDoubleClick $name
        $null = Wait-For { Find-Button 'ORIGINAL.txt' } 'case-sensitive remote names'
        Click-VisibleButton 'ORIGINAL.txt'
        Wait-FileRow 'ORIGINAL.txt'
        [TerminalWindowInput]::PressKeys($handle, 113)
        Wait-RenameField
        [TerminalWindowInput]::TypeAndConfirm($handle, 'original')
        $null = Wait-For {
            $field = Find-Control '新名称' ([System.Windows.Automation.ControlType]::Edit)
            $field.Current.HasKeyboardFocus -and
                $field.GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty) -ceq 'original.txt' -and
                $window.FindFirst($tree::Descendants, (Named '名称已存在'))
        } 'F2 preserved the extension and kept the conflicting name editable'
        Set-Field '新名称' '副本.txt'
        Invoke-Button '重命名'
        Wait-FileRow '副本.txt'
        if ($window.FindFirst($tree::Descendants, (Named 'Windows 路径重名，请先重命名'))) {
            throw 'Stale Windows name collision after a successful rename'
        }
        [TerminalWindowInput]::Chord($handle, @(18,38))
        Wait-FileRow $name
        Write-Output 'PASS cancelled a blocked listing and resolved a Windows path collision without overwriting the original'
        Invoke-FixtureCommand "cd '$remote/$name' && printf expected | cmp - original.txt && test ! -e junction && touch empty.txt && mkdir link && printf blocked > link/surprise.txt"
        Invoke-SftpExport -Row $name -Expected @{
            $name = $null
            "$name\empty.txt" = [byte[]]::new(0)
            "$name\副本.txt" = [Text.Encoding]::UTF8.GetBytes('second')
            "$name\original.txt" = [Text.Encoding]::UTF8.GetBytes('expected')
            "$name\link" = $null
            "$name\link\surprise.txt" = [Text.Encoding]::UTF8.GetBytes('blocked')
        }
        $null = Wait-For { (Find-Button $name).Current.IsEnabled } 'sidebar after folder export'
        Open-FileMenu $name
        Click-VisibleControl (Find-Control '下载文件夹…' ([System.Windows.Automation.ControlType]::MenuItem))
        Complete-FilePicker $receive -Folder
        $file = Join-Path $saved 'original.txt'
        $null = Wait-For { [IO.File]::Exists($file) -and !(Find-Button '取消传输') } 'sidebar folder download'
        if ([IO.File]::ReadAllText($file) -cne 'expected' -or [IO.File]::Exists((Join-Path $outside 'surprise.txt'))) {
            throw 'Folder picker round trip changed the file or crossed a Windows junction'
        }
        Write-Output 'PASS sidebar native folder upload, OLE export and context download, Windows junctions skipped on both sides'
    } finally {
        foreach ($linkPath in $incoming, $outgoing) {
            if ([IO.Directory]::Exists($linkPath)) { [IO.Directory]::Delete($linkPath) }
        }
        $path = (Resolve-Path -LiteralPath $case).ProviderPath
        if ($path -eq (Join-Path $stage 'folder-picker')) { [IO.Directory]::Delete($path, $true) }
    }
}

function Wait-RenameField {
    $null = Wait-For {
        (Find-Control '新名称' ([System.Windows.Automation.ControlType]::Edit)).Current.HasKeyboardFocus
    } 'focused remote rename field'
}

function Test-SftpFolders([string]$Row) {
    $case = [IO.Directory]::CreateDirectory((Join-Path $stage 'sftp-tree')).FullName
    $send = Join-Path $case 'send'
    $receive = Join-Path $case 'receive'
    $name = '项目 甲'
    $source = Join-Path $send $name
    $saved = Join-Path $receive $name
    $merged = Join-Path $receive "接收\$name"
    $marker = Join-Path $case 'sidecar.txt'
    $leaf = '版本\发布\构建 数据.bin'
    $extra = '版本\追加.txt'
    $hash = (Get-FileHash -LiteralPath $payload).Hash
    try {
        $null = [IO.Directory]::CreateDirectory((Join-Path $source '版本\发布'))
        $null = [IO.Directory]::CreateDirectory((Join-Path $source '空目录'))
        $null = [IO.Directory]::CreateDirectory((Join-Path $merged '版本\发布'))
        [IO.File]::Copy($payload, (Join-Path $source $leaf))
        [IO.File]::WriteAllText($marker, 'loose')
        Set-SftpLocalDirectory $receive
        Send-FileToRow @($source, $marker) $Row
        $null = Wait-For { (Find-Button $name).Current.IsEnabled -and (Find-Button 'sidecar.txt') } 'mixed Windows drop refreshed the remote directory'
        $check = "cd '$remote/targets/$name' && test -d 空目录 && echo '$hash  版本/发布/构建 数据.bin' | sha256sum --check --status"
        Invoke-FixtureCommand "$check && printf loose | cmp - ../sidecar.txt && ln -s ../../sidebar gateway && ln -s ../late.txt link.txt"

        $export = @{
            $name = $null
            "$name\空目录" = $null
            "$name\版本" = $null
            "$name\版本\发布" = $null
            "$name\$leaf" = [IO.File]::ReadAllBytes($payload)
            'sidecar.txt' = [IO.File]::ReadAllBytes($marker)
        }
        Click-VisibleButton $name
        Wait-FileRow $name
        $box = (Find-Button 'sidecar.txt').Current.BoundingRectangle
        [TerminalWindowInput]::ControlClick($handle, ($box.Left + $box.Width / 2), ($box.Top + $box.Height / 2))
        $null = Wait-For { Find-Button '下载 (2)' } 'mixed remote selection'
        Invoke-SftpExport -Row $name -Expected $export -Cancel Escape
        $null = Wait-For { (Find-Button '下载 (2)').Current.IsEnabled } 'mixed selection after cancellation'
        Invoke-SftpExport -Row $name -Expected $export
        $null = Wait-For { (Find-Button '下载 (2)').Current.IsEnabled } 'mixed selection after export'
        [TerminalWindowInput]::ControlClick($handle, ($box.Left + $box.Width / 2), ($box.Top + $box.Height / 2))
        $null = Wait-For { Find-Button '下载' } 'folder selected on its own'
        Write-Output 'PASS mixed OLE export, cancellation, empty and nested directories, skipped links and indexed streams'

        # Repeat the upload with one changed file and one new file. A link at the
        # destination must not redirect a write into a sibling directory.
        [IO.File]::WriteAllText((Join-Path $source $leaf), 'changed')
        [IO.File]::WriteAllText((Join-Path $source $extra), 'new')
        $null = [IO.Directory]::CreateDirectory((Join-Path $source 'gateway'))
        [IO.File]::WriteAllText((Join-Path $source 'gateway\outside.txt'), 'must stay here')
        $null = [IO.Directory]::CreateDirectory((Join-Path $send '空文件夹'))
        Set-SftpLocalDirectory $send
        Move-SftpFile '空文件夹' 'sidecar.txt'
        $null = Wait-For { $window.FindAll($tree::Descendants, (Button-Condition '空文件夹')).Count -eq 2 } 'empty directory dragged into the remote pane'
        $rows = $window.FindAll($tree::Descendants, (Button-Condition $name)) | Sort-Object { $_.Current.BoundingRectangle.Left }
        Click-VisibleControl $rows[0]
        $null = Wait-For { $rows[0].Current.HasKeyboardFocus -and (Find-Button '上传').Current.IsEnabled } 'local folder selected for upload'
        $origin.HoldReplies()
        try {
            Invoke-Button '上传'
            $null = Wait-For { $origin.HoldingReply -and (Find-Button '取消传输') } 'folder merge in progress'
            Invoke-Button '取消传输'
            $null = Wait-For {
                !(Find-Button '取消传输') -and (Find-Button '上传').Current.IsEnabled -and
                    $window.FindFirst($tree::Descendants, (Named '传输已取消，请刷新核对远端目录'))
            } 'folder upload cancelled without waiting for a reply' 3
        } finally { $origin.ResumeReplies() }
        Invoke-FixtureCommand "cd '$remote/targets/$name' && test ! -e 版本/追加.txt"
        Invoke-Button '上传'
        Resolve-SftpConflict '远端' -Batch
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '已上传 1 个文件 · 跳过同名 2')) } 'folder upload merged without overwriting'
        Invoke-FixtureCommand "$check && test -d ../空文件夹 && printf new | cmp - 版本/追加.txt && test -L gateway && test ! -e ../../sidebar/outside.txt"

        Set-SftpLocalDirectory $receive
        [IO.File]::WriteAllText((Join-Path $merged $leaf), 'keep')
        # Let the root attribute reply through, then pause directory enumeration.
        $origin.HoldReplies(1)
        try {
            Move-SftpFile $name '接收'
            $null = Wait-For { $origin.HoldingReply -and (Find-Button '取消传输') } 'folder enumeration awaiting a reply'
            Invoke-Button '取消传输'
            $null = Wait-For { !(Find-Button '取消传输') -and (Find-Button '下载') } 'cancelled before releasing the pending reply' 3
        } finally { $origin.ResumeReplies() }
        if ([IO.File]::Exists((Join-Path $merged $extra))) { throw 'Cancelled folder kept copying' }
        Move-SftpFile $name '接收'
        Resolve-SftpConflict '本机' -Batch
        $null = Wait-For { [IO.File]::Exists((Join-Path $merged $extra)) -and !(Find-Button '取消传输') } 'retry merged the local tree'
        if ([IO.File]::ReadAllText((Join-Path $merged $leaf)) -cne 'keep') { throw 'Merge overwrote the local file' }

        Click-VisibleButton $name
        Wait-FileRow $name
        Invoke-Button '下载'
        $null = Wait-For { $window.FindAll($tree::Descendants, (Button-Condition $name)).Count -eq 2 } 'folder downloaded into the current directory'
        if ((Get-FileHash -LiteralPath (Join-Path $saved $leaf)).Hash -ne $hash) { throw 'Folder round trip changed the nested file' }
        foreach ($root in $saved, $merged) {
            if ([IO.File]::ReadAllText((Join-Path $root $extra)) -cne 'new' -or
                ![IO.Directory]::Exists((Join-Path $root '空目录')) -or
                (Test-Path -LiteralPath (Join-Path $root 'gateway')) -or (Test-Path -LiteralPath (Join-Path $root 'link.txt'))) {
                throw 'Directory transfer lost an entry or followed a symlink'
            }
        }
        Write-Output 'PASS mixed Windows drop, folder drag and buttons both ways, empty folders, skipped links, cancelled merge, retry and exact nested file'

        Click-VisibleButton 'sidecar.txt'
        [TerminalWindowInput]::Chord($handle, @(17,70))
        Wait-FileFilter
        [TerminalWindowInput]::Text($handle, 'sidecar')
        $null = Wait-For { !(Find-Button 'late.txt') } 'filtered remote document'
        [TerminalWindowInput]::PressKeys($handle, 40)
        Wait-FileRow 'sidecar.txt'
        [TerminalWindowInput]::PressKeys($handle, 113)
        Wait-RenameField
        [TerminalWindowInput]::TypeAndConfirm($handle, '附加')
        Wait-FileRow '附加.txt'
        if (!(Find-Button 'late.txt')) { throw 'Rename left the new file hidden by its old filter' }
        Invoke-FixtureCommand "cd '$remote/targets' && test ! -e sidecar.txt && printf loose | cmp - 附加.txt"
        Write-Output 'PASS standalone F2 cleared the obsolete filter and focused the renamed remote file'
    } finally {
        $path = (Resolve-Path -LiteralPath $case).ProviderPath
        if ($path -eq (Join-Path $stage 'sftp-tree')) { [IO.Directory]::Delete($path, $true) }
    }
}
