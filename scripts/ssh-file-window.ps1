function Invoke-FixtureCommand([string]$Command) {
    $sshOptions = @('-F', 'NUL', '-o', "UserKnownHostsFile=$knownHosts", '-o', 'StrictHostKeyChecking=yes',
        '-o', 'BatchMode=yes', '-o', 'IdentitiesOnly=yes', '-o', 'ConnectTimeout=10',
        '-p', [string]$fixture.port, '-i', $fixture.private_key)
    & ssh.exe @sshOptions "$($fixture.key_user)@$($fixture.host)" $Command
    if ($LASTEXITCODE -ne 0) { throw "Preparing or cleaning the isolated SFTP fixture failed ($LASTEXITCODE)" }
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

function Complete-FilePicker([string]$LocalPath, [switch]$Save, [string]$ExpectedName) {
    $dialog = Wait-For { Find-FilePicker } 'native file picker owned by the test process'
    $edit = [System.Windows.Automation.PropertyCondition]::new($element::ClassNameProperty, 'Edit')
    $id = if ($Save) { '1001' } else { '1148' }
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

function Test-InterruptedUpload([SshTestLink]$Link, [string]$Directory, [string]$LocalPath) {
    Invoke-Button $Directory
    $null = Wait-For {
        $upload = Find-Button '上传'
        $upload -and $upload.Current.IsEnabled -and -not (Find-Button $Directory)
    } 'isolated remote directory'
    $Link.CutUploadAfter(256KB)
    Select-Upload $LocalPath
    $null = Wait-For { Find-Button '重新连接' } 'link cut during a real upload'
    if (-not $Link.Completion.Wait(3000)) { throw 'File transfer test link did not close' }
    $null = Wait-For { Find-Button '复制暂存路径' } 'copy action for the exact staging path'
    Wait-For { Find-StagingNotice $Directory } 'remote staging file in the transfer error'
}
