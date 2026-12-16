function Invoke-FixtureCommand([string]$Command) {
    $sshOptions = @('-F', 'NUL', '-o', "UserKnownHostsFile=$knownHosts", '-o', 'StrictHostKeyChecking=yes',
        '-o', 'BatchMode=yes', '-o', 'IdentitiesOnly=yes', '-o', 'ConnectTimeout=10',
        '-p', [string]$fixture.port, '-i', $fixture.private_key)
    & ssh.exe @sshOptions "$($fixture.key_user)@$($fixture.host)" $Command
    if ($LASTEXITCODE -ne 0) { throw "Preparing or cleaning the isolated SFTP fixture failed ($LASTEXITCODE)" }
}

function Assert-FileInk([string]$Name, [int]$Left, [int]$Top, [int]$Side) {
    # An accessible name alone cannot detect clipped text or a missing SVG.
    Add-Type -AssemblyName System.Drawing
    $bitmap = [Drawing.Bitmap]::new($Side, $Side)
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    try {
        $null = Wait-For {
            $graphics.CopyFromScreen($Left, $Top, 0, 0, $bitmap.Size)
            $background = $bitmap.GetPixel(0, 0).GetBrightness()
            for ($y = 0; $y -lt $Side; $y++) {
                for ($x = 0; $x -lt $Side; $x++) {
                    if ([Math]::Abs($bitmap.GetPixel($x, $y).GetBrightness() - $background) -gt 0.2) { return $true }
                }
            }
        } "visible pixels inside $Name"
    } finally {
        $graphics.Dispose()
        $bitmap.Dispose()
    }
}

function Select-Upload([string]$LocalPath) {
    Invoke-Button '上传'
    Complete-FilePicker $LocalPath
}

function Find-FilePicker {
    $owner = [System.Windows.Automation.PropertyCondition]::new($element::ProcessIdProperty, [int]$process.Id)
    $class = [System.Windows.Automation.PropertyCondition]::new($element::ClassNameProperty, '#32770')
    $dialog = [System.Windows.Automation.AndCondition]::new($owner, $class)
    $candidate = $window.FindFirst($tree::Descendants, $dialog)
    if ($candidate) { return $candidate }
    $element::RootElement.FindFirst($tree::Children, $dialog)
}

function Complete-FilePicker([string]$LocalPath, [switch]$Save, [string]$ExpectedName, [switch]$Folder) {
    $dialog = Wait-For { Find-FilePicker } 'native file picker owned by the test process'
    $edit = [System.Windows.Automation.PropertyCondition]::new($element::ClassNameProperty, 'Edit')
    $id = if ($Folder) { '1152' } elseif ($Save) { '1001' } else { '1148' }
    $nameId = [System.Windows.Automation.PropertyCondition]::new($element::AutomationIdProperty, $id)
    $field = Wait-For {
        $dialog.FindFirst($tree::Descendants, [System.Windows.Automation.AndCondition]::new($edit, $nameId))
    } 'file name control in the native picker'
    $button = [System.Windows.Automation.PropertyCondition]::new($element::ClassNameProperty, 'Button')
    $openId = [System.Windows.Automation.PropertyCondition]::new($element::AutomationIdProperty, '1')
    $confirm = $dialog.FindFirst($tree::Descendants, [System.Windows.Automation.AndCondition]::new($button, $openId))
    [TerminalWindowInput]::SelectFile([IntPtr]$field.Current.NativeWindowHandle, [IntPtr]$confirm.Current.NativeWindowHandle, $LocalPath, $ExpectedName)
    $null = Wait-For { [TerminalWindowInput]::GetForegroundWindow() -eq $handle } 'return from native file picker'
}

