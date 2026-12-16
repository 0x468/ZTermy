#Requires -Version 5.1

function New-EditorFixture([Diagnostics.ProcessStartInfo]$StartInfo, [string]$Stage) {
    # ztermy discovers editors at startup. Restrict both the installation and the copies to this child.
    $root = Join-Path $Stage 'editor-local'
    $bin = [IO.Directory]::CreateDirectory((Join-Path $root 'Programs\Microsoft VS Code'))
    $StartInfo.EnvironmentVariables['LOCALAPPDATA'] = $root
    $StartInfo.EnvironmentVariables['TMP'] = $root
    $StartInfo.EnvironmentVariables['TEMP'] = $root
    Add-Type -OutputAssembly (Join-Path $bin.FullName 'Code.exe') -OutputType WindowsApplication -TypeDefinition @'
using System;
using System.IO;

public static class EditorFixture {
    public static int Main(string[] args) {
        bool custom = Path.GetFileName(typeof(EditorFixture).Assembly.Location) != "Code.exe";
        if (custom ? args.Length != 1 : args.Length != 2 || args[0] != "--new-window") return 1;
        string path = Path.GetFullPath(args[args.Length - 1]);
        if (!path.StartsWith(Path.GetTempPath() + "ztermy-", StringComparison.OrdinalIgnoreCase)) return 2;
        if (custom) {
            File.WriteAllText(path, "custom");
            File.WriteAllText(Path.Combine(Path.GetTempPath(), "custom-opened.txt"), path);
        } else if (File.ReadAllText(path) == "in-place") {
            File.WriteAllText(path + ".new", "replaced");
            File.Replace(path + ".new", path, null);
        } else {
            File.WriteAllText(path, "in-place");
            File.WriteAllText(Path.Combine(Path.GetTempPath(), "opened.txt"), path);
        }
        return 0;
    }
}
'@
    [IO.File]::Copy((Join-Path $bin.FullName 'Code.exe'), (Join-Path $root '测试 编辑器.exe'))
}

function Remove-EditorFixture([string]$Stage) {
    $root = [IO.Path]::GetFullPath((Join-Path $Stage 'editor-local'))
    if (![IO.Directory]::Exists($root)) { return }
    if ([IO.Path]::GetDirectoryName($root) -ne $Stage -or [IO.Path]::GetFileName($Stage) -notmatch '^ztermy-ssh-[0-9a-f]{32}$') {
        throw 'Unexpected SSH editor fixture directory'
    }
    [IO.Directory]::Delete($root, $true)
}

function Start-ExternalEditor([switch]$Shortcut, [switch]$Custom) {
    $root = Join-Path $stage 'editor-local'
    if ($process.StartInfo.EnvironmentVariables['LOCALAPPDATA'] -ne $root -or
        ![IO.File]::Exists((Join-Path $root 'Programs\Microsoft VS Code\Code.exe'))) {
        throw 'External editor regression requires New-EditorFixture before starting ztermy'
    }
    if ($Shortcut) {
        [TerminalWindowInput]::PressKeys($handle, 115)
    } else {
        Open-FileMenu $doc
        $item = [System.Windows.Automation.ControlType]::MenuItem
        $rect = (Find-Control '打开方式' $item).Current.BoundingRectangle
        [TerminalWindowInput]::MovePointer($handle, ($rect.Left + $rect.Width / 2), ($rect.Top + $rect.Height / 2))
        $label = if ($Custom) { '选择其他程序…' } else { 'VS Code' }
        Click-VisibleControl (Wait-For { Find-Control $label $item } "$label submenu item")
        if ($Custom) { Complete-FilePicker (Join-Path $root '测试 编辑器.exe') }
    }
    $null = Wait-For {
        $active = [TerminalWindowInput]::GetForegroundWindow()
        if ($active -ne $handle -and [WorkspaceWindows]::Owned($active, $process.Id)) {
            throw 'External editing opened another ztermy window'
        }
        (Find-Button '上传更改').Current.IsEnabled
    } 'external save awaiting upload in the source workspace'
    $owned = [System.Windows.Automation.PropertyCondition]::new($element::ProcessIdProperty, $process.Id)
    foreach ($frame in $element::RootElement.FindAll($tree::Children, $owned)) {
        if ($frame.Current.Name -in "$doc — ztermy", "● $doc — ztermy") {
            throw 'External editing also opened a built-in editor'
        }
    }
    $record = if ($Custom) { 'custom-opened.txt' } else { 'opened.txt' }
    [IO.File]::ReadAllText((Join-Path $root $record))
}

function Close-ExternalCopy([string]$Copy) {
    Invoke-Button '结束外部编辑'
    Invoke-Button '删除副本'
    $null = Wait-For {
        !(Find-Button '结束外部编辑') -and ![IO.Directory]::Exists([IO.Path]::GetDirectoryName($Copy))
    } 'external copy directory removed'
}

