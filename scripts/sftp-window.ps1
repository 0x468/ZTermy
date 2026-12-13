function Wait-SftpWorkspace([string]$Title) {
    Wait-Tab "SFTP · $Title"
    $null = Wait-For {
        (Find-Control '本机文件' ([System.Windows.Automation.ControlType]::ToolBar)) -and
            (Find-Control '远端文件' ([System.Windows.Automation.ControlType]::ToolBar)) -and
            (Find-Button '新建文件夹').Current.IsEnabled
    } 'both SFTP panes and the remote listing'
    if ((Find-Control '终端' ([System.Windows.Automation.ControlType]::Document)) -or (Find-Button '在独立 SFTP 中打开')) {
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
    [TerminalWindowInput]::Resize($handle, $wide.Width, $wide.Height)
    $null = Wait-For { $ratio.Current.Value -eq 56 } 'horizontal split restored'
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

function Wait-SftpConflict([string]$Side) {
    $text = [System.Windows.Automation.PropertyCondition]::new($element::ControlTypeProperty, [System.Windows.Automation.ControlType]::Text)
    $null = Wait-For {
        if ([IO.File]::Exists((Join-Path $send 'anchor.txt'))) { throw 'Downloaded the previously selected file' }
        foreach ($label in $window.FindAll($tree::Descendants, $text)) {
            if ($label.Current.Name -like "$($Side)已有同名文件*") { return $true }
        }
    } "no overwrite on $Side"
}

function Wait-SftpRowOrder([string]$First, [string]$Second) {
    $null = Wait-For {
        $a = Find-Button $First
        $b = Find-Button $Second
        $a -and $b -and $a.Current.BoundingRectangle.Top -lt $b.Current.BoundingRectangle.Top
    } "file '$First' above '$Second'"
}

function Move-SftpFile([string]$From, [string]$To, [switch]$Cancel) {
    $a = (Wait-For { Find-Button $From } "source $From").Current.BoundingRectangle
    $b = (Wait-For { Find-Button $To } "target $To").Current.BoundingRectangle
    Move-SplitItem ($a.Left + $a.Width / 2) ($a.Top + $a.Height / 2) ($b.Left + $b.Width / 2) ($b.Top + $b.Height / 2) -Cancel:$Cancel
}

function Test-SftpScrollDrop {
    Invoke-FixtureCommand ('cd {0}/targets && mkdir aaa && for i in $(seq -w 0 39); do mkdir group-$i; done' -f $remote)
    Invoke-Button 'targets'
    $null = Wait-For { Find-Button 'aaa' } 'unfiltered first directory'
    [TerminalWindowInput]::Chord($handle, @(17,70))
    Wait-FileFilter
    [TerminalWindowInput]::Text($handle, 'group-')
    $null = Wait-For { !(Find-Button 'aaa') -and (Find-Button 'group-00') } 'filtered directories'
    $from = (Find-Button 'skip.txt').Current.BoundingRectangle
    $first = (Find-Button 'group-00').Current.BoundingRectangle
    $grip = (Find-Control '本机文件区比例' ([System.Windows.Automation.ControlType]::Slider)).Current.BoundingRectangle
    $x = $from.Left + $from.Width / 2
    $y = $from.Top + $from.Height / 2
    $tx = $first.Left + 80
    $ty = $grip.Bottom - 8 * $dpi
    foreach ($cancel in 'Escape', 'middle click') {
        [TerminalWindowInput]::MovePointer($handle, $x, $y)
        [TerminalWindowInput]::LeftButton($true)
        try {
            [TerminalWindowInput]::MovePointer($handle, $x + 30, $y)
            [TerminalWindowInput]::MovePointer($handle, $tx, $ty)
            $null = Wait-For { !(Find-Button 'group-00') -and (Find-Button 'group-20') } 'stationary pointer scrolls the destination'
            if ($cancel -eq 'Escape') {
                [TerminalWindowInput]::PressKeys($handle, 27)
            } else {
                # WM_MBUTTONDOWN / UP with the primary button still held.
                [TerminalWindowInput]::Pointer($handle, 0x207, $tx, $ty, 17)
                [TerminalWindowInput]::Pointer($handle, 0x208, $tx, $ty, 1)
            }
        } finally {
            [TerminalWindowInput]::LeftButton($false)
        }
        $null = Wait-For { (Find-Button 'group-00').Current.BoundingRectangle.Top -eq $first.Top } "$cancel restores the scroll offset"
    }
    [TerminalWindowInput]::PressKeys($handle, @(40,35))
    Wait-FileRow 'group-39'
    Move-SftpFile 'skip.txt' 'group-37'
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named 'skip.txt · 9 B 已完成')) } 'upload into scrolled directory'
    Invoke-FixtureCommand ('cd {0}/targets && test "$(find . -name skip.txt)" = ./group-37/skip.txt && grep -qx untouched group-37/skip.txt' -f $remote)
    Move-SftpFile 'skip.txt' 'group-37'
    Wait-SftpConflict '远端'
    Invoke-Button '上一级'
    $null = Wait-For { (Find-Button 'anchor.txt').Current.IsEnabled } 'remote parent after filtered upload'
    Write-Output 'PASS stationary edge scroll, Escape restores position, filtered folder target and remote collision'
}

