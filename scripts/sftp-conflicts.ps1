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

function Test-SftpConflictChoices {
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
