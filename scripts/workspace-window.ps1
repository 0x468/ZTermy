#Requires -Version 5.1
Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;

public static class WorkspaceWindows {
    [StructLayout(LayoutKind.Sequential)]
    struct Point { public int x, y; }
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out int pid);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point p);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);
    [DllImport("user32.dll", SetLastError=true)] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll", SetLastError=true)] static extern bool SetWindowPos(
        IntPtr hwnd, IntPtr after, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll", SetLastError=true)] static extern bool PostMessageW(
        IntPtr hwnd, uint message, IntPtr key, IntPtr data);

    public static bool Owned(IntPtr hwnd, int pid) {
        int owner;
        return GetWindowThreadProcessId(hwnd, out owner) != 0 && owner == pid;
    }

    public static void Place(IntPtr hwnd, int pid, int x, int y, int width, int height) {
        if (!Owned(hwnd, pid)) throw new InvalidOperationException("Not a test window");
        if (!SetWindowPos(hwnd, IntPtr.Zero, x, y, width, height, 0x14)) throw new Win32Exception();
    }

    // A captured drag can leave its source. Check the window under the pointer at the destination.
    public static void Move(int x, int y, IntPtr target) {
        if (target != IntPtr.Zero && GetAncestor(WindowFromPoint(new Point { x=x, y=y }), 2) != target)
            throw new InvalidOperationException("The other test window is not under the pointer target");
        if (!SetCursorPos(x, y)) throw new Win32Exception();
    }

    public static void Close(IntPtr hwnd, int pid) {
        if (!Owned(hwnd, pid)) throw new InvalidOperationException("Not a test window");
        if (!PostMessageW(hwnd, 0x10, IntPtr.Zero, IntPtr.Zero)) throw new Win32Exception();
    }
}
'@

function Wait-Workspace([IntPtr]$Except) {
    $script:handle = Wait-For {
        $candidate = [TerminalWindowInput]::GetForegroundWindow()
        if ($candidate -ne $Except -and [WorkspaceWindows]::Owned($candidate, $process.Id)) {
            $root = $element::FromHandle($candidate)
            if ($root.FindFirst($tree::Descendants, (Button-Condition '会话菜单'))) { $candidate }
        }
    } 'new native workspace in the same process'
    $script:window = $element::FromHandle($handle)
}

function Close-OriginalWorkspace([IntPtr]$Original) {
    [WorkspaceWindows]::Close($Original, $process.Id)
    $null = Wait-For { ![WorkspaceWindows]::Owned($Original, $process.Id) } 'original window closed'
}
