function Edit-SessionName {
    [TerminalWindowInput]::Chord($handle, [int[]](17,16,82))
    Wait-For {
        $field = Find-Control '标签页名称' ([System.Windows.Automation.ControlType]::Edit)
        if ($field -and $field.Current.HasKeyboardFocus) { $field }
    } 'focused inline tab name'
}

function Test-SessionNames([string]$SourceTitle) {
    Send-Line 'ZTERMY_TASK=build; printf "READY-%s\n" "$ZTERMY_TASK"'
    $null = Wait-Text '(?m)^READY-build\s*$'
    $name = Edit-SessionName
    $name.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).SetValue('构建')
    [TerminalWindowInput]::PressKeys($handle,13)
    Wait-Tab '构建'
    Invoke-Button '新建标签页'
    Invoke-Button $SourceTitle
    $null = Wait-For { Find-Button '远端文件' } 'second SSH connection to the same account'
    Focus-Terminal
    Send-Line 'ZTERMY_TASK=logs; printf "READY-%s\n" "$ZTERMY_TASK"'
    $null = Wait-Text '(?m)^READY-logs\s*$'

    $bounds = (Find-Tab '构建').Current.BoundingRectangle
    $x = [int]($bounds.Left + $bounds.Width / 2)
    $y = [int]($bounds.Top + $bounds.Height / 2)
    [TerminalWindowInput]::Pointer($handle,0x0204,$x,$y,2)
    [TerminalWindowInput]::Pointer($handle,0x0205,$x,$y,0)
    $null = Wait-For { Find-Control '重命名标签页' ([System.Windows.Automation.ControlType]::MenuItem) } 'background tab context menu'
    [TerminalWindowInput]::PressKeys($handle,[int[]](40,13))
    Set-Field '标签页名称' '构建产物'
    [TerminalWindowInput]::PressKeys($handle,13)
    $null = Wait-For { Find-Tab '构建产物' } 'background tab renamed'
    Wait-Tab $SourceTitle
    Focus-Terminal
    Send-Line 'printf "ACTIVE-%s\n" "$ZTERMY_TASK"'
    $null = Wait-Text '(?m)^ACTIVE-logs\s*$'

    $frame = $window.Current.BoundingRectangle
    [TerminalWindowInput]::Resize($handle, 470, 510)
    $long = '服务日志 · ' + ('接口延迟与运行状态' * 5)
    $null = Edit-SessionName
    Set-Field '标签页名称' $long
    [TerminalWindowInput]::PressKeys($handle,13)
    Wait-Tab $long
    $null = Wait-For { $window.Current.Name -ceq "$SourceTitle · $long — ztermy" } 'authenticated account remains first in a narrow Windows title'
    $row = (Find-Tab $long).Current.BoundingRectangle
    $button = (Find-Button '新建标签页').Current.BoundingRectangle
    if ($row.Width -gt 212 -or $row.Right -gt $button.Left) { throw 'Long tab name displaced the new tab button' }
    $null = Edit-SessionName
    Set-Field '标签页名称' '放弃这次输入'
    [TerminalWindowInput]::PressKeys($handle,27)
    Wait-Tab $long
    Select-TabItem '构建产物'
    Wait-Tab '构建产物'
    Focus-Terminal
    Send-Line 'printf "ACTIVE-%s\n" "$ZTERMY_TASK"'
    $null = Wait-Text '(?m)^ACTIVE-build\s*$'

    Select-Shell 'PowerShell'
    $null = Wait-Text '>\s*$'
    $null = Wait-For { $window.Current.Name -ceq 'PowerShell — ztermy' } 'source of local session in the Windows title'
    Invoke-Button '关闭标签页'
    Wait-Tab $long
    Invoke-Button '关闭标签页'
    Wait-Tab '构建产物'
    $null = Edit-SessionName
    Set-Field '标签页名称' ''
    [TerminalWindowInput]::PressKeys($handle,13)
    Wait-Tab $SourceTitle
    $null = Wait-For { $window.Current.Name -ceq "$SourceTitle — ztermy" } 'default name restored'
    [TerminalWindowInput]::Resize($handle, [int]$frame.Width, [int]$frame.Height)
    Write-Output 'PASS independent names and shell input for two SSH sessions, inactive tab context menu, narrow long label, local window title, cancel and restore'
}
