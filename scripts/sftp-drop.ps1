#Requires -Version 5.1
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing -TypeDefinition @'
using System;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;

public static class ExternalFileDrag {
    [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr hwnd, int mode);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr window, uint flags);

    public static void Run(IntPtr target, string[] paths, int x, int y, bool cancel, Action<bool> button) {
        // Drive the OLE loop from this MTA test, with a real drag source on its own STA.
        var point = new Point(x, y);
        var start = new Point(x - 270, y);
        var ready = new ManualResetEventSlim();
        var pressed = new ManualResetEventSlim();
        var accepted = new ManualResetEventSlim();
        Exception error = null;
        DragDropEffects? result = null;
        Form source = null;
        var thread = new Thread(() => {
            try {
                using (source = new Form {
                    FormBorderStyle = FormBorderStyle.None, ShowInTaskbar = false,
                    StartPosition = FormStartPosition.Manual, Size = new Size(160, 56),
                    Location = new Point(start.X - 80, start.Y - 28), TopMost = true
                }) {
                    source.Shown += (sender, e) => {
                        ShowWindow(source.Handle, 5);
                        source.Activate();
                        ready.Set();
                    };
                    source.MouseDown += (sender, e) => {
                        // OLE may wait for pointer movement before the first GiveFeedback.
                        pressed.Set();
                        result = source.DoDragDrop(new DataObject(DataFormats.FileDrop, paths), DragDropEffects.Copy);
                        source.Close();
                    };
                    source.GiveFeedback += (sender, e) => {
                        if ((e.Effect & DragDropEffects.Copy) != 0) accepted.Set();
                    };
                    source.QueryContinueDrag += (sender, e) => {
                        if (e.Action == DragAction.Drop && (cancel || GetAncestor(WindowFromPoint(Cursor.Position), 2) != target))
                            e.Action = DragAction.Cancel;
                    };
                    Application.Run(source);
                }
            } catch (Exception ex) { error = ex; }
        });
        thread.SetApartmentState(ApartmentState.STA);
        thread.IsBackground = true;
        thread.Start();
        try {
            if (!ready.Wait(3000) || !SpinWait.SpinUntil(() => WindowFromPoint(start) == source.Handle, 1000))
                throw new InvalidOperationException("File drag source did not appear.", error);
            Cursor.Position = start;
            button(true);
            try {
                if (!pressed.Wait(2000)) throw new TimeoutException("Drag source did not receive the mouse press.");
                Cursor.Position = point;
                if (!accepted.Wait(2000)) throw new TimeoutException("OLE drop target did not accept files.");
            } finally { button(false); }
        } finally {
            if (!thread.Join(2000)) {
                source.BeginInvoke(new Action(source.Close));
                if (!thread.Join(1000)) throw new TimeoutException("OLE drag did not finish.");
            }
            ready.Dispose();
            pressed.Dispose();
            accepted.Dispose();
        }
        if (error != null) throw error;
        if (result != (cancel ? DragDropEffects.None : DragDropEffects.Copy))
            throw new InvalidOperationException("Unexpected OLE drop result: " + result);
    }
}
'@

function Invoke-FileDrop([string[]]$Paths, [int]$X, [int]$Y, [switch]$Cancel, [scriptblock]$WhileDragging) {
    [TerminalWindowInput]::MovePointer($handle, $X, $Y)
    [ExternalFileDrag]::Run($handle, $Paths, $X, $Y, $Cancel.IsPresent, {
        param($down)
        try { if (!$down -and $WhileDragging) { & $WhileDragging } }
        finally { [TerminalWindowInput]::LeftButton($down) }
    })
}

function Send-FileToRow([string[]]$Paths, [string]$Row, [switch]$Cancel) {
    $box = (Wait-For { Find-Button $Row } "drop target $Row").Current.BoundingRectangle
    Invoke-FileDrop -Paths $Paths -X ($box.Left + $box.Width / 2) -Y ($box.Top + $box.Height / 2) -Cancel:$Cancel
}

