#Requires -Version 5.1

function Get-DockRange([string]$Name) {
    $grip = Find-Control $Name ([System.Windows.Automation.ControlType]::Slider)
    if ($grip) { $grip.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern) }
}

function Wait-PanelButton([string]$Name, [switch]$Focused) {
    $null = Wait-For {
        $item = Find-Button $Name
        # UIA exposes the full row even while it is clipped outside the client.
        if ($item -and !$item.Current.IsOffscreen -and (!$Focused -or $item.Current.HasKeyboardFocus)) {
            $r = $item.Current.BoundingRectangle
            [TerminalWindowInput]::Contains($handle, $r.X, $r.Y, $r.Width, $r.Height)
        }
    } "$Name visible in the panel (require focus: $Focused)"
}

function Confirm-DockGeometry {
    $null = Wait-For {
        $left = (Find-Tab '远端文件面板').Current.BoundingRectangle
        $right = (Find-Tab '主机目录面板').Current.BoundingRectangle
        $bottom = (Find-Tab '文件传输面板').Current.BoundingRectangle
        $terminal = $window.FindFirst($tree::Descendants, $documents).Current.BoundingRectangle
        $left -and $right -and $bottom -and $terminal -and
            $left.Right -lt $terminal.Left -and $right.Left -gt $terminal.Right -and
            $bottom.Top -gt $terminal.Bottom -and $bottom.Left -gt $left.Right -and $bottom.Right -lt $right.Left
    } 'files left, hosts right and transfers below the terminal'
}

function Test-HostDock([string]$Title) {
    Invoke-Button '保存连接'
    $null = Wait-For { Find-Button '取消保存连接' } 'saved private-key connection'
    Invoke-LayoutItem '主机目录'
    Wait-PanelButton $Title
    Click-VisibleButton $Title
    Wait-Tab "$Title · 2"
    Wait-SessionStatus $Title
    if (Find-Tab '主机目录面板') { throw 'New SSH session inherited the source host panel' }
    Invoke-Button '关闭标签页'
    Wait-Tab $Title

    $filter = Wait-For { Find-Control '筛选主机' ([System.Windows.Automation.ControlType]::Edit) } 'host filter'
    $filter.SetFocus()
    Set-Field '筛选主机' 'no-such-host.invalid'
    $null = Wait-For { !(Find-Button $Title) -and !(Find-Button "SFTP · $Title") } 'no launch action for a filtered-out host'
    Set-Field '筛选主机' ''
    $null = Wait-For { Find-Button "SFTP · $Title" } 'restored host entry'
    [TerminalWindowInput]::PressKeys($handle, 40)
    $null = Wait-For { (Find-Button $Title).Current.HasKeyboardFocus } 'Down focuses the first host'
    [TerminalWindowInput]::Chord($handle, @(18,13))
    Wait-SftpWorkspace $Title
    Invoke-Button '关闭标签页'
    Wait-Tab $Title
    Wait-SessionStatus $Title
}

function Reset-DockSize([string]$Name, [double]$Default) {
    Add-Type -AssemblyName System.Drawing,System.Windows.Forms
    $slider = Find-Control $Name ([System.Windows.Automation.ControlType]::Slider)
    $pixel = [Drawing.Bitmap]::new(1, 1)
    $capture = [Drawing.Graphics]::FromImage($pixel)
    function Read-GripColor([int]$Offset = 0) {
        # Sample the band away from the three dots, following the handle after reset.
        $r = $slider.Current.BoundingRectangle
        # Kit's 9px hit target can be centered on a half pixel. Rounding up samples the border.
        $x = [Math]::Floor($r.Left + $r.Width / 2)
        $y = [Math]::Floor($r.Top + $r.Height / 2)
        if ($r.Width -gt $r.Height) { $x += 32; $y += $Offset }
        else { $y += 32; $x += $Offset }
        $capture.CopyFromScreen([int]$x, [int]$y, 0, 0, $pixel.Size)
        $pixel.GetPixel(0, 0).ToArgb()
    }
    try {
        $rect = $slider.Current.BoundingRectangle
        $x = $rect.Left + $rect.Width / 2
        $y = $rect.Top + $rect.Height / 2
        $idle = Read-GripColor
        if ((Read-GripColor -2) -ne $idle -or (Read-GripColor 2) -ne $idle) {
            throw "Unexpected line between idle panels at $Name"
        }
        [TerminalWindowInput]::MovePointer($handle, $x, $y)
        $null = Wait-For { (Read-GripColor) -ne $idle } "hover highlight on $Name"
        $frame = $window.Current.BoundingRectangle
        [Windows.Forms.Cursor]::Position = [Drawing.Point]::new($frame.Left - 20, $y)
        $null = Wait-For { (Read-GripColor) -eq $idle } "leaving the window clears $Name"

        [TerminalWindowInput]::MovePointer($handle, $x, $y)
        foreach ($click in 1..2) {
            [TerminalWindowInput]::LeftButton($true)
            [TerminalWindowInput]::LeftButton($false)
        }
        $null = Wait-For { (Get-DockRange $Name).Current.Value -eq $Default } "double click to restore $Name"
        $null = Wait-For { (Read-GripColor) -eq $idle } "no stale highlight on the reset $Name"
    } finally {
        $capture.Dispose()
        $pixel.Dispose()
    }
}

