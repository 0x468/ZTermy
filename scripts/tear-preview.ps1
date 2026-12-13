#Requires -Version 5.1
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Drawing;
using System.Runtime.InteropServices;

public static class TearPreview {
    [StructLayout(LayoutKind.Sequential)]
    struct Rect { public int left, top, right, bottom; }
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string name, string title);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern int GetWindowLongW(IntPtr hwnd, int index);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point p);
    [DllImport("user32.dll", SetLastError=true)] static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll", SetLastError=true)] static extern bool GetClientRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll", SetLastError=true)] static extern bool ClientToScreen(IntPtr hwnd, ref Point p);

    public static Rectangle Client(IntPtr hwnd) {
        Rect r;
        var p = new Point();
        if (!GetClientRect(hwnd, out r) || !ClientToScreen(hwnd, ref p)) throw new Win32Exception();
        return new Rectangle(p.X, p.Y, r.right, r.bottom);
    }

    public static Rectangle? Find(IntPtr source) {
        var client = Client(source);
        var hwnd = IntPtr.Zero;
        while ((hwnd = FindWindowEx(IntPtr.Zero, hwnd, "GpuiFast::Popup", null)) != IntPtr.Zero) {
            if (GetAncestor(hwnd, 3) != source || !IsWindowVisible(hwnd)) continue;
            Rect r;
            if (!GetWindowRect(hwnd, out r)) throw new Win32Exception();
            var bounds = Rectangle.FromLTRB(r.left, r.top, r.right, r.bottom);
            // Exclude tooltips and the small tab label.
            if (bounds.Width >= client.Width / 2 && bounds.Height >= client.Height / 2) {
                const int noActivate = 0x8000000, layered = 0x80000, toolWindow = 0x80, transparent = 0x20;
                const int required = noActivate | layered | toolWindow | transparent;
                if ((GetWindowLongW(hwnd, -20) & required) != required)
                    throw new InvalidOperationException("Preview can take focus or block input");
                return bounds;
            }
        }
        return null;
    }

    public static bool Intercepts(IntPtr source, int x, int y) {
        return GetAncestor(WindowFromPoint(new Point(x,y)), 3) == source;
    }
}
'@

function Wait-TearPreview([int]$X, [int]$Y) {
    $bounds = Wait-For {
        $frame = [TearPreview]::Find($handle)
        if ($frame -and $frame.Contains($X, $Y)) { $frame }
    } 'desktop preview at the pointer' 3
    if ([TerminalWindowInput]::GetForegroundWindow() -ne $handle -or
        [TearPreview]::Intercepts($handle, $X, $Y)) {
        throw "Preview stole focus or blocked the drop at ($X, $Y) in $bounds"
    }
    $bounds
}

function Wait-TearPreviewHidden {
    $null = Wait-For { ![TearPreview]::Find($handle) } 'desktop preview hidden' 3
}

function Assert-TearPlacement([Drawing.Rectangle]$Preview) {
    $scale = [TerminalWindowInput]::GetDpiForWindow($handle) / 96
    $client = [TearPreview]::Client($handle)
    foreach ($edge in 'Left', 'Top', 'Right', 'Bottom') {
        if ([Math]::Abs($Preview.$edge - $client.$edge) -gt 3 * $scale) {
            throw "Detached client $client missed $edge edge of preview $Preview"
        }
    }
}
