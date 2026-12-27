function Resolve-SftpConflict([string]$Side, [string]$Action = '跳过', [switch]$Batch, [switch]$Remember) {
    $null = Wait-For {
        (Find-Button '覆盖') -and (Find-Button '跳过') -and
            $window.FindFirst($tree::Descendants, (Named "$($Side)已有同名文件"))
    } "$Side overwrite prompt"
    if ($Batch -or $Remember) {
        $label = if ($Batch) { '应用于本批次' } else { '不再询问' }
        $role = [System.Windows.Automation.ControlType]::CheckBox
        $box = Wait-For { Find-Control $label $role } $label
        Click-VisibleControl $box
        $null = Wait-For {
            (Find-Control $label $role).GetCurrentPropertyValue([System.Windows.Automation.TogglePattern]::ToggleStateProperty) -eq [System.Windows.Automation.ToggleState]::On
        } "checked $label"
    }
    if ($Action -eq 'Escape') {
        [TerminalWindowInput]::PressKeys($handle, 27)
    } else {
        Invoke-Button $Action
    }
    $null = Wait-For { !(Find-Button '覆盖') -and !(Find-Button '取消传输') } "transfer ended after $Action"
}

function Invoke-RemoteConflictRow([string]$Name) {
    $rows = $window.FindAll($tree::Descendants, (Button-Condition $Name)) | Sort-Object { $_.Current.BoundingRectangle.Left }
    $rows[1].GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
}

function Disconnect-SftpAtConflict([SshTestLink]$TransferLink, [string]$Name) {
    Invoke-RemoteConflictRow $Name
    $null = Wait-For { Find-Button '覆盖' } 'open conflict before disconnect'
    $TransferLink.Dispose()
    $null = Wait-For {
        !(Find-Button '覆盖') -and !(Find-Button '取消传输') -and (Find-Button '重新连接')
    } 'disconnect dismissed the obsolete overwrite prompt and its pending job'
}

function Test-HiddenSidebarConflict([string]$Source, [SshTestLink]$TransferLink, [string]$Title) {
    $TransferLink.HoldReplies()
    try {
        Send-FileToRow $Source 'targets'
        $null = Wait-For { $TransferLink.HoldingReply -and (Find-Button '取消传输') } 'sidebar upload waiting for a reply'
        Invoke-Button '收起文件'
        $null = Wait-For { (Find-Button '远端文件') -and !(Find-Button '上传') } 'file panel hidden'
    } finally { $TransferLink.ResumeReplies() }
    $wide = $window.Current.BoundingRectangle
    try {
        [TerminalWindowInput]::Resize($handle, 540, $wide.Height)
        Invoke-Button '待处理任务 · 1 个标签页未读'
        Invoke-Button "转到 $Title · 待确认覆盖"
        Resolve-SftpConflict '远端' -Action 'Escape'
        $null = Wait-For { (Find-Button '上传').Current.IsEnabled -and !(Find-Button '待处理任务') } 'jump restored the collapsed file panel'
    } finally { [TerminalWindowInput]::Resize($handle, $wide.Width, $wide.Height) }
    $null = Wait-For { (Find-Button 'targets') -and (Find-Button '收起文件') } 'sidebar still open after widening'
}

function Test-BackgroundConflict([SshTestLink]$TransferLink, [string]$Title) {
    $TransferLink.HoldReplies()
    try {
        Invoke-Button '上传'
        $null = Wait-For { $TransferLink.HoldingReply -and (Find-Button '取消传输') } 'pending overwrite check'
        Select-Shell '命令提示符'
        $null = Wait-Text '>\s*$'
    } finally { $TransferLink.ResumeReplies() }
    $bell = '待处理任务 · 1 个标签页未读'
    $null = Wait-For {
        if (Find-Button '覆盖') { throw 'Background upload interrupted the active shell' }
        Find-Button $bell
    } 'background overwrite notification'
    Send-Line 'echo PANE-%PROCESSOR_ARCHITECTURE%'
    $null = Wait-Text 'PANE-AMD64'
    Invoke-Button $bell
    Invoke-Button "转到 SFTP · $Title · $keyHome/$remote · 待确认覆盖"
    Wait-Tab "SFTP · $Title"
    Resolve-SftpConflict '远端' 'Escape'
    $null = Wait-For { !(Find-Button $bell) -and !(Find-Button '待处理任务') } 'dismissed transfer alert'
    Select-TabItem '命令提示符'
    Wait-Tab '命令提示符'
    Focus-Terminal
    [TerminalWindowInput]::Chord($handle, @(17,16,87))
    Wait-Tab "SFTP · $Title"
}

function Test-SftpConflictChoices([SshTestLink]$TransferLink, [string]$Title) {
    $send = [IO.Directory]::CreateDirectory((Join-Path $stage 'collisions')).FullName
    $name = 'same_name.txt'
    $path = Join-Path $send $name
    try {
        [IO.File]::WriteAllText($path, 'v1')
        Set-SftpLocalDirectory $send
        Click-VisibleButton $name
        Wait-FileRow $name
        Invoke-Button '上传'
        $null = Wait-For {
            $window.FindAll($tree::Descendants, (Button-Condition $name)).Count -eq 2 -and (Find-Button '上传').Current.IsEnabled
        } 'initial copy'
        [IO.File]::WriteAllText($path, 'updated')
        Test-BackgroundConflict $TransferLink $Title
        Invoke-FixtureCommand "printf v1 | cmp - '$remote/$name'"
        'PASS upload conflict kept the foreground shell typing, jumped to the waiting SFTP and cancelled without writing'
        Invoke-Button '上传'
        Resolve-SftpConflict '远端' '覆盖' -Remember
        Invoke-FixtureCommand "printf updated | cmp - '$remote/$name'"
        [IO.File]::WriteAllText($path, 'next-version')
        Invoke-Button '上传'
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named "$name · 12 B 已完成")) } 'remembered overwrite'
        Invoke-FixtureCommand "printf next-version | cmp - '$remote/$name'"

        [IO.File]::WriteAllText($path, 'local')
        Invoke-RemoteConflictRow $name
        Resolve-SftpConflict '本机' '跳过' -Remember
        if ([IO.File]::ReadAllText($path) -ne 'local') { throw 'Skipped download replaced the original' }

        [TerminalWindowInput]::Chord($handle, @(17,188))
        Select-SettingsCategory '文件管理'
        Click-VisibleButton '重置上传同名处理'
        Click-VisibleButton '重置下载同名处理'
        $null = Wait-For { !(Find-Button '重置下载同名处理') } 'reset both conflict preferences'
        [TerminalWindowInput]::PressKeys($handle, 27)
        $null = Wait-For { !(Find-Button '双击') } 'closed settings'
        Invoke-RemoteConflictRow $name
        Resolve-SftpConflict '本机' '覆盖'
        if ([IO.File]::ReadAllText($path) -ne 'next-version') { throw 'Confirmed download did not replace the original' }
        'PASS remembered upload overwrite, independent download skip, reset to ask and confirmed download replacement'
    } finally {
        [IO.File]::Delete($path)
        [IO.Directory]::Delete($send)
        Invoke-FixtureCommand "rm -f -- '$remote/$name'"
    }
}