function Test-DockResize([string]$Title, [double]$Scale) {
    $side = Get-DockRange '主机目录面板宽度'
    $baseWidth = $side.Current.Value
    $side.SetValue($baseWidth + 24)
    $null = Wait-For { $side.Current.Value -eq $baseWidth + 24 } 'wider host panel'
    $bottom = Get-DockRange '文件传输面板高度'
    $baseHeight = $bottom.Current.Value
    $wide = $window.Current.BoundingRectangle
    $maximum = $bottom.Current.Maximum
    $bottom.SetValue($maximum)
    $null = Wait-For { $bottom.Current.Value -eq $maximum } 'fully expanded transfer panel'
    [TerminalWindowInput]::Resize($handle, $wide.Width, [int](440 * $Scale))
    $null = Wait-For {
        $bottom.Current.Value -lt $maximum -and $bottom.Current.Value -eq $bottom.Current.Maximum
    } 'shorter window still reserves terminal height'
    [TerminalWindowInput]::Resize($handle, $wide.Width, $wide.Height)
    $null = Wait-For { $bottom.Current.Value -eq $maximum } 'preferred transfer height restored'
    $bottom.SetValue($baseHeight - 24)
    $null = Wait-For { $bottom.Current.Value -eq $baseHeight - 24 } 'shorter transfer panel'

    Invoke-LayoutItem '纯终端'
    $null = Wait-For {
        !(Find-Tab '主机目录面板') -and !(Find-Tab '远端文件面板') -and !(Find-Tab '文件传输面板') -and
            !(Find-Control "已连接 · $Title" ([System.Windows.Automation.ControlType]::StatusBar)) -and
            $window.FindFirst($tree::Descendants, $documents).Current.HasKeyboardFocus
    } 'terminal-only mode hides all tools and focuses the terminal'
    [TerminalWindowInput]::Chord($handle, @(17,16,66))
    Wait-SessionStatus $Title
    Confirm-DockGeometry

    Focus-Terminal
    [TerminalWindowInput]::Text($handle, 'echo NARROW-')
    $null = Wait-Text 'NARROW-\s*$'
    [TerminalWindowInput]::Resize($handle, [int](540 * $Scale), $wide.Height)
    $null = Wait-For {
        (Find-Tab '终端面板') -and (Find-Tab '主机目录面板') -and
            (Find-Tab '远端文件面板') -and (Find-Tab '文件传输面板') -and
            !(Get-DockRange '主机目录面板宽度') -and !(Get-DockRange '远端文件面板宽度') -and
            !(Get-DockRange '文件传输面板高度') -and $window.FindFirst($tree::Descendants, $documents).Current.HasKeyboardFocus
    } 'narrow workspace groups tools without dividers'
    Click-VisibleTab '主机目录面板'
    $null = Wait-For { (Find-Button $Title) -and !$window.FindFirst($tree::Descendants, $documents) } 'hosts replace the terminal'
    Click-VisibleTab '终端面板'
    Focus-Terminal
    Click-VisibleButton '远端文件'
    $null = Wait-For { (Find-Button '上传').Current.IsEnabled } 'status button reveals the already open file panel'
    Edit-RemoteAddress
    $directory = Read-Field '远端路径'
    Set-Field '远端路径' 'unfinished-path'
    [TerminalWindowInput]::Chord($handle, @(17,16,80))
    $search = Wait-TabSwitcher
    if ($search.Current.BoundingRectangle.Top -lt (Find-Tab '终端面板').Current.BoundingRectangle.Bottom) {
        throw 'The search dialog covers the compact terminal tab during the transition'
    }
    [TerminalWindowInput]::PressKeys($handle, 27)
    $fileRow = Wait-For {
        $focused = $element::FocusedElement.Current
        if ($focused.ProcessId -eq $process.Id -and $focused.ControlType -eq [System.Windows.Automation.ControlType]::Button) {
            $focused.Name
        }
    } 'file row focused after closing tab search'
    Wait-PanelButton '编辑远端路径'
    [TerminalWindowInput]::Chord($handle, @(17,16,80))
    $null = Wait-TabSwitcher
    [TerminalWindowInput]::Enter($handle)
    $null = Wait-For {
        $window.FindFirst($tree::Descendants, $documents).Current.HasKeyboardFocus
    } 'confirming the current SSH session reveals its terminal over the file panel'
    [TerminalWindowInput]::Text($handle, 'SWITCH-')
    $null = Wait-Text 'NARROW-SWITCH-\s*$'
    [TerminalWindowInput]::Chord($handle, @(17,16,69))
    Wait-FileRow $fileRow
    Edit-RemoteAddress
    if ((Read-Field '远端路径') -cne $directory) { throw 'The tab search retained an address draft' }
    [TerminalWindowInput]::PressKeys($handle, 27)
    Wait-FileRow $fileRow
    Click-VisibleTab '终端面板'
    Focus-Terminal
    Invoke-Button '新建标签页'
    Wait-Tab '新建连接'
    Invoke-Button '关闭标签页'
    Wait-Tab $Title
    Focus-Terminal
    Send-Line 'RETURN'
    $null = Wait-Text '(?m)^NARROW-SWITCH-RETURN\s*$'
    [TerminalWindowInput]::Resize($handle, $wide.Width, $wide.Height)
    Confirm-DockGeometry
    $null = Wait-For {
        (Get-DockRange '主机目录面板宽度').Current.Value -eq $baseWidth + 24 -and
            (Get-DockRange '文件传输面板高度').Current.Value -eq $baseHeight - 24
    } 'terminal-only mode and narrow layout retained both preferred dimensions'
    Reset-DockSize '主机目录面板宽度' $baseWidth
    Reset-DockSize '文件传输面板高度' $baseHeight
}