function Find-StagingNotice([string]$Directory) {
    if (-not $window.FindFirst($tree::Descendants, (Named '请核对远端暂存文件'))) { return }
    $role = [System.Windows.Automation.PropertyCondition]::new($element::ControlTypeProperty, [System.Windows.Automation.ControlType]::Text)
    foreach ($label in $window.FindAll($tree::Descendants, $role)) {
        if ($label.Current.Name -match ('^/.*?/' + [regex]::Escape($Directory) + '/(\.ztermy-[a-f0-9]{32}\.part)$')) {
            return $Matches[1]
        }
    }
}

function Test-MultiFilePicker([SshTestLink]$Link, [string]$Directory, [string]$StagePath) {
    $names = @('清单 一.txt', '清单 二.txt')
    $paths = foreach ($name in $names) { Join-Path $StagePath $name }
    try {
        [IO.File]::WriteAllText($paths[0], 'first')
        [IO.File]::WriteAllText($paths[1], 'second')
        $document = Find-Control '终端' ([System.Windows.Automation.ControlType]::Document)
        $document.SetFocus()
        Focus-Terminal
        $bounds = $document.Current.BoundingRectangle
        $pad = 10 * [TerminalWindowInput]::GetDpiForWindow($handle) / 96
        Send-Line ('printf "\033[2J\033[H%s\n" "~/{0}/missing"' -f $Directory)
        $null = Wait-Text ("\A~/" + [regex]::Escape($Directory))
        $Link.HoldReplies()
        try {
            Select-Upload ('"{0}" "{1}"' -f $paths)
            $null = Wait-For { $Link.HoldingReply -and (Find-Button '取消传输') } 'first picker item awaiting a reply'
            [TerminalWindowInput]::ControlClick($handle, [int]($bounds.Left + $pad + 2), [int]($bounds.Top + $pad + 4))
            $null = Wait-RemoteAddress
        } finally { $Link.ResumeReplies() }
        $null = Wait-For {
            $window.FindFirst($tree::Descendants, (Named '路径不存在')) -and
                $window.FindFirst($tree::Descendants, (Named '已上传 2 个文件'))
        } 'terminal path lookup neither interrupts nor redirects the batch'
        [TerminalWindowInput]::PressKeys($handle, 27)
        $null = Wait-For {
            (Find-Button $names[0]).Current.IsEnabled -and (Find-Button $names[1]).Current.IsEnabled
        } 'native multi-file picker upload and refreshed remote list'
        Invoke-FixtureCommand ("cd '$Directory' && printf first | cmp - '{0}' && printf second | cmp - '{1}'" -f $names)
    } finally {
        foreach ($path in $paths) { [IO.File]::Delete($path) }
        Invoke-FixtureCommand ("cd '$Directory' && rm -f -- '{0}' '{1}'" -f $names)
    }
}

function Test-InterruptedUpload([SshTestLink]$Link, [string]$Directory, [string]$LocalPath) {
    Invoke-Button $Directory
    $null = Wait-For {
        $upload = Find-Button '上传'
        $upload -and $upload.Current.IsEnabled -and -not (Find-Button $Directory)
    } 'isolated remote directory'
    Test-MultiFilePicker $Link $Directory (Split-Path -Parent $LocalPath)
    $pending = Join-Path (Split-Path -Parent $LocalPath) 'z-pending.txt'
    try {
        [IO.File]::WriteAllText($pending, 'must not transfer')
        $Link.CutUploadAfter(256KB)
        Select-Upload ('"{0}" "{1}"' -f $LocalPath, $pending)
        $null = Wait-For { Find-Button '重新连接' } 'link cut during the first file of a batch'
        Invoke-FixtureCommand "test ! -e '$Directory/z-pending.txt'"
    } finally {
        [IO.File]::Delete($pending)
    }
    if (-not $Link.Completion.Wait(3000)) { throw 'File transfer test link did not close' }
    $null = Wait-For { Find-Button '复制暂存路径' } 'copy action for the exact staging path'
    Wait-For { Find-StagingNotice $Directory } 'remote staging file in the transfer error'
}
