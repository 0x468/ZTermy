#Requires -Version 5.1
$readerExe = Join-Path $env:TEMP 'ztermy-nvda\nvda.exe'
$readerLog = Join-Path $env:TEMP 'ztermy-speech.log'

function Start-GuestReader {
    if ($env:USERNAME -ne 'WDAGUtilityAccount') { throw 'This reader test requires Windows Sandbox.' }
    $setup = Join-Path $env:TEMP 'nvda-launcher.exe'
    Copy-Item -LiteralPath (Join-Path $inputs 'nvda-launcher.exe') -Destination $setup
    $portable = Split-Path -LiteralPath $readerExe
    $installer = Start-Process -FilePath $setup -ArgumentList '--create-portable-silent', "--portable-path=`"$portable`"", '--minimal' -PassThru
    if (!$installer.WaitForExit(120000) -or $installer.ExitCode) { throw 'Could not create a portable screen reader.' }
    $profile = [IO.Directory]::CreateDirectory((Join-Path $env:TEMP 'ztermy-reader-profile')).FullName
    [IO.File]::WriteAllLines((Join-Path $profile 'nvda.ini'), @(
        '[general]', 'showWelcomeDialogAtStartup = False', 'playStartAndExitSounds = False', 'askToExit = False',
        '[update]', 'autoCheck = False', 'askedAllowUsageStats = True', 'allowUsageStats = False',
        '[speech]', 'synth = espeak', '[[espeak]]', 'volume = 10',
        '[keyboard]', 'speakTypedCharacters = 0', 'speakTypedWords = 0'))
    $arguments = @('--minimal', '--disable-addons', '--lang=zh_CN', "--config-path=`"$profile`"", "--log-file=`"$readerLog`"", '--log-level=12')
    $nvda = Start-Process -FilePath $readerExe -ArgumentList $arguments -PassThru
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while (!(Test-Path -LiteralPath $readerLog) -or !(Select-String -LiteralPath $readerLog -SimpleMatch 'NVDA initialized' -Quiet)) {
        if ($nvda.HasExited -or $clock.Elapsed.TotalSeconds -gt 40) { throw 'NVDA did not initialize.' }
        Start-Sleep -Milliseconds 150
    }
    (Get-Item -LiteralPath $readerExe).VersionInfo.ProductVersion
}

function Wait-ReaderSpeech([long]$Since, [string]$Text) {
    $pattern = '(?m)^Speaking [^\r\n]*' + [regex]::Escape($Text)
    $null = Wait-For {
        $file = [IO.File]::Open($readerLog, 'Open', 'Read', [IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete)
        $reader = [IO.StreamReader]::new($file, [Text.Encoding]::UTF8)
        try {
            $file.Position = $Since
            $reader.ReadToEnd() -match $pattern
        } finally { $reader.Dispose() }
    } "NVDA speech containing '$Text'"
}

function Test-ReaderFind {
    Send-Line 'for /L %I in (1,1,2) do @echo SPEECH-%PROCESSOR_ARCHITECTURE%-%I'
    $null = Wait-Text '(?m)^SPEECH-AMD64-2\s*$'
    Invoke-Button '查找终端内容'
    $null = Wait-FindField
    $mark = (Get-Item -LiteralPath $readerLog).Length
    Set-Field '查找终端内容' 'SPEECH-AMD64-'
    Wait-FindCount '2 / 2'
    Wait-ReaderSpeech $mark '2 / 2'
    $mark = (Get-Item -LiteralPath $readerLog).Length
    [TerminalWindowInput]::Chord($handle, @(16,13))
    Wait-FindCount '1 / 2'
    Wait-ReaderSpeech $mark '1 / 2'
    $mark = (Get-Item -LiteralPath $readerLog).Length
    Set-Field '查找终端内容' 'missing-reader-fixture'
    Wait-FindCount '无匹配'
    Wait-ReaderSpeech $mark '无匹配'
    $mark = (Get-Item -LiteralPath $readerLog).Length
    [TerminalWindowInput]::PressKeys($handle, 27)
    Focus-Terminal
    Wait-ReaderSpeech $mark '终端'
    '2 / 2', '1 / 2', '无匹配', '终端'
}

function Test-ReaderProfiles {
    $role = [System.Windows.Automation.ControlType]::MenuItem
    $trigger = Find-Button '选择终端类型'
    $trigger.SetFocus()
    $mark = (Get-Item -LiteralPath $readerLog).Length
    Invoke-Button '选择终端类型'
    $null = Wait-For { (Find-Control 'PowerShell' $role).Current.HasKeyboardFocus } 'the first menu item to receive focus'
    Wait-ReaderSpeech $mark 'PowerShell'
    $mark = (Get-Item -LiteralPath $readerLog).Length
    [TerminalWindowInput]::PressKeys($handle, 40)
    $null = Wait-For { (Find-Control '命令提示符' $role).Current.HasKeyboardFocus } 'the command prompt menu item to receive focus'
    Wait-ReaderSpeech $mark '命令提示符'
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { $trigger.Current.HasKeyboardFocus } 'focus to return to the menu button'

    Invoke-Button '选择终端类型'
    $ssh = Wait-For { Find-Control 'SSH 连接' $role } 'the SSH menu item'
    $ssh.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
    $null = Wait-For { Find-Button '连接' } 'the new SSH form'
    Invoke-Button '关闭标签页'
    Focus-Terminal
    'PowerShell', '命令提示符', 'SSH 连接'
}
