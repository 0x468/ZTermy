#Requires -Version 5.1
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing -TypeDefinition @'
using System;
using System.Collections;
using System.Collections.Generic;
using System.Drawing;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;
using Com = System.Runtime.InteropServices.ComTypes;

// Use OLE directly so that each stream is requested by its own FORMATETC.lindex.
[ComVisible(true), Guid("00000122-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IExportDropTarget {
    [PreserveSig] int DragEnter(Com.IDataObject data, int keys, Point at, ref int effect);
    [PreserveSig] int DragOver(int keys, Point at, ref int effect);
    [PreserveSig] int DragLeave();
    [PreserveSig] int Drop(Com.IDataObject data, int keys, Point at, ref int effect);
}

[ComVisible(true), ClassInterface(ClassInterfaceType.None)]
public sealed class SftpExportTarget : IExportDropTarget {
    [DllImport("ole32.dll")] static extern int RegisterDragDrop(IntPtr hwnd, IExportDropTarget target);
    [DllImport("ole32.dll")] static extern int RevokeDragDrop(IntPtr hwnd);
    [DllImport("ole32.dll")] static extern void ReleaseStgMedium(ref Com.STGMEDIUM medium);
    [DllImport("kernel32.dll")] static extern IntPtr GlobalLock(IntPtr memory);
    [DllImport("kernel32.dll")] static extern bool GlobalUnlock(IntPtr memory);
    [DllImport("kernel32.dll")] static extern UIntPtr GlobalSize(IntPtr memory);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd, out Rect bounds);
    [StructLayout(LayoutKind.Sequential)]
    struct Rect { public int Left, Top, Right, Bottom; }

    sealed class TargetWindow : Form {
        protected override bool ShowWithoutActivation { get { return true; } }
        protected override CreateParams CreateParams {
            get {
                var flags = base.CreateParams;
                flags.ExStyle |= 0x08000000; // WS_EX_NOACTIVATE
                return flags;
            }
        }
    }

    // A null value denotes a directory. An empty byte array still requires a file stream.
    readonly Dictionary<string, byte[]> expected = new Dictionary<string, byte[]>(StringComparer.Ordinal);
    readonly ManualResetEventSlim ready = new ManualResetEventSlim();
    readonly ManualResetEventSlim entered = new ManualResetEventSlim();
    readonly ManualResetEventSlim finished = new ManualResetEventSlim();
    Form window;
    Exception error;
    bool dropped;
    bool rejectGroup;
    IDisposable disconnect;

    static Com.FORMATETC Format(string name, Com.TYMED storage, int index) {
        return new Com.FORMATETC {
            cfFormat = (short)DataFormats.GetFormat(name).Id,
            dwAspect = Com.DVASPECT.DVASPECT_CONTENT, tymed = storage, lindex = index
        };
    }

    public int DragEnter(Com.IDataObject data, int keys, Point at, ref int effect) {
        var names = Format("FileGroupDescriptorW", Com.TYMED.TYMED_HGLOBAL, -1);
        var contents = Format("FileContents", Com.TYMED.TYMED_ISTREAM, -1);
        if ((effect & 1) == 0 || data.QueryGetData(ref names) != 0 || data.QueryGetData(ref contents) != 0)
            error = new InvalidDataException("Expected copyable Unicode virtual files with IStream contents.");
        // Explorer asks for descriptors on hover. Slow remote listings must wait for Drop.
        try {
            Com.STGMEDIUM preview;
            data.GetData(ref names, out preview);
            ReleaseStgMedium(ref preview);
            error = new InvalidDataException("File group was loaded during DragEnter.");
        } catch (COMException ex) {
            if (ex.ErrorCode != unchecked((int)0x80040064)) error = ex; // DV_E_FORMATETC
        }
        effect = error == null ? 1 : 0;
        entered.Set();
        return 0;
    }
    public int DragOver(int keys, Point at, ref int effect) {
        effect &= error == null ? 1 : 0;
        return 0;
    }
    public int DragLeave() { finished.Set(); return 0; }
    public int Drop(Com.IDataObject data, int keys, Point at, ref int effect) {
        dropped = true;
        try {
            string[] names = null;
            try { names = Descriptors(data); }
            catch (COMException ex) {
                if (!rejectGroup || ex.ErrorCode != unchecked((int)0x80004005)) throw;
            }
            if (rejectGroup && names != null) throw new InvalidDataException("Received a rejected file group.");
            if (names != null)
                for (int i = 0; i < names.Length; i++) CompareStream(data, i, expected[names[i]]);
        } catch (Exception ex) { error = ex; }
        effect = error == null ? 1 : 0;
        finished.Set();
        return 0;
    }

    string[] Descriptors(Com.IDataObject data) {
        var format = Format("FileGroupDescriptorW", Com.TYMED.TYMED_HGLOBAL, -1);
        Com.STGMEDIUM medium;
        data.GetData(ref format, out medium);
        try {
            // FILEGROUPDESCRIPTORW holds a 32-bit count and FILEDESCRIPTORW records.
            const int record = 592;
            IntPtr memory = medium.unionmember;
            if (medium.tymed != format.tymed || GlobalSize(memory).ToUInt64() < (ulong)(4 + expected.Count * record))
                throw new InvalidDataException("Incomplete file group descriptor.");
            IntPtr group = GlobalLock(memory);
            if (group == IntPtr.Zero) throw new InvalidDataException("Cannot lock file group descriptor.");
            try {
                int count = Marshal.ReadInt32(group);
                if (count != expected.Count) throw new InvalidDataException("Unexpected file count " + count);
                var names = new string[count];
                var seen = new HashSet<string>(StringComparer.Ordinal);
                for (int i = 0; i < count; i++) {
                    IntPtr entry = IntPtr.Add(group, 4 + i * record);
                    string name = Marshal.PtrToStringUni(IntPtr.Add(entry, 72), 260).Split('\0')[0];
                    if (!seen.Add(name) || !expected.ContainsKey(name))
                        throw new InvalidDataException("Unexpected virtual file at index " + i + ": " + name);
                    string parent = Path.GetDirectoryName(name);
                    if (parent.Length > 0 && !seen.Contains(parent))
                        throw new InvalidDataException("Missing parent descriptor before " + name);
                    int flags = Marshal.ReadInt32(entry);
                    bool directory = (flags & 4) != 0 && (Marshal.ReadInt32(entry, 36) & (int)FileAttributes.Directory) != 0;
                    if (directory != (expected[name] == null))
                        throw new InvalidDataException("Wrong directory attributes for " + name);
                    if (!directory && (flags & 0x40) != 0 &&
                        (Marshal.ReadInt32(entry, 64) != 0 || Marshal.ReadInt32(entry, 68) != expected[name].Length))
                        throw new InvalidDataException("Wrong advertised length for " + name);
                    names[i] = name;
                }
                return names;
            } finally { GlobalUnlock(memory); }
        } finally { ReleaseStgMedium(ref medium); }
    }

    void CompareStream(Com.IDataObject data, int index, byte[] expected) {
        var format = Format("FileContents", Com.TYMED.TYMED_ISTREAM, index);
        Com.STGMEDIUM medium;
        try { data.GetData(ref format, out medium); }
        catch (COMException ex) {
            if (expected == null && ex.ErrorCode == unchecked((int)0x80040068)) return; // DV_E_LINDEX
            throw;
        }
        try {
            if (expected == null) throw new InvalidDataException("Directory returned contents at index " + index);
            if (medium.tymed != format.tymed) throw new InvalidDataException("FileContents did not return IStream.");
            var stream = (Com.IStream)Marshal.GetObjectForIUnknown(medium.unionmember);
            IntPtr read = Marshal.AllocCoTaskMem(sizeof(int));
            try {
                var buffer = new byte[65536];
                int offset = 0;
                while (true) {
                    try { stream.Read(buffer, buffer.Length, read); }
                    catch (COMException ex) {
                        // A broken SFTP link must propagate to IStream::Read, never a successful EOF.
                        if (disconnect != null && offset > 0 && offset < expected.Length &&
                            (ex.ErrorCode == unchecked((int)0x8003001e) || ex.ErrorCode == unchecked((int)0x80004004))) return;
                        throw;
                    }
                    int size = Marshal.ReadInt32(read);
                    if (size == 0) break;
                    if (size > expected.Length - offset) throw new InvalidDataException("Unexpected trailing bytes.");
                    for (int i = 0; i < size; i++)
                        if (buffer[i] != expected[offset++]) throw new InvalidDataException("Wrong bytes at index " + index);
                    if (disconnect != null && offset == size) disconnect.Dispose();
                }
                if (disconnect != null) throw new InvalidDataException("Interrupted export returned a successful EOF.");
                if (offset != expected.Length) throw new EndOfStreamException("Incomplete export at index " + index);
            } finally {
                Marshal.FreeCoTaskMem(read);
                Marshal.ReleaseComObject(stream);
            }
        } finally { ReleaseStgMedium(ref medium); }
    }

    static Point Outside(IntPtr source, Point origin) {
        Rect rect;
        if (!GetWindowRect(source, out rect)) throw new InvalidOperationException("Cannot locate source window.");
        Rectangle screen = Screen.FromHandle(source).WorkingArea;
        int x = Math.Max(screen.Left + 70, Math.Min(origin.X, screen.Right - 70));
        int y = Math.Max(screen.Top + 45, Math.Min(origin.Y, screen.Bottom - 45));
        if (screen.Right - rect.Right >= 140) return new Point(rect.Right + 70, y);
        if (rect.Left - screen.Left >= 140) return new Point(rect.Left - 70, y);
        if (screen.Bottom - rect.Bottom >= 90) return new Point(x, rect.Bottom + 45);
        if (rect.Top - screen.Top >= 90) return new Point(x, rect.Top - 45);
        throw new InvalidOperationException("No room beside the application for an external drop target.");
    }

    void Receive(Point at) {
        try {
            Application.OleRequired();
            using (window = new TargetWindow {
                FormBorderStyle = FormBorderStyle.None, ShowInTaskbar = false, TopMost = true,
                StartPosition = FormStartPosition.Manual, Size = new Size(120, 70),
                Location = new Point(at.X - 60, at.Y - 35)
            }) {
                Marshal.ThrowExceptionForHR(RegisterDragDrop(window.Handle, this));
                window.Shown += delegate { ready.Set(); };
                window.FormClosing += delegate { RevokeDragDrop(window.Handle); };
                Application.Run(window);
            }
        } catch (Exception ex) { error = ex; ready.Set(); }
    }

    public void Run(IntPtr source, int x, int y, IDictionary files, Action<bool> button, Action cancel, IDisposable link, bool reject) {
        disconnect = link;
        rejectGroup = reject;
        foreach (DictionaryEntry file in files) expected.Add((string)file.Key, (byte[])file.Value);
        Point at = Outside(source, new Point(x, y));
        var thread = new Thread(() => Receive(at));
        thread.IsBackground = true;
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        try {
            if (!ready.Wait(3000)) throw new TimeoutException("No OLE receiver window.");
            if (error != null) throw error;
            if (WindowFromPoint(at) != window.Handle) throw new InvalidOperationException("Drop target obscured.");
            button(true);
            try {
                Cursor.Position = new Point(x + Math.Sign(at.X - x) * 10, y + Math.Sign(at.Y - y) * 10);
                Thread.Sleep(45);
                // A second move lets a newly created native drag loop see the target.
                for (int i = 0; i < 50 && !entered.IsSet; i++) {
                    Cursor.Position = new Point(at.X + (i % 2), at.Y);
                    entered.Wait(40);
                }
                if (!entered.IsSet) throw new TimeoutException("OLE did not enter the external target.");
                if (error != null) throw error;
                if (cancel != null) {
                    cancel();
                    if (!finished.Wait(2000)) throw new TimeoutException("DragLeave missing after cancellation.");
                }
            } finally { button(false); }
            if (!finished.Wait(30000)) throw new TimeoutException("No OLE transfer result.");
            if (error != null) throw error;
            if (dropped != (cancel == null)) throw new InvalidOperationException("Unexpected OLE drop or cancellation.");
        } finally {
            if (window != null && window.IsHandleCreated) window.BeginInvoke(new Action(window.Close));
            if (!thread.Join(3000)) throw new TimeoutException("OLE receiver did not close.");
            ready.Dispose();
            entered.Dispose();
            finished.Dispose();
        }
    }
}
'@

