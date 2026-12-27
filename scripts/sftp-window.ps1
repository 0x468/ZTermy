. (Join-Path $PSScriptRoot 'sftp-drop.ps1')
. (Join-Path $PSScriptRoot 'sftp-selection.ps1')
. (Join-Path $PSScriptRoot 'sftp-folders.ps1')
. (Join-Path $PSScriptRoot 'sftp-edit.ps1')
. (Join-Path $PSScriptRoot 'sftp-conflicts.ps1')

function Wait-SftpWorkspace([string]$Title) {
    Wait-Tab "SFTP · $Title"
    $null = Wait-For {
        (Find-Control '本机文件' ([System.Windows.Automation.ControlType]::ToolBar)) -and
            (Find-Control '远端文件' ([System.Windows.Automation.ControlType]::ToolBar)) -and
            (Find-Button '新建文件夹').Current.IsEnabled
    } 'both SFTP panes and the remote listing'
    if ((Find-Control '终端' ([System.Windows.Automation.ControlType]::Document)) -or
        (Find-Button '在独立 SFTP 中打开') -or (Find-Button '终端进入此目录') -or (Find-Button '跟随终端目录')) {
        throw 'Standalone SFTP exposed the terminal or its attached file controls'
    }
}

function Test-SftpLayout {
    $wide = $window.Current.BoundingRectangle
    $grip = Find-Control '本机文件区比例' ([System.Windows.Automation.ControlType]::Slider)
    $ratio = $grip.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern)
    $ratio.SetValue(56)
    $null = Wait-For { $ratio.Current.Value -eq 56 } 'custom SFTP side-by-side split'
    $dpi = [TerminalWindowInput]::GetDpiForWindow($handle) / 96
    [TerminalWindowInput]::Resize($handle, [int](540 * $dpi), $wide.Height)
    $null = Wait-For {
        $a = (Find-Button '下载').Current.BoundingRectangle
        $b = (Find-Button '上传').Current.BoundingRectangle
        $a.Top -gt $b.Bottom -and $ratio.Current.Value -eq 50
    } 'stacked SFTP panes start evenly'
    $grip.SetFocus()
    $null = Wait-For { $grip.Current.HasKeyboardFocus } 'focused SFTP divider'
    [TerminalWindowInput]::PressKeys($handle, 40)
    try {
        $null = Wait-For { $ratio.Current.Value -eq 55 } 'Down resizes the upper file area' 3
    } catch {
        Write-Output "SFTP split $($ratio.Current.Value) / $($ratio.Current.Maximum), focused $($grip.Current.HasKeyboardFocus)"
        throw
    }
    [TerminalWindowInput]::PressKeys($handle, 13)
    $null = Wait-For { $ratio.Current.Value -eq 50 } 'Enter restores the stacked split'
    Invoke-Button '远端按修改时间排序'
    [TerminalWindowInput]::Resize($handle, [int](800 * $dpi), $wide.Height)
    $null = Wait-For {
        (Find-Button '远端按大小排序') -and (Find-Button '本机按大小排序') -and
            !(Find-Button '远端按修改时间排序') -and !(Find-Button '本机按修改时间排序') -and
            !(Find-Button '远端排序方式') -and !(Find-Button '本机排序方式')
    } 'compact headers show only name and size even when sorted by modification time'
    [TerminalWindowInput]::Resize($handle, $wide.Width, $wide.Height)
    $null = Wait-For {
        $ratio.Current.Value -eq 56 -and (Find-Button '本机按修改时间排序')
    } 'horizontal split restored at full width'
    $rect = $grip.Current.BoundingRectangle
    [TerminalWindowInput]::MovePointer($handle, [int]($rect.Left + $rect.Width / 2), [int]($rect.Top + $rect.Height / 2))
    foreach ($click in 1..2) {
        [TerminalWindowInput]::LeftButton($true)
        [TerminalWindowInput]::LeftButton($false)
    }
    $null = Wait-For { $ratio.Current.Value -eq 50 } 'double click restores equal widths'
}

