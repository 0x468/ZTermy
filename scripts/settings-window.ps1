#Requires -Version 5.1
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Executable, [switch]$Clipboard)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')
. (Join-Path $PSScriptRoot 'terminal-input.ps1')
. (Join-Path $PSScriptRoot 'terminal-find.ps1')
. (Join-Path $PSScriptRoot 'split-input.ps1')

function Read-ShellGrid([string]$Label) {
    [TerminalWindowInput]::TypeAndConfirm($handle, "'$Label-{0}x{1}' -f [Console]::WindowWidth,[Console]::WindowHeight")
    $size = Wait-Text "(?m)^$Label-(\d+)x(\d+)\s*$"
    [System.Management.Automation.Host.Size]::new($size.Groups[1].Value, $size.Groups[2].Value)
}

function Close-SettingsWindow {
    $process.Refresh()
    if (!$process.CloseMainWindow() -or !$process.WaitForExit(5000) -or $process.ExitCode -ne 0) {
        throw 'Settings test window did not close normally'
    }
}

function Test-RightClickCopy {
    if ([Threading.Thread]::CurrentThread.GetApartmentState() -ne 'STA') {
        throw 'Use powershell.exe -STA for the clipboard test'
    }
    Add-Type -AssemblyName System.Windows.Forms
    $data = [Windows.Forms.Clipboard]::GetDataObject()
    if ($data -and ($data.GetFormats($false) | Where-Object { $_ -notin 'UnicodeText', 'Text', 'OEMText', 'Locale' })) {
        throw 'Right-click test requires an empty or plain-text clipboard'
    }
    $original = [Windows.Forms.Clipboard]::GetText()
    $grid = "(?m)^BASE-$($initial.Width)x$($initial.Height)\s*$"
    try {
        Click-VisibleControl (Wait-For { Find-Control '全选' $menuItem } 'keyboard menu selection')
        Focus-Terminal
        $terminal = Find-Control '终端' ([System.Windows.Automation.ControlType]::Document)
        Invoke-ControlRightClick $terminal
        $null = Wait-For { [Windows.Forms.Clipboard]::GetText() -match $grid } 'selected shell output on clipboard'
        Invoke-ControlRightClick $terminal
        $null = Wait-For { Find-Control '查找' $menuItem } 'second right-click opened the menu after copying'
        [TerminalWindowInput]::PressKeys($handle, 27)
        Focus-Terminal
        Click-VisibleButton '设置'
        Select-SettingsCategory '终端'
        Click-VisibleButton '始终菜单'
        [TerminalWindowInput]::PressKeys($handle, 27)
        Focus-Terminal
        [TerminalWindowInput]::Chord($handle, @(16,121))
        Click-VisibleControl (Wait-For { Find-Control '全选' $menuItem } 'select all under menu preference')
        Focus-Terminal
        Invoke-ControlRightClick $terminal
        $null = Wait-For { (Find-Control '复制' $menuItem).Current.IsEnabled } 'copy enabled in menu for selected text'
        [TerminalWindowInput]::PressKeys($handle, 27)
        Focus-Terminal
        Click-VisibleButton '设置'
        Select-SettingsCategory '终端'
        Click-VisibleButton '重置右键行为'
        [TerminalWindowInput]::PressKeys($handle, 27)
        Focus-Terminal
        'PASS right-click copied the selection, cleared it and honored the always-menu preference'
    } finally {
        if ([Windows.Forms.Clipboard]::GetText() -match $grid) {
            if ($original) { [Windows.Forms.Clipboard]::SetText($original) }
            else { [Windows.Forms.Clipboard]::Clear() }
        }
    }
}