function Test-DockTabOrder([string]$Title, [double]$Scale) {
    $hosts = (Find-Tab '主机目录面板').Current.BoundingRectangle
    $transfer = (Find-Tab '文件传输面板').Current.BoundingRectangle
    $move = @{
        X = $hosts.Left + $hosts.Width / 2
        Y = $hosts.Top + $hosts.Height / 2
        ToX = $transfer.Left + $transfer.Width * 0.75
        ToY = $transfer.Top + $transfer.Height / 2
    }
    Move-SplitItem @move -Cancel
    Wait-Tab '文件传输面板'
    if ((Find-Tab '主机目录面板').Current.BoundingRectangle.Left -ge (Find-Tab '文件传输面板').Current.BoundingRectangle.Left) {
        throw 'Escape reordered the tool tabs'
    }
    Move-SplitItem @move
    Wait-Tab '主机目录面板'
    $hosts = Wait-For {
        $a = (Find-Tab '文件传输面板').Current.BoundingRectangle
        $b = (Find-Tab '主机目录面板').Current.BoundingRectangle
        if ($a.Right -le $b.Left -and (Find-Button $Title)) { $b }
    } 'moving hosts after transfers selects the moved tool'

    $files = (Find-Tab '远端文件面板').Current.BoundingRectangle
    $y = $hosts.Top + $hosts.Height / 2
    Move-SplitItem ($files.Left + $files.Width / 2) $y ($hosts.Left + $hosts.Width / 4) $y
    $ordered = {
        $a = (Find-Tab '文件传输面板').Current.BoundingRectangle
        $b = (Find-Tab '远端文件面板').Current.BoundingRectangle
        $c = (Find-Tab '主机目录面板').Current.BoundingRectangle
        $a -and $b -and $c -and $a.Right -le $b.Left -and $b.Right -le $c.Left
    }
    $null = Wait-For {
        (& $ordered) -and (Find-Button '上传').Current.IsEnabled -and
            (Find-Tab '主机目录面板').Current.BoundingRectangle.Right -le (Find-Button '关闭远端文件面板').Current.BoundingRectangle.Left
    } 'files inserted between transfers and hosts with the close button still accessible'
    $files = (Find-Tab '远端文件面板').Current.BoundingRectangle
    $x = $files.Left + $files.Width / 2
    [TerminalWindowInput]::MovePointer($handle, $x, $y)
    [TerminalWindowInput]::Pointer($handle, 0x020A, $x, $y, (-120 -shl 16))
    Wait-Tab '远端文件面板'
    if (!(Find-Button '上传') -or !(& $ordered)) { throw 'Wheel changed the active tool or its neighbours' }
    Click-VisibleTab '文件传输面板'
    Wait-Tab '文件传输面板'
    $files = (Find-Tab '远端文件面板').Current.BoundingRectangle
    $area = $window.FindFirst($tree::Descendants, $documents).Current.BoundingRectangle
    Move-SplitItem ($files.Left + $files.Width / 2) $y ($area.Left + 12 * $Scale) ($area.Top + $area.Height / 2)
    $null = Wait-For { (Get-DockRange '远端文件面板宽度') -and (Find-Button '上传').Current.IsEnabled } 'files detached to the left'
    Wait-Tab '文件传输面板'
}

