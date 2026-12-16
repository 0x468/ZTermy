#Requires -Version 5.1
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Lab
)
$ErrorActionPreference = 'Stop'
trap {
    Write-Output $_.Exception.Message
    Write-Output $_.ScriptStackTrace
    exit 1
}
. (Join-Path $PSScriptRoot 'ui-automation.ps1')
. (Join-Path $PSScriptRoot 'terminal-input.ps1')
. (Join-Path $PSScriptRoot 'workspace-window.ps1')
. (Join-Path $PSScriptRoot 'split-input.ps1')
. (Join-Path $PSScriptRoot 'dock-window.ps1')
. (Join-Path $PSScriptRoot 'ssh-fields.ps1')
. (Join-Path $PSScriptRoot 'ssh-file-window.ps1')
. (Join-Path $PSScriptRoot 'ssh-file-navigation.ps1')
. (Join-Path $PSScriptRoot 'ssh-pane-identity.ps1')
. (Join-Path $PSScriptRoot 'sftp-window.ps1')

$fixture = Get-Content -LiteralPath (Join-Path $Lab 'settings.json') -Raw | ConvertFrom-Json
$knownHosts = Join-Path $Lab 'known_hosts'
$fingerprints = @(Get-LabFingerprints $fixture $knownHosts)
$credential = Import-Clixml -LiteralPath (Join-Path $Lab 'password.clixml')
$authority = if ([int]$fixture.port -eq 22) { $fixture.host } else { "$($fixture.host):$($fixture.port)" }
$keyTitle = "$($fixture.key_user)@$authority"
$passwordTitle = "$($fixture.password_user)@$authority"
$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Executable).ProviderPath)
$start.UseShellExecute = $false
$start.EnvironmentVariables['ZTERMY_TEST_ISOLATED_SHELLS'] = '1'
$tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$stageName = 'ztermy-split-' + [guid]::NewGuid().ToString('N')
$stage = [IO.Directory]::CreateDirectory((Join-Path $tempRoot $stageName)).FullName
$start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $stage
$process = $null

function Set-SplitAccount([string]$User) {
    Set-Field '主机' $fixture.host
    Set-Field '端口' ([string]$fixture.port)
    Set-Field '用户名' $User
}

function Open-KeyAccount {
    Set-SplitAccount $fixture.key_user
    Select-TabItem '私钥登录'
    Set-Field '私钥文件' $fixture.private_key
    Invoke-Button '连接'
}

function Get-FileWidthControl {
    Get-DockRange '远端文件面板宽度'
}

function Confirm-SplitPane([int]$Index, [string]$Title, [string]$Directory, [switch]$Resume) {
    Wait-SessionStatus $Title
    $other = if ($Index -eq 0) { $passwordTitle } else { $keyTitle }
    if (Find-Control "已连接 · $other" ([System.Windows.Automation.ControlType]::StatusBar)) {
        throw 'Inactive session still owns a visible status bar'
    }
    $null = Wait-For {
        $panes = Get-SplitPanes
        $panes -and $panes[$Index].Current.HasKeyboardFocus -and
            $panes[0].Current.BoundingRectangle.Right -lt $panes[1].Current.BoundingRectangle.Left
    } "keyboard focus in split pane $Index"
    $null = Wait-For {
        (Get-FileWidthControl).Current.Value -eq $width -and (Find-Button '上传').Current.IsEnabled
    } 'target file width retained with a usable file list'
    Confirm-RemoteDirectory $Directory
    Wait-SessionStatus $Title
    if ($Resume) {
        # Inspecting the full directory opens the address field and leaves focus in the list.
        (Get-SplitPanes)[$Index].SetFocus()
        $null = Wait-For { (Get-SplitPanes)[$Index].Current.HasKeyboardFocus } 'back from the address field'
    }
}