function Test-SftpDrop {
    $wide = $window.Current.BoundingRectangle
    $send = [IO.Directory]::CreateDirectory((Join-Path $stage 'drop')).FullName
    $name = '拖放 样本.bin'
    $file = Join-Path $send $name
    $marker = Join-Path $send 'skip.txt'
    try {
        [IO.File]::WriteAllText($marker, 'untouched')
        [IO.File]::Copy($payload, $file)
        Set-SftpLocalDirectory $send
        Invoke-Button 'skip.txt'
        Wait-FileRow 'skip.txt'
        Move-SftpFile 'skip.txt' 'anchor.txt' -Cancel
        Move-SftpFile $name 'sidebar'
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named "$name · 2.0 MiB 已完成")) } 'upload to the child directory'
        Invoke-FixtureCommand "test ! -e '$remote/skip.txt' && test ! -e '$remote/sidebar/skip.txt'"

        [IO.File]::Delete($file)
        Invoke-Button '刷新本机文件'
        $null = Wait-For { !(Find-Button $name) } 'file absent from both parent directories'
        Invoke-Button 'sidebar'
        $null = Wait-For { (Find-Button $name).Current.IsEnabled } 'uploaded file in the remote subdirectory'
        $dpi = [TerminalWindowInput]::GetDpiForWindow($handle) / 96
        [TerminalWindowInput]::Resize($handle, [int](540 * $dpi), $wide.Height)
        $null = Wait-For {
            (Find-Button $name).Current.BoundingRectangle.Top -gt (Find-Button 'skip.txt').Current.BoundingRectangle.Bottom
        } 'file rows in stacked panes'

        # A collision appearing after the last listing must still prevent replacement.
        [IO.File]::WriteAllText($file, 'keep')
        Move-SftpFile $name 'skip.txt'
        Wait-SftpConflict '本机'
        if ([IO.File]::ReadAllText($file) -cne 'keep') { throw 'Drop overwrote a local file' }
        [IO.File]::Delete($file)
        Move-SftpFile $name 'skip.txt'
        $null = Wait-For { $window.FindAll($tree::Descendants, (Button-Condition $name)).Count -eq 2 } 'download into the current local directory'
        if ((Get-FileHash -LiteralPath $file).Hash -ne (Get-FileHash -LiteralPath $payload).Hash -or
            [IO.File]::ReadAllText($marker) -cne 'untouched') { throw 'Drop changed the payload or the file under the pointer' }
        Invoke-Button '上一级'
        $null = Wait-For { (Find-Button 'anchor.txt').Current.IsEnabled } 'remote parent restored'
        Write-Output 'PASS SFTP drag cancellation, unselected file into a folder, stacked download over a file, collision and byte equality'
        [TerminalWindowInput]::Resize($handle, $wide.Width, $wide.Height)
        $null = Wait-For { (Find-Button '上传').Current.BoundingRectangle.Top -eq (Find-Button '下载').Current.BoundingRectangle.Top } 'side-by-side lists'
        Test-SftpScrollDrop
    } finally {
        [IO.File]::Delete($file)
        [IO.File]::Delete($marker)
        [IO.Directory]::Delete($send)
    }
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
        Invoke-Button 'before.txt'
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
        Invoke-Button '远端按修改时间排序'
        [IO.File]::WriteAllText($source, 'keep-local')
        Invoke-Button '上传'
        Wait-SftpConflict '远端'
        $rows = $window.FindAll($tree::Descendants, (Button-Condition $name)) | Sort-Object { $_.Current.BoundingRectangle.Left }
        $rows[1].GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
        Invoke-Button '下载'
        Wait-SftpConflict '本机'
        if ([IO.File]::ReadAllText($source) -cne 'keep-local') { throw 'Download replaced the local file' }

        Set-SftpLocalDirectory $receive
        Invoke-Button 'anchor.txt'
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
    $keyTitle = "$($fixture.key_user)@127.0.0.1:$port"
    $passwordTitle = "$($fixture.password_user)@127.0.0.1:$port"
    [TerminalWindowInput]::Chord($handle, @(17,16,83))
    Wait-Tab 'SFTP 连接'
    Set-Field '主机' '127.0.0.1'
    Set-Field '端口' ([string]$port)
    Set-Field '用户名' $fixture.password_user
    if (Find-Button '终端选项') { throw 'SFTP login offered shell-specific options' }
    $credential = Import-Clixml -LiteralPath (Join-Path $Lab 'password.clixml')
    Enter-Secret ($credential.GetNetworkCredential().Password)
    [TerminalWindowInput]::Enter($handle)
    $direct = Accept-TestLink
    try {
        Wait-SftpWorkspace $passwordTitle
        Test-SftpLayout
        Invoke-Button '关闭标签页'
        Wait-Tab $keyTitle
    } finally { $direct.Dispose() }

    Invoke-Button '新建标签页'
    Set-Field '主机' '127.0.0.1'
    Set-Field '端口' ([string]$port)
    Set-Field '用户名' $fixture.key_user
    Select-TabItem '私钥登录'
    Set-Field '私钥文件' $fixture.private_key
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
        Invoke-Button '在独立 SFTP 中打开'
        Wait-SftpWorkspace $keyTitle
        Confirm-RemoteDirectory "$keyHome/$remote"
        if ((Find-Button '后退').Current.IsEnabled) { throw 'Standalone tab inherited side panel history' }
        Select-TabItem "$keyTitle · 2"
        Wait-SessionStatus $keyTitle
        Invoke-Button '上一级'
        $null = Wait-For { (Find-Button 'standalone').Current.IsEnabled } 'parent in the SSH sidebar'
        Invoke-Button '关闭标签页'
        Wait-SftpWorkspace $keyTitle
        Confirm-RemoteDirectory "$keyHome/$remote"
        $terminalWindow = $handle
        Test-SftpDrop
        Test-SftpRoundTrip $origin $keyTitle

        $origin.Dispose()
        Invoke-Button '重新连接'
        $origin = Accept-TestLink
        Wait-SftpWorkspace $keyTitle
        Confirm-RemoteDirectory "$keyHome/$remote"
        $moved = $handle
        Invoke-Button '关闭标签页'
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
