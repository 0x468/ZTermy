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
