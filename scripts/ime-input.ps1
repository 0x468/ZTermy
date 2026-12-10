Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Runtime.InteropServices;

public static class ImeKeyboard {
    [StructLayout(LayoutKind.Sequential)]
    struct KeyboardData { public ushort key, scan; public uint flags, time; public UIntPtr extra; }
    [StructLayout(LayoutKind.Sequential)]
    struct MouseData { public int x, y; public uint data, flags, time; public UIntPtr extra; }
    [StructLayout(LayoutKind.Explicit)]
    struct Payload {
        [FieldOffset(0)] public KeyboardData keyboard;
        [FieldOffset(0)] public MouseData mouse;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct Input { public uint type; public Payload payload; }

    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out int process);
    [DllImport("user32.dll")] static extern IntPtr GetKeyboardLayout(uint thread);
    [DllImport("user32.dll")] static extern int GetKeyboardLayoutList(int length, [Out] IntPtr[] layouts);
    [DllImport("user32.dll", SetLastError=true)] static extern bool PostMessageW(IntPtr hwnd, uint message, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern uint MapVirtualKeyExW(uint key, uint mode, IntPtr layout);
    [DllImport("user32.dll", SetLastError=true)] static extern uint SendInput(uint length, Input[] inputs, int size);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string cls, string title);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);

    public static IntPtr Layout(IntPtr hwnd) {
        int owner;
        return GetKeyboardLayout(GetWindowThreadProcessId(hwnd, out owner));
    }
    public static IntPtr ChineseLayout() {
        var layouts = new IntPtr[GetKeyboardLayoutList(0, null)];
        int count = GetKeyboardLayoutList(layouts.Length, layouts);
        for (int i = 0; i < count; i++)
            if ((layouts[i].ToInt64() & 0xffff) == 0x0804) return layouts[i];
        throw new InvalidOperationException("This check needs the installed Simplified Chinese Pinyin input profile.");
    }
    public static void RequestLayout(IntPtr hwnd, IntPtr layout) {
        if (!PostMessageW(hwnd, 0x0050, IntPtr.Zero, layout)) throw new Win32Exception();
    }
    public static void Keys(IntPtr hwnd, int[] keys) {
        if (GetForegroundWindow() != hwnd) throw new InvalidOperationException("Test window lost foreground focus.");
        var inputs = new Input[keys.Length * 2];
        var layout = Layout(hwnd);
        for (int i = 0; i < inputs.Length; i++) {
            inputs[i].type = 1;
            inputs[i].payload.keyboard.scan = (ushort)MapVirtualKeyExW((uint)keys[i / 2], 0, layout);
            inputs[i].payload.keyboard.flags = (uint)(8 | ((i % 2) * 2)); // scan code; release on odd indices
        }
        if (SendInput((uint)inputs.Length, inputs, Marshal.SizeOf(typeof(Input))) != inputs.Length)
            throw new Win32Exception();
    }
    public static void ScrollUp(IntPtr hwnd, int screenX, int screenY) {
        IntPtr point = (IntPtr)((screenX & 0xffff) | (screenY << 16));
        if (!PostMessageW(hwnd, 0x020A, (IntPtr)(8 * 120 << 16), point)) throw new Win32Exception();
    }
    public static IEnumerable<IntPtr> CandidateHosts(int owner) {
        IntPtr frame = IntPtr.Zero;
        while ((frame = FindWindowExW(IntPtr.Zero, frame, "ApplicationFrameWindow", null)) != IntPtr.Zero) {
            IntPtr core = FindWindowExW(frame, IntPtr.Zero, "Windows.UI.Core.CoreWindow", null);
            if (core == IntPtr.Zero || !IsWindowVisible(core)) continue;
            int process;
            GetWindowThreadProcessId(core, out process);
            if (process == owner) yield return core;
        }
    }
}
'@

function Get-CandidatePanel {
    $inputHost = Get-Process -Name TextInputHost -ErrorAction SilentlyContinue | Where-Object SessionId -eq $process.SessionId | Select-Object -First 1
    if (-not $inputHost) { return }
    $id = [System.Windows.Automation.PropertyCondition]::new($element::AutomationIdProperty, 'TEMPLATE_PART_CandidatePanel')
    foreach ($hostWindow in [ImeKeyboard]::CandidateHosts($inputHost.Id)) {
        try {
            $root = $element::FromHandle($hostWindow)
            $panel = $root.FindFirst($tree::Descendants, $id)
            if ($panel -and -not $panel.Current.IsOffscreen) { return $panel }
        } catch [System.Windows.Automation.ElementNotAvailableException] {
            # TextInputHost destroys the candidate surface when composition ends.
        }
    }
}
