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
        Invoke-FixtureCommand ('cd {0}/stable && mkdir $(seq -f row-%02g 0 59) && touch row-54/inside.log' -f $root)
        [TerminalWindowInput]::Enter($handle)
        Wait-FileRow 'row-00'
        Test-ParentPosition '远端上级目录'
        [TerminalWindowInput]::Chord($handle, @(18,37))
        Wait-FileRow 'inside.log'
        [TerminalWindowInput]::Chord($handle, @(18,39))
        Wait-FileRow 'row-54'
        [TerminalWindowInput]::Chord($handle, @(18,38))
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
        $wide = $window.Current.BoundingRectangle
        [TerminalWindowInput]::Resize($handle, 540, 510)
        $null = Wait-For { Find-Tab '终端面板' } 'compact file panel'
        Test-NameDraft '文件夹名称'
        [TerminalWindowInput]::PressKeys($handle, 27)
        Wait-FileFilter
        Invoke-Button '新建文件'
        Set-Field '文件名称' 'discard.conf'
        Invoke-Button '取消新建文件'
        Wait-FileFilter
        [TerminalWindowInput]::Resize($handle, $wide.Width, $wide.Height)
        $null = Wait-For { Find-Control '终端' ([System.Windows.Automation.ControlType]::Document) } 'wide SSH layout'
        if (Find-Button 'other.log') { throw 'Cancelling creation cleared the filter' }

        # Create a conflict after listing so a cached name check cannot resolve it.
        Invoke-FixtureCommand "printf kept > '$root/$name'"
        [TerminalWindowInput]::Chord($handle, @(17,16,78))
        Assert-NameTaken '文件夹名称' 'stable'
        Assert-NameTaken '文件夹名称' $name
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
        Test-NameDraft '新名称'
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
        Test-BackgroundFile $root $Link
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

function Test-FileIcons {
    # UI Automation exposes the button even if its SVG is missing from the executable.
    Add-Type -AssemblyName System.Drawing
    foreach ($name in '新建文件', '新建文件夹', '上传文件夹', '上传', '定位终端目录') {
        $bounds = (Find-Button $name).Current.BoundingRectangle
        $side = [int]($bounds.Height * 0.6)
        $left = [int]($bounds.Left + ($bounds.Width - $side) / 2)
        $top = [int]($bounds.Top + ($bounds.Height - $side) / 2)
        $bitmap = [Drawing.Bitmap]::new($side, $side)
        $graphics = [Drawing.Graphics]::FromImage($bitmap)
        try {
            $null = Wait-For {
                $graphics.CopyFromScreen($left, $top, 0, 0, $bitmap.Size)
                $background = $bitmap.GetPixel(0, 0).GetBrightness()
                for ($y = 0; $y -lt $side; $y++) {
                    for ($x = 0; $x -lt $side; $x++) {
                        if ([Math]::Abs($bitmap.GetPixel($x, $y).GetBrightness() - $background) -gt 0.2) { return $true }
                    }
                }
            } "visible icon inside $name"
        } finally {
            $graphics.Dispose()
            $bitmap.Dispose()
        }
    }
    Write-Output 'PASS file actions and shell location rendered visible icons'
}

function Assert-NameTaken([string]$Field, [string]$Duplicate) {
    Set-Field $Field $Duplicate
    $null = Wait-For { !$window.FindFirst($tree::Descendants, (Named '名称已存在')) } 'cleared conflict'
    [TerminalWindowInput]::PressKeys($handle, 13)
    $null = Wait-For {
        $inputField = Find-Control $Field ([System.Windows.Automation.ControlType]::Edit)
        $inputField -and $inputField.Current.HasKeyboardFocus -and
            (Read-Field $Field) -ceq $Duplicate -and
            $window.FindFirst($tree::Descendants, (Named '名称已存在'))
    } "editable name after collision with '$Duplicate'"
}

function Test-BackgroundFile([string]$Directory, [SshTestLink]$Link) {
    # Simulate concurrent creation after the directory has loaded.
    Invoke-FixtureCommand "cd '$Directory' && printf kept > present.conf && ln -s missing-target dangling"
    [TerminalWindowInput]::Chord($handle, @(17,78))
    Assert-NameTaken '文件名称' 'present.conf'
    Assert-NameTaken '文件名称' 'dangling'
    Set-Field '文件名称' 'later.conf'
    $Link.HoldReplies()
    try {
        Invoke-Button '创建并编辑'
        $null = Wait-For { $Link.HoldingReply } 'file creation awaiting confirmation'
        [TerminalWindowInput]::Chord($handle, @(17,16,69))
        Focus-Terminal
    } finally { $Link.ResumeReplies() }
    $null = Wait-For { Find-Button 'later.conf' } 'file listed without opening a background editor'
    Focus-Terminal
    Invoke-FixtureCommand "cd '$Directory' && test ! -e discard.conf && printf kept | cmp - present.conf && test -L dangling && test ! -e missing-target && test -f later.conf && test ! -s later.conf && stat -c %a later.conf | grep -qx 600"
    [TerminalWindowInput]::Chord($handle, @(17,16,69))
    Wait-FileRow 'later.conf'
    Write-Output 'PASS cancelled file creation, preserved existing file and dangling link, delayed creation left the terminal focused'
}

function Test-NameDraft([string]$Field) {
    [TerminalWindowInput]::Chord($handle, @(17,16,69))
    Focus-Terminal
    [TerminalWindowInput]::Chord($handle, @(17,16,69))
    $null = Wait-For {
        $inputField = Find-Control $Field ([System.Windows.Automation.ControlType]::Edit)
        $inputField -and $inputField.Current.HasKeyboardFocus -and (Read-Field $Field) -ceq 'discard'
    } "return to the unsent $Field draft"
}