function Test-DockGrouping([string]$Title, [double]$Scale) {
    $source = (Find-Tab '文件传输面板').Current.BoundingRectangle
    $target = (Find-Control '主机目录面板宽度' ([System.Windows.Automation.ControlType]::Slider)).Current.BoundingRectangle
    $x = $source.Left + $source.Width / 2
    $y = $source.Top + $source.Height / 2
    $toX = ($window.Current.BoundingRectangle.Right + $target.Right) / 2
    $toY = $target.Top + $target.Height / 2
    Move-SplitItem $x $y $toX $toY -Cancel
    Confirm-DockGeometry
    Move-SplitItem $x $y $toX $toY
    $transferActive = {
        $a = (Find-Tab '主机目录面板').Current.BoundingRectangle
        $b = (Find-Tab '文件传输面板').Current.BoundingRectangle
        $a -and $b -and $a.Top -eq $b.Top -and !(Find-Button $Title) -and !(Get-DockRange '文件传输面板高度')
    }
    $null = Wait-For $transferActive 'transfer tool active in the host group'
    $slot = (Find-Tab '主机目录面板').Current.BoundingRectangle
    Invoke-Button '切换右侧栏'
    $null = Wait-For {
        !(Find-Tab '主机目录面板') -and !(Find-Tab '文件传输面板') -and (Find-Tab '远端文件面板')
    } 'right toggle hides the whole group and keeps the file panel on the left'
    Invoke-Button '切换右侧栏'
    $null = Wait-For {
        (& $transferActive) -and (Find-Tab '主机目录面板').Current.BoundingRectangle -eq $slot
    } 'right toggle restores both tools to their original drag targets'

    Test-DockTabOrder $Title $Scale
    Click-VisibleTab '主机目录面板'
    $null = Wait-For { Find-Button $Title } 'host entry restored by switching tools'

    $source = (Find-Tab '文件传输面板').Current.BoundingRectangle
    $area = $window.FindFirst($tree::Descendants, $documents).Current.BoundingRectangle
    $status = Find-Control "已连接 · $Title" ([System.Windows.Automation.ControlType]::StatusBar)
    $toY = $status.Current.BoundingRectangle.Top - 12 * $Scale
    Move-SplitItem ($source.Left + $source.Width / 2) ($source.Top + $source.Height / 2) ($area.Left + $area.Width / 2) $toY
    Confirm-DockGeometry
    $null = Wait-For { (Find-Button $Title) -and (Get-DockRange '文件传输面板高度') } 'separate host and transfer panels'
}