function Test-ExternalSidebar {
    $name = '外部 文件.bin'
    $source = Join-Path $stage $name
    [IO.File]::Copy($payload, $source)
    try {
        $shell = (Find-Control '终端' ([System.Windows.Automation.ControlType]::Document)).Current.BoundingRectangle
        Invoke-FileDrop -Paths $payload -X ($shell.Left + $shell.Width / 2) -Y ($shell.Top + $shell.Height / 2)
        Send-FileToRow $payload 'targets' -Cancel
        Send-FileToRow $payload '上一级'
        Send-FileToRow $source 'targets'
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named "$name · 2.0 MiB 已完成")) } 'OLE upload to a sidebar subdirectory'
        $hash = (Get-FileHash -LiteralPath $payload).Hash
        if ((Read-Terminal) -match 'payload\.bin') { throw 'Windows file drop inserted a local path into SSH' }
        if ((Get-FileHash -LiteralPath $source).Hash -ne $hash) { throw 'Drag changed the local source' }
        Invoke-FixtureCommand "cd '$remote' && test ! -e payload.bin && test ! -e targets/payload.bin && echo '$hash  targets/$name' | sha256sum --check --status"
        [IO.File]::WriteAllText($source, 'changed')
        Send-FileToRow $source 'targets'
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '远端已有同名文件')) } 'external upload conflict'
        Invoke-FixtureCommand "cd '$remote/targets' && echo '$hash  $name' | sha256sum --check --status"
        Write-Output 'PASS Windows file drop into SSH sidebar, original bytes, cancellation, toolbar ignored and no overwrite'
    } finally {
        [IO.File]::Delete($source)
    }
}

function Test-ExternalSftp {
    Invoke-ButtonDoubleClick 'targets'
    $row = '外部 文件.bin'
    $null = Wait-For { Find-Button $row } 'previous sidebar upload'
    $folder = [IO.Directory]::CreateDirectory((Join-Path $stage 'folder')).FullName
    $collision = Join-Path $folder $row
    $late = Join-Path $folder 'late.txt'
    $tail = Join-Path $folder 'last.txt'
    try {
        [IO.File]::WriteAllText($late, 'removed during drag')
        $box = (Find-Button $row).Current.BoundingRectangle
        Invoke-FileDrop -Paths @($payload, $late) -X ($box.Left + $box.Width / 2) -Y ($box.Top + $box.Height / 2) -WhileDragging {
            [IO.File]::Delete($late)
        }
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '找不到本机文件 late.txt')) } 'missing source rejected before uploading the first file'
        Invoke-FixtureCommand "cd '$remote/targets' && test ! -e late.txt && test ! -e payload.bin"

        [IO.File]::WriteAllText($tail, 'last in batch')
        $origin.HoldReplies()
        try {
            Send-FileToRow @($payload, $tail) $row
            $null = Wait-For { $origin.HoldingReply -and (Find-Button '取消传输') } 'first batch upload awaiting a reply'
            Invoke-Button '取消传输'
            $null = Wait-For { !(Find-Button '取消传输').Current.IsEnabled } 'batch cancellation requested'
        } finally { $origin.ResumeReplies() }
        $null = Wait-For { !(Find-Button '取消传输') } 'batch cancellation finished'
        Invoke-FixtureCommand "cd '$remote/targets' && test ! -e payload.bin && test ! -e last.txt && test `$(find . -name '.ztermy-*.part' | wc -l) -eq 0"

        [IO.File]::WriteAllText($late, 'removed after preflight')
        $origin.HoldReplies()
        try {
            Send-FileToRow @($payload, $late, $tail) $row
            $null = Wait-For { $origin.HoldingReply -and (Find-Button '取消传输') } 'validated all sources'
            [IO.File]::Delete($late)
        } finally { $origin.ResumeReplies() }
        $null = Wait-For { (Find-Button 'payload.bin').Current.IsEnabled } 'partial success refreshed the directory'
        Invoke-FixtureCommand "cd '$remote/targets' && test ! -e last.txt && test ! -e late.txt && printf remote > late.txt"

        # One completed file, one listed conflict and one name created after the listing.
        [IO.File]::WriteAllText($late, 'local')
        [IO.File]::WriteAllText($collision, 'must not overwrite')
        Send-FileToRow @($payload, $collision, $late, $tail) $row
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '已上传 1 · 跳过同名 3')) } 'retry skips listed and late conflicts'
        $null = Wait-For { (Find-Button 'last.txt').Current.IsEnabled } 'remote listing refreshed after the last upload'
        Select-TabItem $keyTitle
        Wait-SessionStatus $keyTitle
        Invoke-LayoutItem '文件传输'
        $summary = "$keyTitle · 上传"
        $null = Wait-For {
            $window.FindFirst($tree::Descendants, (Named "找不到本机文件 late.txt · $summary 2 个项目 · $keyHome/$remote/targets")) -and
            $window.FindFirst($tree::Descendants, (Named "已跳过同名文件 · $summary 3/4 · $keyHome/$remote/targets/late.txt")) -and
                $window.FindFirst($tree::Descendants, (Named "已完成 · $summary 4/4 · $keyHome/$remote/targets/last.txt"))
        } 'transfer history identifies the skipped file and the next completed one'
        Invoke-LayoutItem '文件传输'
        Select-TabItem "SFTP · $keyTitle"
        Wait-SftpWorkspace $keyTitle
        $hash = (Get-FileHash -LiteralPath $payload).Hash
        $tailHash = (Get-FileHash -LiteralPath $tail).Hash
        Invoke-FixtureCommand "cd '$remote/targets' && printf remote | cmp - late.txt && test `$(find . -name '.ztermy-*.part' | wc -l) -eq 0 && printf '%s\n' '$hash  payload.bin' '$hash  $row' '$tailHash  last.txt' | sha256sum --check --status"
        Test-SftpFolders $row
        Test-SftpDoubleClick $folder
        Invoke-ButtonDoubleClick '远端上级目录'
        $null = Wait-For { (Find-Button 'anchor.txt').Current.IsEnabled } 'SFTP parent after OLE upload'
        Write-Output 'PASS standalone SFTP multi-drop, vanished source, cancellation, partial refresh, retry, late collision and byte equality'
    } finally {
        [IO.File]::Delete($collision)
        [IO.File]::Delete($late)
        [IO.File]::Delete($tail)
        [IO.Directory]::Delete($folder)
    }
}

