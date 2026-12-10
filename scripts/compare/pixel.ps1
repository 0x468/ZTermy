Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

public sealed class TerminalPixel : IDisposable {
    readonly IntPtr window;
    readonly SafeWaitHandle timer;
    struct Rect { public int left, top, right, bottom; }
    struct Point { public int x, y; }
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern SafeWaitHandle CreateWaitableTimerExW(IntPtr attributes, string name, uint flags, uint access);
    [DllImport("kernel32.dll", SetLastError=true)] static extern bool SetWaitableTimer(
        SafeWaitHandle timer, ref long due, int period, IntPtr callback, IntPtr argument, bool resume);
    [DllImport("kernel32.dll", SetLastError=true)] static extern uint WaitForSingleObject(SafeWaitHandle timer, uint timeout);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll", SetLastError=true)] static extern bool GetClientRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll", SetLastError=true)] static extern bool ClientToScreen(IntPtr hwnd, ref Point point);
    [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr window);
    [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr window, IntPtr dc);
    [DllImport("gdi32.dll")] static extern uint GetPixel(IntPtr dc, int x, int y);

    public TerminalPixel(IntPtr window) {
        this.window = window;
        // High-resolution one-shot timer, with TIMER_MODIFY_STATE and SYNCHRONIZE.
        timer = CreateWaitableTimerExW(IntPtr.Zero, null, 2, 0x00100002);
        if (timer.IsInvalid) throw new Win32Exception();
    }

    public void Dispose() { timer.Dispose(); }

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

    public double[] WaitFor(uint color, long start) {
        var previous = SetThreadDpiAwarenessContext((IntPtr)(-4));
        IntPtr dc = GetDC(IntPtr.Zero);
        try {
            Rect area;
            if (!GetClientRect(window, out area)) throw new Win32Exception();
            var center = new Point { x = area.right / 2, y = area.bottom / 2 };
            if (!ClientToScreen(window, ref center)) throw new Win32Exception();
            long lastMiss = start;
            long deadline = start + 8 * Stopwatch.Frequency;
            uint actual;
            do {
                if (GetForegroundWindow() != window) throw new InvalidOperationException("Test window lost foreground focus.");
                long before = Stopwatch.GetTimestamp();
                actual = GetPixel(dc, center.x, center.y);
                if (actual == color) {
                    long hit = Stopwatch.GetTimestamp();
                    double ms = 1000.0 / Stopwatch.Frequency;
                    return new double[] { (lastMiss - start) * ms, (hit - start) * ms };
                }
                if (actual == 0xffffffff) throw new InvalidOperationException("Could not read desktop pixel.");
                lastMiss = before;
                long due = -10000; // relative 1 ms in 100 ns units
                if (!SetWaitableTimer(timer, ref due, 0, IntPtr.Zero, IntPtr.Zero, false) ||
                    WaitForSingleObject(timer, 0xffffffff) != 0) throw new Win32Exception();
            } while (Stopwatch.GetTimestamp() < deadline);
            throw new TimeoutException(String.Format("Expected COLORREF {0:X6} at client center, measured {1:X6}.", color, actual));
        } finally {
            ReleaseDC(IntPtr.Zero, dc);
            SetThreadDpiAwarenessContext(previous);
        }
    }
}
'@