$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Executable).ProviderPath)
$start.UseShellExecute = $false
$start.EnvironmentVariables['ZTERMY_TEST_ISOLATED_SHELLS'] = '1'
$stage = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ('ztermy-settings-' + [guid]::NewGuid().ToString('N')))).FullName
$start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $stage
try {
    $process = [Diagnostics.Process]::Start($start)
    $window = Wait-ForSshWindow
    $handle = [IntPtr]$window.Current.NativeWindowHandle
    Select-Shell 'PowerShell'
    $null = Wait-Text '>\s*$'
    # Leave just the shell so its exit must create a fresh home page.
    Select-TabItem '新建连接'
    Wait-Tab '新建连接'
    Invoke-Button '关闭标签页'
    Wait-Tab 'PowerShell'
    Focus-Terminal
    $initial = Read-ShellGrid 'BASE'
    $menuItem = [System.Windows.Automation.ControlType]::MenuItem
    Invoke-ControlRightClick (Find-Control '终端' ([System.Windows.Automation.ControlType]::Document))
    Click-VisibleControl (Wait-For { Find-Control '查找' $menuItem } 'terminal context menu')
    $null = Wait-FindField
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    [TerminalWindowInput]::Chord($handle, @(16,121))
    if ($Clipboard) {
        Test-RightClickCopy
    } else {
        $null = Wait-For { Find-Control '全选' $menuItem } 'terminal keyboard menu'
        [TerminalWindowInput]::PressKeys($handle, 27)
        Focus-Terminal
    }
    Click-VisibleButton '设置'
    $search = Wait-For {
        $field = Find-Control '搜索设置' ([System.Windows.Automation.ControlType]::Edit)
        if ($field -and $field.Current.HasKeyboardFocus) { $field }
    } 'focused settings search'
    [TerminalWindowInput]::Text($handle, 'SFTP F4')
    $null = Wait-For { (Find-Button '内置') -and !(Find-Button '双击') } 'filtered editor preference'
    [TerminalWindowInput]::Enter($handle)
    $null = Wait-For { (Find-Button '内置').Current.HasKeyboardFocus } 'Enter moved focus without launching an editor'
    [TerminalWindowInput]::Chord($handle, @(17,70))
    $null = Wait-For { $search.Current.HasKeyboardFocus } 'Ctrl+F returned to settings search'
    [TerminalWindowInput]::Text($handle, '终端 COPY')
    Click-VisibleButton '选中即复制'
    Click-VisibleButton '已修改'
    $null = Wait-For { (Find-Button '重置选中即复制') -and !(Find-Button '始终菜单') } 'modified-only copy row'
    Click-VisibleButton '重置选中即复制'
    $null = Wait-For { $search.Current.HasKeyboardFocus -and !(Find-Button '选中即复制') } 'search regained focus after resetting the last matching row'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Select-SettingsCategory '文件管理'
    Click-VisibleButton '上传时覆盖'
    Click-VisibleButton '下载时跳过'
    Select-SettingsCategory '终端'
    Click-VisibleButton '选中即复制'
    $null = Wait-For { Find-Button '重置选中即复制' } 'copy on select enabled in the scrolled section'
    'PASS bilingual settings search, Enter, Ctrl+F, modified-only reset and focus recovery'
    Click-VisibleButton '增加'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    $larger = Read-ShellGrid 'LARGER'
    if ($larger.Width -ge $initial.Width -or $larger.Height -ge $initial.Height) {
        throw "The current PowerShell grid did not follow the larger default ($initial -> $larger)"
    }
    [TerminalWindowInput]::Chord($handle, @(17,187))
    $zoomed = Read-ShellGrid 'ZOOM'
    if ($zoomed.Width -ge $larger.Width -or $zoomed.Height -ge $larger.Height) {
        throw "Ctrl+= did not enlarge the text from the configured default ($larger -> $zoomed)"
    }
    Click-VisibleButton '设置'
    Select-SettingsCategory '终端'
    # The second out-of-range edit clamps to the value already saved. The spinner must repaint too.
    $spinner = [System.Windows.Automation.ControlType]::Spinner
    $value = [System.Windows.Automation.RangeValuePattern]::ValueProperty
    foreach ($size in '49', '50') {
        Click-VisibleControl (Wait-For { Find-Control '默认字号' $spinner } 'default font spinner')
        [TerminalWindowInput]::Chord($handle, @(17,65))
        [TerminalWindowInput]::PressKeys($handle, [int[]]$size.ToCharArray())
        $null = Wait-For { (Find-Control '默认字号' $spinner).GetCurrentPropertyValue($value) -eq [double]$size } 'editable font size'
        [TerminalWindowInput]::PressKeys($handle, 9)
        $null = Wait-For {
            (Find-Control '默认字号' $spinner).GetCurrentPropertyValue($value) -eq 48 -and !(Find-Button '增加').Current.IsEnabled
        } 'upper limit reflected in both the displayed size and the increment button'
    }
    Click-VisibleButton '恢复默认字号'
    Click-VisibleButton '减少'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    if ((Read-ShellGrid 'PINNED') -ne $zoomed) { throw 'A settings change replaced the manual zoom' }
    [TerminalWindowInput]::Chord($handle, @(17,48))
    $configured = Read-ShellGrid 'FOLLOW'
    if ($configured.Width -le $initial.Width -or $configured.Height -le $initial.Height) {
        throw "Ctrl+0 did not pick up the smaller default ($configured vs $initial)"
    }

    Send-Line '"ORIGINAL-$PID"'
    $original = (Wait-Text '(?m)^ORIGINAL-(\d+)\s*$').Groups[1].Value
    [TerminalWindowInput]::Text($handle, '"SURVIVED-')
    $null = Wait-Text 'SURVIVED-\s*$'
    [TerminalWindowInput]::Chord($handle, @(17,188))
    Select-SettingsCategory '终端'
    Click-VisibleButton '关闭窗格'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal

    [TerminalWindowInput]::Chord($handle, @(18,16,187))
    $null = Wait-For {
        $panes = Get-SplitPanes
        $panes -and $panes[1].Current.HasKeyboardFocus -and
            $panes[1].GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty) -match '>\s*$'
    } 'second PowerShell ready on the right'
    Send-Line 'exit'
    $null = Wait-For { $window.FindAll($tree::Descendants, $documents).Count -eq 1 } 'only the exited split closed'
    Focus-Terminal
    Send-Line '$PID"'
    $null = Wait-Text "(?m)^SURVIVED-$original\s*$"
    Send-Line 'exit'
    Wait-Tab '新建连接'
    $null = Wait-For { (Find-Button '连接') -and !(Find-Tab 'PowerShell') } 'home after the last shell exited'
    'PASS Ctrl+, and Escape preserved the original PowerShell draft, closing only the exited pane and returning home after the last exit'

    Select-Shell '命令提示符'
    $null = Wait-Text '>\s*$'
    Click-VisibleButton '设置'
    Select-SettingsCategory '终端'
    Click-VisibleButton '保留窗格'
    $toggle = [System.Windows.Automation.PropertyCondition]::new($element::IsTogglePatternAvailableProperty, $true)
    $keep = [System.Windows.Automation.AndCondition]::new((Named '保留终端内容'), $toggle)
    $outputSwitch = Wait-For {
        $item = $window.FindFirst($tree::Descendants, $keep)
        if ($item -and $item.Current.IsEnabled) { $item }
    } 'enabled output retention switch'
    Click-VisibleControl $outputSwitch
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    Send-Line 'echo REMOVE-%PROCESSOR_ARCHITECTURE%'
    $null = Wait-Text '(?m)^REMOVE-AMD64\s*$'
    Send-Line 'exit /b 17'
    Wait-Tab '命令提示符 · Shell 已退出 · 17'
    $null = Wait-For { (Find-Button '重新打开') -and (Read-Terminal) -notmatch '\S' } 'exited CMD with a blank screen'
    Click-VisibleButton '重新打开'
    Wait-Tab '命令提示符'
    Focus-Terminal
    $null = Wait-Text '>\s*$'
    Send-Line 'echo REOPENED-%PROCESSOR_ARCHITECTURE%'
    $null = Wait-Text '(?m)^REOPENED-AMD64\s*$'
    if ((Read-Terminal) -match 'REMOVE-AMD64') { throw 'Reopening restored discarded text' }
    Click-VisibleButton '设置'
    Select-SettingsCategory '终端'
    $family = Wait-For { Find-Control '终端字体' ([System.Windows.Automation.ControlType]::ComboBox) } 'font family picker'
    Click-VisibleControl $family
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named 'Courier New')) } 'Windows fixed-width family'
    [TerminalWindowInput]::Text($handle, 'Courier')
    [TerminalWindowInput]::Enter($handle)
    $null = Wait-For { Find-Button '重置终端字体' } 'applied font selection'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    Close-SettingsWindow
    'PASS title bar settings kept a cleared CMD pane and reopened an interactive shell'

    $process.Dispose()
    $process = [Diagnostics.Process]::Start($start)
    $window = Wait-ForSshWindow
    $handle = [IntPtr]$window.Current.NativeWindowHandle
    Select-Shell 'PowerShell'
    $null = Wait-Text '>\s*$'
    Focus-Terminal
    $restart = Read-ShellGrid 'RESTART'
    if ($restart.Width -eq $configured.Width -or $restart.Height -ne $configured.Height) {
        throw "Font family was not restored independently of font size ($restart vs $configured)"
    }
    Click-VisibleButton '设置'
    Select-SettingsCategory '文件管理'
    $null = Wait-For {
        (Find-Button '重置上传同名处理') -and (Find-Button '重置下载同名处理')
    } 'both transfer choices restored after restart'
    Click-VisibleButton '已修改'
    [TerminalWindowInput]::Chord($handle, @(17,70))
    $null = Wait-For { (Find-Control '搜索设置' ([System.Windows.Automation.ControlType]::Edit)).Current.HasKeyboardFocus } 'search file conflicts'
    [TerminalWindowInput]::Text($handle, 'SFTP upload 覆盖')
    $null = Wait-For { (Find-Button '上传时覆盖') -and !(Find-Button '下载时跳过') } 'only upload conflict policy matches'
    Click-VisibleButton '重置上传同名处理'
    $null = Wait-For { !(Find-Button '上传时覆盖') } 'upload restored to ask'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Select-SettingsCategory '终端'
    Click-VisibleButton '重置终端字体'
    $copy = Wait-For { Find-Button '选中即复制' } 'copy on select switch'
    if ($copy.GetCurrentPropertyValue([System.Windows.Automation.TogglePattern]::ToggleStateProperty) -ne [System.Windows.Automation.ToggleState]::On) {
        throw 'Copy on select was lost after restart'
    }
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    if ((Read-ShellGrid 'RESET') -ne $configured) { throw 'Resetting the family did not restore the original grid' }
    'PASS terminal context menu, Shift+F10, find focus and copy on select setting after restart'
    Close-SettingsWindow
    $prefs = Get-Content -LiteralPath (Join-Path $stage 'settings.json') -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($prefs.upload_conflict -ne 'ask' -or $prefs.download_conflict -ne 'skip') {
        throw 'Resetting uploads did not keep the independent download policy'
    }
    'PASS upload and download policies survived restart and resetting only uploads restored ask'
    "PASS ConPTY grid $initial -> $larger, zoom $zoomed, Ctrl+0 $configured, Courier New $restart, family reset $configured"
} finally {
    if ($process) {
        if (!$process.HasExited) { $process.Kill(); $process.WaitForExit() }
        $process.Dispose()
    }
    [IO.File]::Delete((Join-Path $stage 'settings.json'))
    Remove-TestWindowState $stage -RemoveDirectory
}