function Test-SshPaneZoom {
    $before = Read-RemoteColumns 'SIDE'
    Invoke-LayoutItem '放大窗格'
    $null = Wait-For {
        (Find-Button "还原窗格 $keyTitle") -and $window.FindAll($tree::Descendants, $documents).Count -eq 1
    } 'expanded key session'
    $expanded = Read-RemoteColumns 'FULL'
    if ($expanded -le $before) { throw "Zoom left the remote PTY at $expanded columns" }
    Send-Line 'printf "\033]7;file:///\007"'
    $null = Wait-For { (Find-Button '定位终端目录').Current.IsEnabled } 'key pane reported its shell directory'
    Switch-DirectoryFollow
    (Find-Control '终端' ([System.Windows.Automation.ControlType]::Document)).SetFocus()
    Focus-Terminal
    [TerminalWindowInput]::Chord($handle, @(17,18,39))
    Wait-SessionStatus $passwordTitle
    $null = Wait-For {
        (Find-Button "还原窗格 $passwordTitle") -and (Get-FileWidthControl).Current.Value -eq $width -and !(Find-Button '定位终端目录')
    } 'password pane retained the width without inheriting the key pane directory action'
    Confirm-RemoteDirectory $passwordHome
    Invoke-LayoutItem '还原窗格'
    $null = Wait-For { Get-SplitPanes } 'split restored from the file list'
    (Get-SplitPanes)[0].SetFocus()
    Confirm-SplitPane 0 $keyTitle '/' -Resume
    $null = Wait-For { (Find-Button '定位终端目录').Current.IsEnabled } 'returning to the key pane restored its directory action'
    Send-Line 'printf "\033]7;file://%s\007" "$PWD"'
    $null = Wait-For { (Find-Button '上一级').Current.IsEnabled } 'only the key pane kept following after switching accounts'
    Switch-DirectoryFollow
    Invoke-Button '后退'
    $null = Wait-For { !(Find-Button '上一级').Current.IsEnabled -and (Find-Button '上传').Current.IsEnabled } 'key pane back at root'
    (Get-SplitPanes)[0].SetFocus()
    $after = Read-RemoteColumns 'BACK'
    if ($after -ne $before) { throw "Restored PTY has $after columns instead of $before" }
    Write-Output "PASS SSH zoom isolated directory follow between accounts, restored both directories and PTY columns $before -> $expanded -> $after"
}

function Test-SshPaneKeys {
    [TerminalWindowInput]::Chord($handle, @(17,18,37))
    Confirm-SplitPane 0 $keyTitle '/' -Resume
    Test-SshPaneZoom
    [TerminalWindowInput]::Chord($handle, @(18,16,189))
    $null = Wait-For {
        $panes = $window.FindAll($tree::Descendants, $documents)
        if ($panes.Count -eq 3) {
            $upper, $lower, $null = $panes | Sort-Object { $_.Current.BoundingRectangle.Left }, { $_.Current.BoundingRectangle.Top }
            $lower.Current.HasKeyboardFocus -and $lower.Current.BoundingRectangle.Top -gt $upper.Current.BoundingRectangle.Bottom
        }
    } 'a new terminal below the key session'
    # The lower left pane was created last, but precedes the right account in the list.
    [TerminalWindowInput]::Chord($handle, @(17,16,13))
    $null = Wait-For { Find-Button "还原窗格 $keyTitle · 2" } 'zoomed lower SSH pane'
    [TerminalWindowInput]::Chord($handle, @(17,16,80))
    $null = Wait-TabSwitcher
    [TerminalWindowInput]::PressKeys($handle, @(40,13))
    Wait-SessionStatus $passwordTitle
    $null = Wait-For { Find-Button "还原窗格 $passwordTitle" } 'next pane on the right stays zoomed'
    [TerminalWindowInput]::Chord($handle, @(17,16,80))
    $null = Wait-TabSwitcher
    [TerminalWindowInput]::PressKeys($handle, @(38,13))
    $null = Wait-For { Find-Button "还原窗格 $keyTitle · 2" } 'previous pane returns to the lower SSH terminal'
    [TerminalWindowInput]::Chord($handle, @(17,16,13))
    $null = Wait-For { $window.FindAll($tree::Descendants, $documents).Count -eq 3 } 'restored nested split'
    [TerminalWindowInput]::Chord($handle, @(17,16,87))
    $null = Wait-For { $pair = Get-SplitPanes; $pair -and $pair[0].Current.HasKeyboardFocus } 'focus after closing the third SSH pane'
    Send-Line 'echo RESUME-$USER'
    $expected = [regex]::Escape($fixture.key_user)
    $null = Wait-For {
        (Get-SplitPanes)[0].GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty) -match "(?m)^RESUME-$expected\s*$"
    } 'the original left shell received the next command'
    Confirm-SplitPane 0 $keyTitle '/' -Resume
    [TerminalWindowInput]::Chord($handle, @(17,18,39))
    Confirm-SplitPane 1 $passwordTitle $passwordHome
    Write-Output 'PASS closing a nested SSH pane returned input to its sibling, then Right switched account and directory'
}