function Test-SshDocks([string]$Title) {
    $startSize = $window.Current.BoundingRectangle
    $scale = [TerminalWindowInput]::GetDpiForWindow($handle) / 96
    [TerminalWindowInput]::Resize($handle, [int](1080 * $scale), $startSize.Height)
    Test-HostDock $Title
    Invoke-LayoutItem '远端文件栏'
    $null = Wait-For { (Find-Button '上传').Current.IsEnabled } 'connected file panel'
    Invoke-LayoutItem '文件传输'
    Confirm-DockGeometry
    Test-DockResize $Title $scale
    Test-DockGrouping $Title $scale
    Invoke-Button '取消保存连接'
    $null = Wait-For { (Find-Button '保存连接') -and !(Find-Button $Title) } 'removed host disappears from the panel'
    Invoke-LayoutItem '恢复默认布局'
    $null = Wait-For {
        !(Find-Tab '主机目录面板') -and !(Find-Tab '文件传输面板') -and (Find-Button '远端文件')
    } 'original SSH layout'
    [TerminalWindowInput]::Resize($handle, $startSize.Width, $startSize.Height)
    Wait-SessionStatus $Title
    Write-Output 'PASS saved hosts open SSH and SFTP, three docks, terminal-only, address blur, shell draft across tabs, double-click reset, group and detach'
}

function Stop-DockedUpload([string]$Title, [string]$Parent, [string]$Source, [SshTestLink]$SidebarLink) {
    $name = [IO.Path]::GetFileName($Source)
    Select-TabItem $Title
    Wait-SessionStatus $Title
    Invoke-LayoutItem '文件传输'
    $transfer = "$Title · 上传 $Parent/$name"
    $bar = Wait-For { Find-Control $transfer ([System.Windows.Automation.ControlType]::ProgressBar) } 'SFTP transfer visible from SSH'
    Assert-VisibleControl $bar
    Focus-Terminal
    [TerminalWindowInput]::Chord($handle, @(18,115))
    $null = Wait-For { Find-Button '中断并关闭' } 'Alt+F4 saw the transfer on the background SFTP tab'
    Invoke-Button '取消'
    $null = Wait-For { !(Find-Button '中断并关闭') -and (Find-Control $transfer ([System.Windows.Automation.ControlType]::ProgressBar)) } 'background transfer survived cancelling window close'
    Invoke-Button '远端文件'
    Invoke-Button '编辑远端路径'
    $null = Wait-RemoteAddress
    Submit-RemoteAddress "$Parent/sidebar"
    Wait-FileRow 'other.txt'
    $other = "$Title · 上传 $Parent/sidebar/$name"
    $SidebarLink.HoldReplies()
    try {
        Select-Upload $Source
        $null = Wait-For { $SidebarLink.HoldingReply -and (Find-Button "取消传输 · $other").Current.IsEnabled } 'same name in two remote directories'
        $cancel = "取消传输 · $transfer"
        Invoke-Button $cancel
        $null = Wait-For {
            !(Find-Button $cancel).Current.IsEnabled -and (Find-Button "取消传输 · $other").Current.IsEnabled
        } 'only the standalone transfer accepted cancellation'
    } finally { $SidebarLink.ResumeReplies() }
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named "已完成 · $other")) } 'sidebar upload completed under the original path'
    $digest = Invoke-FixtureCommand "sha256sum -- '$Parent/sidebar/$name'"
    if (($digest -split ' ')[0] -ne (Get-FileHash -LiteralPath $Source).Hash) { throw 'The other upload did not keep its bytes' }
    Invoke-Button '后退'
    $null = Wait-For { (Find-Button $directory).Current.IsEnabled } 'account home before removing the two upload directories'
    Invoke-Button '收起文件'
    Write-Output 'PASS two same-name uploads, cancelled by remote path and verified the other file'
}

function Return-ToCancelledUpload([string]$Title, [string]$Name) {
    $cancelled = Named "传输已取消 · $Title · 上传 $Name"
    $null = Wait-For { $window.FindFirst($tree::Descendants, $cancelled) } 'cross-tab upload cancellation'
    Invoke-Button '清除记录'
    $null = Wait-For { !$window.FindFirst($tree::Descendants, $cancelled) } 'dismissed transfer history'
    Invoke-LayoutItem '文件传输'
    $null = Wait-For { !(Find-Tab '文件传输面板') } 'transfer panel closed'
    Select-TabItem "SFTP · $Title"
    Wait-SftpWorkspace $Title
}