function Invoke-SftpExport(
    [string]$Row, [hashtable]$Expected = @{}, [ValidateSet('Escape', 'Right')][string]$Cancel,
    [IDisposable]$Disconnect, [switch]$Reject, [scriptblock]$AfterDrop
) {
    $box = (Wait-For {
        $window.FindAll($tree::Descendants, (Button-Condition $Row)) |
            Where-Object { $_.Current.IsEnabled } |
            Sort-Object { $_.Current.BoundingRectangle.Left } | Select-Object -Last 1
    } "export source $Row").Current.BoundingRectangle
    $x = [int]($box.Left + $box.Width / 2)
    $y = [int]($box.Top + $box.Height / 2)
    $cancelDrag = switch ($Cancel) {
        'Escape' { [Action]{ [TerminalWindowInput]::PressKeys($handle, 27) } }
        'Right' { [Action]{ [TerminalWindowInput]::RightClick() } }
    }
    [SftpExportTarget]::new().Run($handle, $x, $y, $Expected, {
        param($down)
        if ($down) { [TerminalWindowInput]::MovePointer($handle, $x, $y) }
        [TerminalWindowInput]::LeftButton($down)
        if (!$down -and $AfterDrop) { & $AfterDrop }
    }, $cancelDrag, $Disconnect, $Reject.IsPresent)
}