function Test-SshWindowTransfer {
    (Find-Control '终端' ([System.Windows.Automation.ControlType]::Document)).SetFocus()
    Focus-Terminal
    Send-Line 'printf "WINDOW-BEFORE-%s\n" "$$"'
    $before = (Wait-Text '(?m)^WINDOW-BEFORE-(\d+)\s*$').Groups[1].Value
    Invoke-FixtureCommand ("umask 077 && mkdir -- '{0}' && mkdir -- '{0}/read'" -f $stageName)
    try {
        Invoke-Button '编辑远端路径'
        $null = Wait-RemoteAddress
        Submit-RemoteAddress "~/$stageName"
        Wait-FileRow 'read'
        Invoke-Button '新建标签页'
        $null = Wait-For { Find-Button '连接' } 'blank tab to keep the original window open'
        Select-TabItem $keyTitle
        Wait-Tab $keyTitle
        (Find-Control '终端' ([System.Windows.Automation.ControlType]::Document)).SetFocus()
        Focus-Terminal
        $original = $handle
        [TerminalWindowInput]::Chord($handle, @(17,18,16,78))
        $null = Wait-For { (Find-Button '连接') -and !(Find-Tab $keyTitle) } 'only the blank tab left behind'
        Wait-Workspace $original
        Wait-Tab $keyTitle
        Close-OriginalWorkspace $original
        Wait-SessionStatus $keyTitle
        Focus-Terminal

        # The download must contain data written after the source window was destroyed.
        Send-Line ('printf "%s" "$$" > ~/{0}/read/shell.txt && printf "WINDOW-AFTER-%s\n" "$$"' -f $stageName)
        $after = (Wait-Text '(?m)^WINDOW-AFTER-(\d+)\s*$').Groups[1].Value
        if ($after -cne $before) { throw 'Moving the tab replaced the remote shell' }
        $null = Wait-For {
            (Get-FileWidthControl).Current.Value -eq $width -and (Find-Button 'read') -and (Find-Button '后退').Current.IsEnabled
        } 'SFTP directory, navigation history and width retained in the new window'
        [TerminalWindowInput]::Chord($handle, @(17,16,69))
        Wait-FileRow 'read'
        [TerminalWindowInput]::PressKeys($handle, 13)
        Wait-FileRow 'shell.txt'
        [TerminalWindowInput]::PressKeys($handle, 13)
        $local = Join-Path $stage 'shell.txt'
        Complete-FilePicker $local -Save
        $null = Wait-For { [IO.File]::Exists($local) -and [IO.File]::ReadAllText($local) -ceq $before } 'original shell marker over SFTP'
    } finally {
        Invoke-FixtureCommand ("rm -f -- '{0}/read/shell.txt' && rmdir -- '{0}/read' '{0}'" -f $stageName)
    }
}

