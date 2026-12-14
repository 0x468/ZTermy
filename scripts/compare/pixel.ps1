param([string]$ProbePath)

$source = @'
using System;
using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

public sealed class TerminalPixel : IDisposable {
    readonly IntPtr window;
    struct Rect { public int left, top, right, bottom; }
    struct Point { public int x, y; }
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll", SetLastError=true)] static extern bool GetClientRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll", SetLastError=true)] static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll", SetLastError=true)] static extern bool ClientToScreen(IntPtr hwnd, ref Point point);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);
    [DllImport("user32.dll", SetLastError=true)] static extern bool SetWindowPos(IntPtr hwnd,
        IntPtr after, int x, int y, int width, int height, uint flags);

    public TerminalPixel(IntPtr window) {
        this.window = window;
        var previous = SetThreadDpiAwarenessContext((IntPtr)(-4));
        try {
            ExposeCenter();
#if DESKTOP_FRAMES
            Marshal.ThrowExceptionForHR(OpenDesktopProbe(window, out desktop));
#endif
        } finally {
            SetThreadDpiAwarenessContext(previous);
        }
    }

    Point ClientCenter() {
        Rect area;
        if (!GetClientRect(window, out area)) throw new Win32Exception();
        var center = new Point { x = area.right / 2, y = area.bottom / 2 };
        if (!ClientToScreen(window, ref center)) throw new Win32Exception();
        return center;
    }

    void ExposeCenter() {
        if (GetAncestor(WindowFromPoint(ClientCenter()), 2) == window) return;
        // A pinned window can cover the sample while our terminal still owns keyboard focus.
        var work = System.Windows.Forms.Screen.FromHandle(window).WorkingArea;
        Rect rect;
        if (!GetWindowRect(window, out rect)) throw new Win32Exception();
        foreach (int x in new[] { work.Left, work.Right - (rect.right - rect.left) }) {
            foreach (int y in new[] { work.Top, work.Bottom - (rect.bottom - rect.top) }) {
                if (!SetWindowPos(window, IntPtr.Zero, x, y, 0, 0, 0x0015)) throw new Win32Exception();
                if (GetAncestor(WindowFromPoint(ClientCenter()), 2) == window) return;
            }
        }
        throw new InvalidOperationException("The benchmark window's center is covered on this monitor.");
    }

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

    SafeWaitHandle timer;
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern SafeWaitHandle CreateWaitableTimerExW(IntPtr attributes, string name, uint flags, uint access);
    [DllImport("kernel32.dll", SetLastError=true)] static extern bool SetWaitableTimer(
        SafeWaitHandle timer, ref long due, int period, IntPtr callback, IntPtr argument, bool resume);
    [DllImport("kernel32.dll", SetLastError=true)] static extern uint WaitForSingleObject(SafeWaitHandle timer, uint timeout);

    void Wait(long due) {
        if (timer == null) {
            // High-resolution one-shot timer with TIMER_MODIFY_STATE and SYNCHRONIZE.
            timer = CreateWaitableTimerExW(IntPtr.Zero, null, 2, 0x00100002);
            if (timer.IsInvalid) throw new Win32Exception();
        }
        if (!SetWaitableTimer(timer, ref due, 0, IntPtr.Zero, IntPtr.Zero, false) ||
            WaitForSingleObject(timer, 0xffffffff) != 0) throw new Win32Exception();
    }

    public void WaitUntil(long target) {
        long remaining = target - Stopwatch.GetTimestamp();
        if (remaining > 0) Wait(-Math.Max(1, remaining * 10000000 / Stopwatch.Frequency));
    }

    public void Dispose() {
        if (timer != null) timer.Dispose();
#if DESKTOP_FRAMES
        CloseDesktopProbe(desktop);
        desktop = IntPtr.Zero;
#endif
    }

#if DESKTOP_FRAMES
    const string Probe = @"__PROBE_PATH__";
    IntPtr desktop;
    public long LastHit { get; private set; }
    [DllImport(Probe)] static extern int OpenDesktopProbe(IntPtr window, out IntPtr desktop);
    [DllImport(Probe)] static extern void CloseDesktopProbe(IntPtr desktop);
    [DllImport(Probe)] static extern int SampleDesktopFrame(
        IntPtr desktop, Point center, long start, out uint color, out long time, out uint updates, out long acquired);

    public double[] WaitFor(uint color, long start) {
        var previous = SetThreadDpiAwarenessContext((IntPtr)(-4));
        try {
            var center = ClientCenter();
            long lastMiss = start;
            long deadline = Stopwatch.GetTimestamp() + 8 * Stopwatch.Frequency;
            int stale = 0;
            do {
                long stamp, acquired;
                uint actual, updates;
                int status = SampleDesktopFrame(desktop, center, start, out actual, out stamp, out updates, out acquired);
                long returned = Stopwatch.GetTimestamp();
                Marshal.ThrowExceptionForHR(status);
                if (GetForegroundWindow() != window) throw new InvalidOperationException("Test window lost foreground focus.");
                if (status != 0) {
                    if (stamp != 0) stale++;
                    continue;
                }
                if (actual == color) {
                    LastHit = stamp;
                    double ms = 1000.0 / Stopwatch.Frequency;
                    return new double[] {
                        (lastMiss - start) * ms, (stamp - start) * ms, (returned - stamp) * ms,
                        updates, (acquired - stamp) * ms, (returned - acquired) * ms, stale
                    };
                }
                lastMiss = Math.Max(lastMiss, stamp);
            } while (Stopwatch.GetTimestamp() < deadline);
            throw new TimeoutException(String.Format("Expected COLORREF {0:X6} at client center.", color));
        } finally {
            SetThreadDpiAwarenessContext(previous);
        }
    }
#else
    [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr window);
    [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr window, IntPtr dc);
    [DllImport("gdi32.dll")] static extern uint GetPixel(IntPtr dc, int x, int y);

    public double[] WaitFor(uint color, long start) {
        var previous = SetThreadDpiAwarenessContext((IntPtr)(-4));
        IntPtr dc = GetDC(IntPtr.Zero);
        try {
            var center = ClientCenter();
            long lastMiss = start;
            long deadline = Stopwatch.GetTimestamp() + 8 * Stopwatch.Frequency;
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
                Wait(-10000); // relative 1 ms in 100 ns units
            } while (Stopwatch.GetTimestamp() < deadline);
            throw new TimeoutException(String.Format("Expected COLORREF {0:X6} at client center, measured {1:X6}.", color, actual));
        } finally {
            ReleaseDC(IntPtr.Zero, dc);
            SetThreadDpiAwarenessContext(previous);
        }
    }
#endif
}
'@
if ($ProbePath) {
    $library = (Resolve-Path -LiteralPath $ProbePath).ProviderPath
    $source = "#define DESKTOP_FRAMES`n" + $source.Replace('__PROBE_PATH__', $library)
}
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing -TypeDefinition $source
