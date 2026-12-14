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
        if (args.Length != 2 || args[0] != "--new-window") return 1;
        string path = Path.GetFullPath(args[1]);
        if (!path.StartsWith(Path.GetTempPath() + "ztermy-", StringComparison.OrdinalIgnoreCase)) return 2;
        if (File.ReadAllText(path) == "in-place") {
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
}

function Remove-EditorFixture([string]$Stage) {
    $root = [IO.Path]::GetFullPath((Join-Path $Stage 'editor-local'))
    if (![IO.Directory]::Exists($root)) { return }
    if ([IO.Path]::GetDirectoryName($root) -ne $Stage -or [IO.Path]::GetFileName($Stage) -notmatch '^ztermy-ssh-[0-9a-f]{32}$') {
        throw 'Unexpected SSH editor fixture directory'
    }
    [IO.Directory]::Delete($root, $true)
}

function Test-UnavailablePreview([string]$Copy) {
    $locked = [IO.File]::Open($Copy, 'Open', 'Read', 'None')
    try {
        [TerminalWindowInput]::Chord($handle, @(17,87))
        Invoke-Button '删除副本'
        $null = Wait-For { Find-Button '在文件夹中显示' } 'copy locked between preview and close'
    } finally {
        $locked.Dispose()
    }
    $null = Wait-For { Find-Button '另存到本机…' } 'preview after file unlock'

    [IO.File]::WriteAllBytes($Copy, [byte[]]@(0,1))
    Wait-EditorNotice '二进制'
    if ((Find-Button '查找') -or (Find-Button '另存到本机…') -or (Find-Button '上传').Current.IsEnabled) {
        throw 'Unreadable copy could export an obsolete preview'
    }
    [TerminalWindowInput]::Chord($handle, @(17,87))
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
    $null = Wait-For { Find-Button '另存到本机…' } 'preview recovered with the last uploaded content'
    [IO.File]::WriteAllBytes($Copy, [byte[]]::new(1MB + 1))
    Wait-EditorNotice '1 MiB'
    [TerminalWindowInput]::Chord($handle, @(17,87))
    $null = Wait-For { Find-Button '保留并关闭' } 'close an oversized copy without discarding unknown bytes'
    if (Find-Button '删除副本') { throw 'Unverified copy offered for deletion' }
    Invoke-Button '取消'
    [IO.File]::WriteAllText($Copy, 'in-place')
    $null = Wait-For { Find-Button '另存到本机…' } 'preview after oversized save'
}

function Test-ExternalEditor([string]$Before) {
    $root = Join-Path $stage 'editor-local'
    if ($process.StartInfo.EnvironmentVariables['LOCALAPPDATA'] -ne $root -or
        ![IO.File]::Exists((Join-Path $root 'Programs\Microsoft VS Code\Code.exe'))) {
        throw 'External editor regression requires New-EditorFixture before starting ztermy'
    }
    Invoke-InRemoteEditor $doc -External {
        foreach ($expected in 'in-place', 'replaced') {
            if ($expected -eq 'replaced') {
                $copy = [IO.File]::ReadAllText((Join-Path $root 'opened.txt'))
                Test-UnavailablePreview $copy
                Invoke-Button '重新打开'
            }
            $null = Wait-For {
                $window.Current.Name -ceq "● $doc — ztermy" -and (Find-Button '上传').Current.IsEnabled
            } "detected $expected save"
            Invoke-FixtureCommand $Before
            Invoke-Button '上传'
            $null = Wait-For {
                $upload = Find-Button '上传'
                $upload -and !$upload.Current.IsEnabled -and $window.Current.Name -ceq "$doc — ztermy"
            } 'external edit acknowledged'
            if ($expected -eq 'in-place') {
                Invoke-Button '行 1，列 1'
                Set-Field '转到行' '1:4'
                Invoke-Button '跳转'
                Wait-EditorPosition '行 1，列 4'
                [TerminalWindowInput]::Text($handle, 'x')
                Wait-EditorPosition '行 1，列 4'
            }
            $Before = "cd '$folder' && printf '$expected' | cmp - '$doc' && stat -c %a '$doc' | grep -qx 750"
        }
        Invoke-FixtureCommand $Before
        [TerminalWindowInput]::Chord($handle, @(17,87))
        Invoke-Button '删除副本'
    }
    $copy = [IO.File]::ReadAllText((Join-Path $root 'opened.txt'))
    $null = Wait-For { ![IO.Directory]::Exists([IO.Path]::GetDirectoryName($copy)) } 'external copy directory removed'
    Write-Output 'PASS external editor, stale discard blocked, oversized copy protected, in-place and replacement saves uploaded only on request'
}