function Wait-CleanCopy {
    $null = Wait-For {
        (Find-Button '重新打开副本').Current.IsEnabled -and !(Find-Button '上传更改') -and !(Find-Button '打开副本位置')
    } 'external copy is in sync'
}

function Test-UnavailableCopy([string]$Copy) {
    $locked = [IO.File]::Open($Copy, 'Open', 'Read', 'None')
    try {
        Invoke-Button '结束外部编辑'
        Invoke-Button '删除副本'
        $null = Wait-For { Find-Button '打开副本位置' } 'locked copy kept after failed deletion'
    } finally {
        $locked.Dispose()
    }
    Wait-CleanCopy

    [IO.File]::WriteAllBytes($Copy, [byte[]]@(0,1))
    Wait-EditorNotice '二进制'
    if ((Find-Button '上传更改').Current.IsEnabled) { throw 'Binary copy offered for upload' }
    Invoke-Button '结束外部编辑'
    $null = Wait-For { Find-Button '删除副本' } 'discard unreadable copy'
    $written = [IO.File]::GetLastWriteTimeUtc($Copy)
    [IO.File]::WriteAllBytes($Copy, [byte[]]@(0,2))
    [IO.File]::SetLastWriteTimeUtc($Copy, $written)
    Invoke-Button '删除副本'
    Wait-EditorNotice '本机副本已变化'
    if ([BitConverter]::ToString([IO.File]::ReadAllBytes($Copy)) -ne '00-02') {
        throw 'A stale confirmation discarded a newer binary save'
    }
    [IO.File]::WriteAllText($Copy, 'in-place')
    Wait-CleanCopy

    [IO.File]::WriteAllBytes($Copy, [byte[]]::new(1MB + 1))
    Wait-EditorNotice '1 MiB'
    if ((Find-Button '上传更改').Current.IsEnabled) { throw 'Oversized copy offered for upload' }
    Invoke-Button '结束外部编辑'
    $null = Wait-For { Find-Button '保留并关闭' } 'close an oversized copy without discarding unknown bytes'
    if (Find-Button '删除副本') { throw 'Unverified copy offered for deletion' }
    Invoke-Button '取消'
    [IO.File]::WriteAllText($Copy, 'in-place')
    Wait-CleanCopy
}

function Test-CustomEditor {
    $copy = Start-ExternalEditor -Custom
    Close-ExternalCopy $copy
    Click-VisibleButton '设置'
    Select-SettingsCategory '文件管理'
    Invoke-Button '选择程序…'
    Complete-FilePicker (Join-Path $stage 'editor-local\测试 编辑器.exe')
    $null = Wait-For { (Find-Button '自定义') -and (Find-Button '清除自定义编辑器') } 'selected custom default'
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { !(Find-Button '双击') } 'close settings'
    Click-VisibleButton $doc
    Wait-FileRow $doc
    $copy = Start-ExternalEditor -Shortcut -Custom
    if ([IO.File]::ReadAllText($copy) -cne 'custom') { throw 'Custom editor did not receive its copy as one argument' }
    Invoke-Button '关闭标签页'
    $null = Wait-For { Find-Button '保留副本并关闭' } 'protect open external file on tab close'
    Invoke-Button '取消'
    $null = Wait-For { !(Find-Button '保留副本并关闭') } 'keep monitoring'
    Close-ExternalCopy $copy
    Click-VisibleButton '设置'
    Select-SettingsCategory '文件管理'
    Click-VisibleButton '清除自定义编辑器'
    $null = Wait-For { (Find-Button '选择程序…') -and !(Find-Button '自定义') } 'custom editor removed'
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { !(Find-Button '双击') } 'close settings'
    'PASS one-off custom program, native picker, F4 with spaces and Unicode, tab close and reset'
}

function Test-ExternalEditor([string]$Before) {
    $copy = Start-ExternalEditor
    Click-VisibleButton 'binary.txt'
    Wait-FileRow 'binary.txt'
    foreach ($expected in 'in-place', 'replaced') {
        if ($expected -eq 'replaced') {
            Test-UnavailableCopy $copy
            Invoke-Button '重新打开副本'
            $null = Wait-For { (Find-Button '上传更改').Current.IsEnabled } 'detected replacement save'
        }
        if ([IO.File]::ReadAllText($copy) -cne $expected) { throw 'External editor did not reuse its copy' }
        Invoke-FixtureCommand $Before
        Invoke-Button '上传更改'
        Wait-CleanCopy
        $Before = "cd '$folder' && printf '$expected' | cmp - '$doc' && stat -c %a '$doc' | grep -qx 750"
        Invoke-FixtureCommand $Before
    }
    Close-ExternalCopy $copy
    Test-CustomEditor
    Write-Output 'PASS direct external editing, usable file list, protected local copy, explicit in-place and replacement uploads'
}