function Move-SftpFile([string]$From, [string]$To, [switch]$Cancel) {
    $a = (Wait-For { Find-Button $From } "source $From").Current.BoundingRectangle
    $b = (Wait-For { Find-Button $To } "target $To").Current.BoundingRectangle
    Move-SplitItem ($a.Left + $a.Width / 2) ($a.Top + $a.Height / 2) ($b.Left + $b.Width / 2) ($b.Top + $b.Height / 2) -Cancel:$Cancel
}

function Test-SftpScrollDrop {
    Invoke-FixtureCommand ('cd {0}/targets && mkdir aaa && for i in $(seq -w 0 39); do mkdir group-$i; done' -f $remote)
    Invoke-Button 'targets'
    $null = Wait-For { Find-Button 'aaa' } 'unfiltered first directory'
    [TerminalWindowInput]::Chord($handle, @(17,70))
    Wait-FileFilter
    [TerminalWindowInput]::Text($handle, 'group-')
    $null = Wait-For { !(Find-Button 'aaa') -and (Find-Button 'group-00') } 'filtered directories'
    $from = (Find-Button 'skip.txt').Current.BoundingRectangle
    $first = (Find-Button 'group-00').Current.BoundingRectangle
    $grip = (Find-Control '本机文件区比例' ([System.Windows.Automation.ControlType]::Slider)).Current.BoundingRectangle
    $x = $from.Left + $from.Width / 2
    $y = $from.Top + $from.Height / 2
    $tx = $first.Left + 80
    $ty = $grip.Bottom - 8 * $dpi
    foreach ($cancel in 'Escape', 'middle click') {
        [TerminalWindowInput]::MovePointer($handle, $x, $y)
        [TerminalWindowInput]::LeftButton($true)
        try {
            [TerminalWindowInput]::MovePointer($handle, $x + 30, $y)
            [TerminalWindowInput]::MovePointer($handle, $tx, $ty)
            $null = Wait-For { !(Find-Button 'group-00') -and (Find-Button 'group-20') } 'stationary pointer scrolls the destination'
            if ($cancel -eq 'Escape') {
                [TerminalWindowInput]::PressKeys($handle, 27)
            } else {
                # WM_MBUTTONDOWN / UP with the primary button still held.
                [TerminalWindowInput]::Pointer($handle, 0x207, $tx, $ty, 17)
                [TerminalWindowInput]::Pointer($handle, 0x208, $tx, $ty, 1)
            }
        } finally {
            [TerminalWindowInput]::LeftButton($false)
        }
        $null = Wait-For { (Find-Button 'group-00').Current.BoundingRectangle.Top -eq $first.Top } "$cancel restores the scroll offset"
    }
    Invoke-FileDrop -Paths $marker -X $tx -Y $ty -Cancel -WhileDragging {
        $null = Wait-For { !(Find-Button 'group-00') -and (Find-Button 'group-20') } 'Windows file drag scrolls the destination'
    }
    $null = Wait-For { (Find-Button 'group-00').Current.BoundingRectangle.Top -eq $first.Top } 'OLE cancellation restores the scroll offset'
    [TerminalWindowInput]::PressKeys($handle, @(40,35))
    Wait-FileRow 'group-39'
    Move-SftpFile 'skip.txt' 'group-37'
    $null = Wait-For { $window.FindFirst($tree::Descendants, (Named 'skip.txt · 9 B 已完成')) } 'upload into scrolled directory'
    Invoke-FixtureCommand ('cd {0}/targets && test "$(find . -name skip.txt)" = ./group-37/skip.txt && grep -qx untouched group-37/skip.txt' -f $remote)
    Move-SftpFile 'skip.txt' 'group-37'
    Wait-SftpConflict '远端'
    Invoke-Button '上一级'
    $null = Wait-For { (Find-Button 'anchor.txt').Current.IsEnabled } 'remote parent after filtered upload'
    Write-Output 'PASS stationary edge scroll, Escape restores position, filtered folder target and remote collision'
}

