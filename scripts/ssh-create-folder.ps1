function Test-CreateFolder([string]$Directory, [string]$Payload, [SshTestLink]$Link) {
    $root = "$Directory/create"
    $folder = '构建 产物'
    $name = [IO.Path]::GetFileName($Payload)
    Invoke-FixtureCommand "mkdir -- '$root'"
    try {
        Invoke-FixtureCommand "mkdir -- '$root/stable' && touch '$root/other.log'"
        Invoke-Button '远端文件'
        Edit-RemoteAddress
        Submit-RemoteAddress "~/$root"
        Wait-FileRow 'stable'

        [TerminalWindowInput]::Chord($handle, @(17,70))
        Wait-FileFilter
        [TerminalWindowInput]::Text($handle, 'stable')
        $null = Wait-For { !(Find-Button 'other.log') } 'filtered directory'
        Invoke-Button '新建文件夹'
        Set-Field '文件夹名称' 'stable/discard'
        $null = Wait-For {
            $window.FindFirst($tree::Descendants, (Named '请输入名称，不能使用路径')) -and
                !(Find-Button '创建并打开').Current.IsEnabled
        } 'single folder name required'
        # Keep Enter and the edit on the same input queue. UIA SetValue can overtake SendInput.
        [TerminalWindowInput]::PressKeys($handle, (@(13,36) + @(46) * 'stable/'.Length))
        $null = Wait-For {
            $field = Find-Control '文件夹名称' ([System.Windows.Automation.ControlType]::Edit)
            $field -and $field.Current.HasKeyboardFocus -and
                $field.GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty) -ceq 'discard' -and
                (Find-Button '创建并打开').Current.IsEnabled
        } 'rejected path remains editable before Escape'
        [TerminalWindowInput]::PressKeys($handle, 27)
        Wait-FileFilter
        if (Find-Button 'other.log') { throw 'Cancelling folder creation cleared the filter' }

        # Create a conflict after listing so a cached name check cannot resolve it.
        Invoke-FixtureCommand "printf kept > '$root/$name'"
        [TerminalWindowInput]::Chord($handle, @(17,16,78))
        foreach ($duplicate in 'stable',$name) {
            Set-Field '文件夹名称' $duplicate
            $null = Wait-For { !$window.FindFirst($tree::Descendants, (Named '名称已存在')) } 'cleared conflict'
            [TerminalWindowInput]::PressKeys($handle, 13)
            $null = Wait-For {
                $field = Find-Control '文件夹名称' ([System.Windows.Automation.ControlType]::Edit)
                $field -and $field.Current.HasKeyboardFocus -and
                    $field.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value -ceq $duplicate -and
                    $window.FindFirst($tree::Descendants, (Named '名称已存在'))
            } "editable name after collision with '$duplicate'"
        }
        Set-Field '文件夹名称' $folder
        $Link.HoldReplies()
        try {
            Invoke-Button '创建并打开'
            $null = Wait-For { $Link.HoldingReply } 'folder creation awaiting confirmation'
            [TerminalWindowInput]::PressKeys($handle, 27)
            Focus-Terminal
        } finally { $Link.ResumeReplies() }
        Invoke-Button '远端文件'
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '空目录')) } 'new folder opened'
        Select-Upload $Payload
        Wait-FileRow $name
        $hash = (Get-FileHash -LiteralPath $Payload).Hash
        Invoke-FixtureCommand "test ! -e '$root/stable/discard' && test ! -e '$root/discard' && printf kept | cmp - '$root/$name' && echo '$hash  $root/$folder/$name' | sha256sum -c --status"
        [TerminalWindowInput]::Chord($handle, @(18,38))
        Wait-FileRow $folder
        [TerminalWindowInput]::PressKeys($handle, 113)
        Set-Field '新名称' 'discard'
        [TerminalWindowInput]::PressKeys($handle, 27)
        Wait-FileRow $folder
        Open-FileMenu $folder
        Click-VisibleControl (Find-Control '重命名' ([System.Windows.Automation.ControlType]::MenuItem))
        $null = Wait-For {
            (Find-Control '新名称' ([System.Windows.Automation.ControlType]::Edit)).Current.HasKeyboardFocus
        } 'rename from the folder menu'
        [TerminalWindowInput]::TypeAndConfirm($handle, '发布 目录')
        Wait-FileRow '发布 目录'
        [TerminalWindowInput]::Chord($handle, @(18,37))
        Wait-FileRow $name
        [TerminalWindowInput]::Chord($handle, @(18,39))
        Wait-FileRow '发布 目录'
        Write-Output 'PASS cancelled F2, renamed a directory from its menu and revisited its file through Back and Forward'
        Edit-RemoteAddress
        Submit-RemoteAddress '~'
        $null = Wait-For { Find-Button $Directory } 'account home before removing the new folder'
        Invoke-Button '收起文件'
        Focus-Terminal
        Write-Output 'PASS folder cancellation, name conflicts, upload to the new folder and Alt+Up selection'
    } finally {
        Invoke-FixtureCommand "find '$root' -depth -delete"
    }
}