try {
    $process = [Diagnostics.Process]::Start($start)
    $window = Wait-ForSshWindow
    $handle = [IntPtr]$window.Current.NativeWindowHandle
    Open-KeyAccount
    $null = Wait-For { Find-Button '信任并连接' } 'first-use identity prompt'
    if (!($fingerprints | Where-Object { $window.FindFirst($tree::Descendants, (Named $_)) })) {
        throw 'Host fingerprint mismatch'
    }
    Invoke-Button '信任并连接'
    Wait-SessionStatus $keyTitle
    Test-SshDocks $keyTitle
    Invoke-Button '远端文件'
    $null = Wait-For { (Find-Button '上传').Current.IsEnabled } 'initial SFTP directory'
    Edit-RemoteAddress
    $keyDirectory = Read-Field '远端路径'
    $width = 368

    Invoke-Button '新建标签页'
    Set-SplitAccount $fixture.password_user
    Enter-Secret ($credential.GetNetworkCredential().Password)
    [TerminalWindowInput]::Enter($handle)
    Wait-SessionStatus $passwordTitle
    if (!(Find-Button '远端文件')) { throw 'New tab inherited a sibling file panel' }
    Focus-Terminal
    Send-Line 'printf "SPLIT-HOME-%s\n" "$HOME"'
    $passwordHome = (Wait-Text '(?m)^SPLIT-HOME-(/[^\r\n]+)\r?$').Groups[1].Value

    Select-TabItem $keyTitle
    Wait-SessionStatus $keyTitle
    Test-FileDraftReturn $keyDirectory
    Submit-RemoteAddress '/'
    $null = Wait-For { (Find-Button '后退').Current.IsEnabled } 'key session at the filesystem root'
    $tab = (Find-Tab $passwordTitle).Current.BoundingRectangle
    $target = $window.FindFirst($tree::Descendants, $documents).Current.BoundingRectangle
    Move-SplitItem ($tab.Left + $tab.Width / 2) ($tab.Top + $tab.Height / 2) ($target.Left + $target.Width * 0.75) ($target.Top + $target.Height / 2)
    Confirm-SplitPane 1 $passwordTitle $passwordHome -Resume
    Test-SshPaneKeys
    [TerminalWindowInput]::Chord($handle, @(17,70))
    Wait-FileFilter
    Set-Field '筛选文件名' 'keep-filter'
    (Get-SplitPanes)[1].SetFocus()
    $null = Wait-For { (Get-SplitPanes)[1].Current.HasKeyboardFocus } 'password terminal before the cross-session drop'
    [TerminalWindowInput]::Text($handle, '#KEEP')
    (Get-SplitPanes)[0].SetFocus()
    Confirm-SplitPane 0 $keyTitle '/'
    if (Find-Control '筛选文件名' ([System.Windows.Automation.ControlType]::Edit)) { throw 'File filter leaked across sessions' }
    $area = (Get-SplitPanes)[1].Current.BoundingRectangle
    Move-FileToTerminal ($passwordHome.Split('/')[1]) $area
    Wait-SessionStatus $keyTitle
    [TerminalWindowInput]::MovePointer($handle, ($area.Left + $area.Width / 2), ($area.Top + $area.Height / 2))
    [TerminalWindowInput]::LeftButton($true)
    [TerminalWindowInput]::LeftButton($false)
    Wait-SessionStatus $passwordTitle
    $filter = Wait-For { Find-Control '筛选文件名' ([System.Windows.Automation.ControlType]::Edit) } 'return to the original file filter'
    $value = $filter.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value
    if ($value -cne 'keep-filter') { throw 'File filter changed while another pane was active' }
    if ($filter.Current.HasKeyboardFocus) { throw 'File filter stole focus from the clicked terminal' }
    $null = Wait-For { (Get-SplitPanes)[1].Current.HasKeyboardFocus } 'clicked terminal owns the keyboard despite the open filter'
    [TerminalWindowInput]::Text($handle, '7')
    $null = Wait-For {
        $screen = (Get-SplitPanes)[1].GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty)
        ($screen -replace '\s', '').EndsWith('#KEEP7')
    } 'cross-session drag left the password shell draft intact'
    [TerminalWindowInput]::Enter($handle)
    Write-Output 'PASS dropping a file row on another SSH session preserved its draft'
    [TerminalWindowInput]::Chord($handle, @(17,18,37))
    Wait-SessionStatus $keyTitle
    [TerminalWindowInput]::Chord($handle, @(17,18,39))
    Wait-SessionStatus $passwordTitle
    $null = Wait-For { (Get-SplitPanes)[1].Current.HasKeyboardFocus } 'keyboard navigation bypasses the open file filter'
    Invoke-TemporaryTab
    $null = Wait-For {
        $panes = Get-SplitPanes
        $panes -and $panes[1].Current.HasKeyboardFocus
    } 'return to the right terminal over its filter draft'
    $filter = Find-Control '筛选文件名' ([System.Windows.Automation.ControlType]::Edit)
    if ($filter.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value -cne $value) {
        throw 'Keyboard navigation changed the file filter'
    }
    $filter.SetFocus()
    [TerminalWindowInput]::PressKeys($handle, 27)
    (Get-SplitPanes)[1].SetFocus()
    $wide = $window.Current.BoundingRectangle
    [TerminalWindowInput]::Resize($handle, 540, $wide.Height)
    $null = Wait-For { Find-Tab '终端面板' } 'narrow split tool tabs'
    Click-VisibleTab '远端文件面板'
    Confirm-FileOwner $passwordTitle
    Confirm-RemoteDirectory $passwordHome
    Invoke-LayoutItem '放大窗格'
    $null = Wait-For {
        (Find-Button "还原窗格 $passwordTitle") -and $window.FindAll($tree::Descendants, $documents).Count -eq 1
    } 'zoom from the narrow file list returns to the current terminal'
    Focus-Terminal
    [TerminalWindowInput]::Chord($handle, @(17,16,13))
    $null = Wait-For { Get-SplitPanes } 'both panes after restoring in the narrow window'
    Click-VisibleTab '远端文件面板'
    Click-VisibleTab '终端面板'
    $null = Wait-For {
        $panes = Get-SplitPanes
        $panes -and $panes[1].Current.HasKeyboardFocus
    } 'return from narrow files to the second SSH pane'
    [TerminalWindowInput]::Resize($handle, $wide.Width, $wide.Height)
    Confirm-SplitPane 1 $passwordTitle $passwordHome
    [TerminalWindowInput]::Chord($handle, @(17,16,66))
    $null = Wait-For {
        !(Find-Control '远端文件面板宽度' ([System.Windows.Automation.ControlType]::Slider)) -and
            !(Find-Button '收起文件') -and
            !(Find-Control "已连接 · $passwordTitle" ([System.Windows.Automation.ControlType]::StatusBar))
    } 'terminal-only mode hides both bars'
    [TerminalWindowInput]::Chord($handle, @(17,16,66))
    Confirm-SplitPane 1 $passwordTitle $passwordHome
    Invoke-LayoutItem '设为新标签默认布局'
    $null = Wait-For { Test-Path -LiteralPath (Join-Path $stage 'layout.json') } 'saved panel layout'
    (Get-FileWidthControl).SetValue(291)
    $null = Wait-For { (Get-FileWidthControl).Current.Value -eq 291 } 'independent adjustment'
    [TerminalWindowInput]::Chord($handle, @(17,16,68))
    $null = Wait-For {
        $window.FindAll($tree::Descendants, $documents).Count -eq 1 -and
            (Get-FileWidthControl).Current.Value -eq $width -and (Find-Button '上传').Current.IsEnabled
    } 'a new session inherited the saved width and file panel'
    Invoke-Button '关闭标签页'
    $null = Wait-For { (Get-SplitPanes) -and (Get-FileWidthControl).Current.Value -eq 291 } 'source layout unchanged'
    Test-SshPaneIdentity
    if (!$process.CloseMainWindow() -or !$process.WaitForExit(5000) -or $process.ExitCode -ne 0) {
        throw 'The SSH split window did not close cleanly'
    }
    Write-Output 'PASS split kept the target sidebar width and switched terminal focus, SSH status and SFTP directory together'
    $process.Dispose()
    Remove-TestWindowState $stage
    $process = [Diagnostics.Process]::Start($start)
    $window = Wait-ForSshWindow
    $handle = [IntPtr]$window.Current.NativeWindowHandle
    Open-KeyAccount
    Wait-SessionStatus $keyTitle
    $null = Wait-For {
        (Get-FileWidthControl).Current.Value -eq $width -and (Find-Button '上传').Current.IsEnabled
    } 'first SSH session inherited the file panel after restart'
    $grip = Find-Control '远端文件面板宽度' ([System.Windows.Automation.ControlType]::Slider)
    (Get-FileWidthControl).SetValue(291)
    $null = Wait-For { (Get-FileWidthControl).Current.Value -eq 291 } 'resized after restart'
    $grip.SetFocus()
    $null = Wait-For { $grip.Current.HasKeyboardFocus } 'keyboard focus on the file divider'
    [TerminalWindowInput]::Enter($handle)
    $null = Wait-For { (Get-FileWidthControl).Current.Value -eq $width } 'divider reset to user default'
    Write-Output 'PASS terminal-only mode, new SSH tab defaults, restart and reset to the saved width'
    Test-SshWindowTransfer
    Write-Output 'PASS Ctrl+Alt+Shift+N retained the live SSH shell and verified a fresh SFTP download after closing the original window'
    (Find-Control '终端' ([System.Windows.Automation.ControlType]::Document)).SetFocus()
    Focus-Terminal
    Send-Line 'exit 23'
    Wait-SessionStatus $keyTitle 'Shell 已退出 · 23'
    $null = Wait-Text '(?m)^WINDOW-AFTER-\d+\s*$'
    Invoke-Button '重新连接'
    Wait-SessionStatus $keyTitle
    Focus-Terminal
    [TerminalWindowInput]::Chord($handle, @(17,188))
    Select-SettingsCategory '终端'
    Click-VisibleButton '关闭窗格'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    Send-Line 'exit'
    $null = Wait-For { (Find-Button '连接') -and !(Find-Tab $keyTitle) } 'last SSH exit returned the detached window to the home page'
    [WorkspaceWindows]::Close($handle, $process.Id)
    if (!$process.WaitForExit(5000) -or $process.ExitCode -ne 0) {
        throw 'The restored SSH window did not close cleanly'
    }
    Write-Output 'PASS detached SSH retained output after exit, reconnected, and returned home on automatic close'
} finally {
    if ($process) {
        if (!$process.HasExited) { $process.Kill(); $process.WaitForExit() }
        $process.Dispose()
    }
    $owned = Get-Item -LiteralPath $stage
    if ($owned.Parent.FullName -eq $tempRoot -and $owned.Name -eq $stageName) {
        Remove-Item -LiteralPath $owned.FullName -Recurse -Force
    }
}