function Test-SftpDrop {
    $wide = $window.Current.BoundingRectangle
    $send = [IO.Directory]::CreateDirectory((Join-Path $stage 'drop')).FullName
    $name = '拖放 样本.bin'
    $file = Join-Path $send $name
    $marker = Join-Path $send 'skip.txt'
    try {
        [IO.File]::WriteAllText($marker, 'untouched')
        [IO.File]::Copy($payload, $file)
        Set-SftpLocalDirectory $send
        Click-VisibleButton 'skip.txt'
        Wait-FileRow 'skip.txt'
        Move-SftpFile 'skip.txt' 'anchor.txt' -Cancel
        Move-SftpFile $name 'sidebar'
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named "$name · 2.0 MiB 已完成")) } 'upload to the child directory'
        Invoke-FixtureCommand "test ! -e '$remote/skip.txt' && test ! -e '$remote/sidebar/skip.txt'"

        [IO.File]::Delete($file)
        Invoke-Button '刷新本机文件'
        $null = Wait-For { !(Find-Button $name) } 'file absent from both parent directories'
        Invoke-Button 'sidebar'
        $null = Wait-For { (Find-Button $name).Current.IsEnabled } 'uploaded file in the remote subdirectory'
        $dpi = [TerminalWindowInput]::GetDpiForWindow($handle) / 96
        [TerminalWindowInput]::Resize($handle, [int](540 * $dpi), $wide.Height)
        $null = Wait-For {
            (Find-Button $name).Current.BoundingRectangle.Top -gt (Find-Button 'skip.txt').Current.BoundingRectangle.Bottom
        } 'file rows in stacked panes'

        # A collision appearing after the last listing must still prevent replacement.
        [IO.File]::WriteAllText($file, 'keep')
        Move-SftpFile $name 'skip.txt'
        Wait-SftpConflict '本机'
        if ([IO.File]::ReadAllText($file) -cne 'keep') { throw 'Drop overwrote a local file' }
        [IO.File]::Delete($file)
        Move-SftpFile $name 'skip.txt'
        $null = Wait-For { $window.FindAll($tree::Descendants, (Button-Condition $name)).Count -eq 2 } 'download into the current local directory'
        if ((Get-FileHash -LiteralPath $file).Hash -ne (Get-FileHash -LiteralPath $payload).Hash -or
            [IO.File]::ReadAllText($marker) -cne 'untouched') { throw 'Drop changed the payload or the file under the pointer' }
        Invoke-Button '上一级'
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named "远端目录 · $keyHome/$remote")) } 'remote parent restored'
        Write-Output 'PASS SFTP drag cancellation, unselected file into a folder, stacked download over a file, collision and byte equality'
        [TerminalWindowInput]::Resize($handle, $wide.Width, $wide.Height)
        $null = Wait-For { (Find-Button '上传').Current.BoundingRectangle.Top -eq (Find-Button '下载').Current.BoundingRectangle.Top } 'side-by-side lists'
        Test-SftpScrollDrop
    } finally {
        [IO.File]::Delete($file)
        [IO.File]::Delete($marker)
        [IO.Directory]::Delete($send)
    }
}
