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
. (Join-Path $PSScriptRoot 'split-input.ps1')
. (Join-Path $PSScriptRoot 'ssh-fields.ps1')
. (Join-Path $PSScriptRoot 'ssh-file-navigation.ps1')

$fixture = Get-Content -LiteralPath (Join-Path $Lab 'settings.json') -Raw | ConvertFrom-Json
$fingerprints = @(Get-LabFingerprints $fixture (Join-Path $Lab 'known_hosts'))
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
    $grip = Find-Control '远端文件面板宽度' ([System.Windows.Automation.ControlType]::Slider)
    if ($grip) { $grip.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern) }
}

function Confirm-SplitPane([int]$Index, [string]$Title, [string]$Directory) {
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
    Invoke-Button '远端文件'
    $null = Wait-For { (Find-Button '上传').Current.IsEnabled } 'initial SFTP directory'
    Edit-RemoteAddress
    Submit-RemoteAddress '/'
    $null = Wait-For { (Find-Button '后退').Current.IsEnabled } 'key session at the filesystem root'
    $width = 368
    (Get-FileWidthControl).SetValue($width)
    $null = Wait-For { (Get-FileWidthControl).Current.Value -eq $width } 'custom file width'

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
    $tab = (Find-Tab $passwordTitle).Current.BoundingRectangle
    $target = $window.FindFirst($tree::Descendants, $documents).Current.BoundingRectangle
    Move-SplitItem ($tab.Left + $tab.Width / 2) ($tab.Top + $tab.Height / 2) ($target.Left + $target.Width * 0.75) ($target.Top + $target.Height / 2)
    Confirm-SplitPane 1 $passwordTitle $passwordHome
    [TerminalWindowInput]::Chord($handle, @(17,70))
    Wait-FileFilter
    Set-Field '筛选文件名' 'keep-filter'
    (Get-SplitPanes)[0].SetFocus()
    Confirm-SplitPane 0 $keyTitle '/'
    if (Find-Control '筛选文件名' ([System.Windows.Automation.ControlType]::Edit)) { throw 'File filter leaked across sessions' }
    $area = (Get-SplitPanes)[1].Current.BoundingRectangle
    [TerminalWindowInput]::MovePointer($handle, ($area.Left + $area.Width / 2), ($area.Top + $area.Height / 2))
    [TerminalWindowInput]::LeftButton($true)
    [TerminalWindowInput]::LeftButton($false)
    Wait-SessionStatus $passwordTitle
    $filter = Wait-For { Find-Control '筛选文件名' ([System.Windows.Automation.ControlType]::Edit) } 'return to the original file filter'
    $value = $filter.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value
    if ($value -cne 'keep-filter') { throw 'File filter changed while another pane was active' }
    if ($filter.Current.HasKeyboardFocus) { throw 'File filter stole focus from the clicked terminal' }
    $null = Wait-For { (Get-SplitPanes)[1].Current.HasKeyboardFocus } 'clicked terminal owns the keyboard despite the open filter'
    $filter.SetFocus()
    [TerminalWindowInput]::PressKeys($handle, 27)
    (Get-SplitPanes)[1].SetFocus()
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
    if (!$process.CloseMainWindow() -or !$process.WaitForExit(5000) -or $process.ExitCode -ne 0) {
        throw 'The SSH split window did not close cleanly'
    }
    Write-Output 'PASS split kept the target sidebar width and switched terminal focus, SSH status and SFTP directory together'
    $process.Dispose()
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
    if (!$process.CloseMainWindow() -or !$process.WaitForExit(5000) -or $process.ExitCode -ne 0) {
        throw 'The restored SSH window did not close cleanly'
    }
    Write-Output 'PASS terminal-only mode, new SSH tab defaults, restart and reset to the saved width'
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