function Set-SftpLocalDirectory([string]$Path) {
    $role = [System.Windows.Automation.PropertyCondition]::new($element::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
    $address = Wait-For {
        foreach ($item in $window.FindAll($tree::Descendants, $role)) {
            if ($item.Current.Name.StartsWith('本机目录 · ') -and $item.Current.IsEnabled) { return $item.Current.Name }
        }
    } 'local directory button'
    Invoke-Button $address
    $null = Wait-For { (Find-Control '本机路径' ([System.Windows.Automation.ControlType]::Edit)).Current.HasKeyboardFocus } 'focused local address'
    Set-Field '本机路径' $Path
    [TerminalWindowInput]::Enter($handle)
    $null = Wait-For { Find-Button "本机目录 · $Path" } 'selected local directory'
}

function Test-LocalParentPosition {
    $root = [IO.Directory]::CreateDirectory((Join-Path $stage 'local-rows'))
    try {
        foreach ($i in 0..59) { $null = $root.CreateSubdirectory(('row-{0:D2}' -f $i)) }
        [IO.File]::WriteAllText((Join-Path $root.FullName 'row-54/inside.log'), 'test')
        [IO.File]::WriteAllText((Join-Path $root.FullName 'row-00/________'), 'test')
        Set-SftpLocalDirectory $root.FullName
        Test-ParentPosition '本机上级目录'
        Test-LocalBreadcrumbs $root.FullName
    } finally {
        if ($root.Parent.FullName -eq $stage -and $root.Name -eq 'local-rows') { $root.Delete($true) }
    }
}

function Test-LocalBreadcrumbs([string]$Root) {
    $item = [System.Windows.Automation.ControlType]::MenuItem
    $child = Join-Path $Root 'row-00'
    $peer = Join-Path $Root 'row-01'
    Click-VisibleButton "子目录 · $Root"
    Click-VisibleControl (Wait-For { Find-Control $child $item } 'cached local folder menu')
    $null = Wait-For { Find-Button "本机目录 · $child" } 'local subdirectory'
    # Sample only the name, between the file icon and metadata.
    $localFile = Wait-For { Find-Button '________' } 'underscore-only filename'
    Invoke-ControlRightClick $localFile
    $null = Wait-For {
        (Find-Control '在资源管理器中显示' $item) -and (Find-Control '复制路径' $item) -and
            (Find-Control '复制名称' $item) -and (Find-Control '上传到远端' $item)
    } 'local file context menu'
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { !(Find-Control '上传到远端' $item) } 'dismiss local file menu without uploading'
    $row = (Find-Button '________').Current.BoundingRectangle
    Assert-FileInk 'underscores' ($row.Left + 1.4 * $row.Height) ($row.Top + 0.2 * $row.Height) (0.7 * $row.Height)
    Click-VisibleButton "子目录 · $Root"
    Click-VisibleControl (Wait-For { Find-Control $peer $item } 'local siblings read from the parent')
    $null = Wait-For { Find-Button "本机目录 · $peer" } 'local sibling selected'
    Click-VisibleButton "转到 $Root"
    Wait-FileRow 'row-01'

    [TerminalWindowInput]::Chord($handle, @(17,76))
    $edit = [System.Windows.Automation.ControlType]::Edit
    $null = Wait-For { (Find-Control '本机路径' $edit).Current.HasKeyboardFocus } 'local address'
    Set-Field '本机路径' 'not_submitted'
    Click-VisibleButton '编辑远端路径'
    $null = Wait-For {
        !(Find-Control '本机路径' $edit) -and (Find-Control '远端路径' $edit).Current.HasKeyboardFocus
    } 'focus moved to the remote address'
    Click-VisibleButton "本机目录 · $Root"
    $null = Wait-For {
        !(Find-Control '远端路径' $edit) -and (Read-Field '本机路径') -ceq $Root
    } 'original local path after blur in both directions'
    [TerminalWindowInput]::PressKeys($handle, 27)

    $current = [IO.Path]::GetPathRoot($Root)
    $drive = [IO.DriveInfo]::GetDrives() | Where-Object {
        $_.Name -ne $current -and $_.DriveType -eq 'Fixed' -and $_.IsReady
    } | Select-Object -First 1 -ExpandProperty Name
    if (!$drive) { $drive = $current }
    Click-VisibleButton '切换驱动器'
    Click-VisibleControl (Wait-For { Find-Control $drive $item } 'assigned drive')
    $null = Wait-For {
        (Find-Button "本机目录 · $drive") -and !(Find-Button '本机上级目录') -and
            !(Find-Button '本机上一级').Current.IsEnabled
    } 'no parent above a Windows volume'
    Write-Output "PASS local breadcrumbs, siblings, address blur in both panes and drive $current to $drive"
}

function Wait-SftpRowOrder([string]$First, [string]$Second) {
    $null = Wait-For {
        $a = Find-Button $First
        $b = Find-Button $Second
        $a -and $b -and $a.Current.BoundingRectangle.Top -lt $b.Current.BoundingRectangle.Top
    } "file '$First' above '$Second'"
}

function Test-SftpRoundTrip([SshTestLink]$TransferLink, [string]$Title) {
    $name = '构建 产物.bin'
    $send = [IO.Directory]::CreateDirectory((Join-Path $stage 'send')).FullName
    $receive = [IO.Directory]::CreateDirectory((Join-Path $stage 'receive')).FullName
    $source = Join-Path $send $name
    $saved = Join-Path $receive $name
    $previous = Join-Path $send 'before.txt'
    try {
        [IO.File]::WriteAllText($previous, 'previous row')
        [IO.File]::Copy($payload, $source)
        Set-SftpLocalDirectory $send
        Click-VisibleButton 'before.txt'
        Wait-FileRow 'before.txt'
        Invoke-Button '本机按大小排序'
        Wait-SftpRowOrder $name 'before.txt'
        Wait-FileRow 'before.txt'
        [TerminalWindowInput]::PressKeys($handle, 117)
        [TerminalWindowInput]::Chord($handle, @(17,76))
        $null = Wait-RemoteAddress
        [TerminalWindowInput]::PressKeys($handle, @(27,117))
        Wait-FileRow 'before.txt'
        $TransferLink.HoldReplies()
        try {
            [TerminalWindowInput]::PressKeys($handle, @(38,13))
            $null = Wait-For { $TransferLink.HoldingReply -and (Find-Button '取消传输') } 'pending SFTP upload'
            Invoke-Button '关闭标签页'
            Invoke-Button '取消'
            $null = Wait-For { !(Find-Button '中断并关闭') -and (Find-Button '取消传输') } 'transfer survived cancelling close'
            Stop-DockedUpload $Title "$keyHome/$remote" $source $link
        } finally { $TransferLink.ResumeReplies() }
        Return-ToCancelledUpload $Title "$keyHome/$remote/$name"
        $TransferLink.HoldReplies()
        try {
            Invoke-Button '上传'
            $null = Wait-For { $TransferLink.HoldingReply -and (Find-Button '取消传输') } 'retry waiting for an SFTP reply'
            Select-Shell '命令提示符'
            $null = Wait-Text '>\s*$'
            [TerminalWindowInput]::Chord($handle, @(18,115))
            $null = Wait-For {
                (Find-Button '中断并关闭') -and $window.FindFirst($tree::Descendants, (Named '中断传输并关闭窗口中的 2 个终端？'))
            } 'one warning for both terminals and the background SFTP upload'
            [TerminalWindowInput]::PressKeys($handle, 27)
            Focus-Terminal
            [TerminalWindowInput]::Chord($handle, @(17,16,87))
            Wait-Tab "SFTP · $Title"
            $null = Wait-For { !(Find-Button '中断并关闭') -and (Find-Button '取消传输') } 'upload survived closing the local shell'
            $original = $handle
            [TerminalWindowInput]::Chord($handle, @(17,18,16,78))
            Wait-Workspace $original
            Wait-Tab "SFTP · $Title"
            $null = Wait-For { Find-Button '取消传输' } 'upload followed the SFTP window'
            [WorkspaceWindows]::Close($handle, $process.Id)
            $null = Wait-For { Find-Button '中断并关闭' } 'detached window protects its upload'
            Invoke-Button '取消'
            $null = Wait-For { !(Find-Button '中断并关闭') -and (Find-Button '取消传输') } 'upload still active after cancelling window close'
        } finally { $TransferLink.ResumeReplies() }

        $null = Wait-For {
            $window.FindAll($tree::Descendants, (Button-Condition $name)).Count -eq 2 -and (Find-Button '上传').Current.IsEnabled
        } 'uploaded file in both panes and the same local selection'
        $dpi = [TerminalWindowInput]::GetDpiForWindow($handle) / 96
        [TerminalWindowInput]::Resize($handle, [int](1080 * $dpi), $window.Current.BoundingRectangle.Height)
        Invoke-Button '远端按修改时间排序'
        [IO.File]::WriteAllText($source, 'keep-local')
        Invoke-Button '上传'
        Resolve-SftpConflict '远端'
        Invoke-RemoteConflictRow $name
        Resolve-SftpConflict '本机'
        if ([IO.File]::Exists((Join-Path $send 'anchor.txt'))) { throw 'Downloaded the previously selected file' }
        if ([IO.File]::ReadAllText($source) -cne 'keep-local') { throw 'Download replaced the local file' }

        Set-SftpLocalDirectory $receive
        Click-VisibleButton 'anchor.txt'
        Wait-FileRow 'anchor.txt'
        Wait-SftpRowOrder $name 'anchor.txt'
        Invoke-Button '远端按修改时间排序'
        Wait-SftpRowOrder 'anchor.txt' $name
        Wait-FileRow 'anchor.txt'
        [TerminalWindowInput]::PressKeys($handle, @(40,13))
        $null = Wait-For {
            if ([IO.File]::Exists((Join-Path $receive 'anchor.txt'))) { throw 'Enter downloaded the previously selected row' }
            [IO.File]::Exists($saved) -and $window.FindAll($tree::Descendants, (Button-Condition $name)).Count -eq 2
        } 'downloaded file in the other local directory and the refreshed local list'
        if ((Get-FileHash -LiteralPath $saved).Hash -ne (Get-FileHash -LiteralPath $payload).Hash) {
            throw 'Remote file changed on collision or downloaded bytes differ'
        }
        Disconnect-SftpAtConflict $TransferLink $name
    } finally {
        [IO.File]::Delete((Join-Path $send 'anchor.txt'))
        [IO.File]::Delete((Join-Path $receive 'anchor.txt'))
        [IO.File]::Delete($previous)
        [IO.File]::Delete($source)
        [IO.File]::Delete($saved)
        [IO.Directory]::Delete($send)
        [IO.Directory]::Delete($receive)
    }
}

function Test-SftpWorkspace {
    . (Join-Path $PSScriptRoot 'sftp-export.ps1')
    $keyTitle = "$($fixture.key_user)@127.0.0.1:$port"
    $passwordTitle = "$($fixture.password_user)@127.0.0.1:$port"
    Invoke-Button '新建标签页'
    Set-Field '主机' '127.0.0.1'
    Set-Field '端口' ([string]$port)
    Set-Field '用户名' $fixture.password_user
    $credential = Import-Clixml -LiteralPath (Join-Path $Lab 'password.clixml')
    Enter-Secret ($credential.GetNetworkCredential().Password)
    Select-TabItem 'SFTP 文件'
    Wait-Tab 'SFTP 连接'
    if (Find-Button '终端选项') { throw 'SFTP login offered shell-specific options' }
    [TerminalWindowInput]::Enter($handle)
    $direct = Accept-TestLink
    try {
        Wait-SftpWorkspace $passwordTitle
        Test-SftpLayout
        Test-LocalParentPosition
        Invoke-Button '关闭标签页'
        Wait-Tab $keyTitle
    } finally { $direct.Dispose() }

    [TerminalWindowInput]::Chord($handle, @(17,16,83))
    Wait-Tab 'SFTP 连接'
    Set-Field '主机' '127.0.0.1'
    Set-Field '端口' ([string]$port)
    Set-Field '用户名' $fixture.key_user
    Select-TabItem '私钥登录'
    Set-Field '私钥文件' $fixture.private_key
    Select-TabItem 'SSH 终端'
    Wait-Tab '新建连接'
    Invoke-Button '连接'
    $origin = Accept-TestLink
    $remote = "$directory/standalone"
    try {
        Invoke-FixtureCommand "mkdir -- '$remote' '$remote/sidebar' '$remote/targets' && touch -t 200001010000 '$remote/anchor.txt' '$remote/sidebar/other.txt'"
        Wait-Tab "$keyTitle · 2"
        Wait-SessionStatus $keyTitle
        Invoke-Button '远端文件'
        Invoke-Button '编辑远端路径'
        $null = Wait-RemoteAddress
        Submit-RemoteAddress "~/$remote"
        Wait-FileRow 'sidebar'
        [TerminalWindowInput]::PressKeys($handle, 9)
        Wait-FileRow 'targets'
        [TerminalWindowInput]::PressKeys($handle, @(115,13))
        $null = Wait-For { Find-Button "子目录 · $keyHome/$remote/targets" } 'Enter opens the focused folder after Tab'
        Click-VisibleButton '远端上级目录'
        Wait-FileRow '远端上级目录'
        [TerminalWindowInput]::PressKeys($handle, 13)
        Wait-FileRow 'targets'
        Test-ExternalSidebar
        Test-SftpFolderPicker
        Test-RemoteEditor $remote -Sidebar
        Invoke-Button '在独立 SFTP 中打开'
        Wait-SftpWorkspace $keyTitle
        Confirm-RemoteDirectory "$keyHome/$remote"
        if ((Find-Button '后退').Current.IsEnabled) { throw 'Standalone tab inherited side panel history' }
        Select-TabItem "$keyTitle · 2"
        Wait-SessionStatus $keyTitle
        Test-IndependentEditors $keyTitle
        Invoke-ButtonDoubleClick 'targets'
        Invoke-SftpExport -Row '外部 文件.bin' -Expected @{ '外部 文件.bin' = [IO.File]::ReadAllBytes($payload) }
        Invoke-Button '上一级'
        $null = Wait-For { (Find-Button 'targets').Current.IsEnabled } 'parent after sidebar export'
        Write-Output 'PASS SSH sidebar exported the original 2 MiB file under its Unicode name'
        Invoke-ButtonDoubleClick '远端上级目录'
        $null = Wait-For { (Find-Button 'standalone').Current.IsEnabled } 'parent in the SSH sidebar'
        Invoke-Button '关闭标签页'
        Wait-SftpWorkspace $keyTitle
        Confirm-RemoteDirectory "$keyHome/$remote"
        $terminalWindow = $handle
        Test-RemoteEditor $remote
        Test-SftpConflictChoices $origin $keyTitle
        Test-ExternalSftp
        Test-SftpSelection
        Test-SftpDrop
        Test-SftpRoundTrip $origin $keyTitle
        Invoke-Button '重新连接'
        $origin = Accept-TestLink
        Wait-SftpWorkspace $keyTitle
        Confirm-RemoteDirectory "$keyHome/$remote"
        if ((Find-Button '待处理任务') -or (Find-Button '覆盖')) { throw 'Reconnect inherited an obsolete overwrite request' }
        Write-Output 'PASS disconnect cancelled a pending overwrite, reconnect kept the directory without an obsolete conflict'

        $export = @{ '构建 产物.bin' = [IO.File]::ReadAllBytes($payload) }
        Invoke-SftpExport -Row '构建 产物.bin' -Expected $export -Disconnect $origin
        Write-Output 'PASS a connection lost after the first 64 KiB failed the Windows stream'
        Invoke-Button '重新连接'
        $origin = Accept-TestLink
        Wait-SftpWorkspace $keyTitle
        Confirm-RemoteDirectory "$keyHome/$remote"
        $moved = $handle
        Invoke-Button '关闭标签页'
        Wait-Tab '新建连接'
        Close-OriginalWorkspace $moved
        Wait-Workspace $moved
        if ($handle -ne $terminalWindow) { throw 'Closing SFTP did not return to the original SSH window' }
        Wait-Tab $keyTitle
        Focus-Terminal
        Write-Output 'PASS standalone SFTP, private-key sidebar isolation, cancellation, moving a pending upload, window close confirmation, no overwrite, byte equality and reconnect'
    } finally {
        $origin.Dispose()
        Invoke-FixtureCommand "find '$remote' -depth -delete"
    }
}
