Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Threading;

public static class TerminalPixel {
    struct Rect { public int left, top, right, bottom; }
    struct Point { public int x, y; }
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll", SetLastError=true)] static extern bool GetClientRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll", SetLastError=true)] static extern bool ClientToScreen(IntPtr hwnd, ref Point point);
    [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr window);
    [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr window, IntPtr dc);
    [DllImport("gdi32.dll")] static extern uint GetPixel(IntPtr dc, int x, int y);

    public static string ClientSize(IntPtr window) {
        var previous = SetThreadDpiAwarenessContext((IntPtr)(-4));
        try {
            Rect area;
            if (!GetClientRect(window, out area)) throw new Win32Exception();
            return String.Format("{0}x{1}", area.right, area.bottom);
        } finally {
            SetThreadDpiAwarenessContext(previous);
        }
    }

    public static void WaitFor(IntPtr window, uint color) {
        var previous = SetThreadDpiAwarenessContext((IntPtr)(-4));
        IntPtr dc = GetDC(IntPtr.Zero);
        try {
            Rect area;
            if (!GetClientRect(window, out area)) throw new Win32Exception();
            var center = new Point { x = area.right / 2, y = area.bottom / 2 };
            if (!ClientToScreen(window, ref center)) throw new Win32Exception();
            var clock = Stopwatch.StartNew();
            uint actual;
            do {
                if (GetForegroundWindow() != window) throw new InvalidOperationException("Test window lost foreground focus.");
                actual = GetPixel(dc, center.x, center.y);
                if (actual == color) return;
                Thread.Sleep(1);
            } while (clock.ElapsedMilliseconds < 8000);
            throw new TimeoutException(String.Format("Expected COLORREF {0:X6} at client center, measured {1:X6}.", color, actual));
        } finally {
            ReleaseDC(IntPtr.Zero, dc);
            SetThreadDpiAwarenessContext(previous);
        }
    }
}
'@
