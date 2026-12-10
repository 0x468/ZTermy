Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;

public static class TerminalWindowInput {
    [DllImport("user32.dll", SetLastError=true)]
    static extern bool PostMessageW(IntPtr hwnd, uint message, IntPtr key, IntPtr data);
    [DllImport("user32.dll", SetLastError=true)]
    static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int w, int h, uint flags);
    [DllImport("user32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern IntPtr SendMessageTimeoutW(IntPtr hwnd, uint message, IntPtr key, string text,
        uint flags, uint timeout, out IntPtr result);

    static void Post(IntPtr hwnd, uint message, int key, int data) {
        if (!PostMessageW(hwnd, message, (IntPtr)key, (IntPtr)data))
            throw new Win32Exception();
    }
    public static void Text(IntPtr hwnd, string text) {
        foreach (char unit in text) Post(hwnd, 0x0102, unit, 1);
    }
    public static void Enter(IntPtr hwnd) {
        Key(hwnd, 13, 0x1C);
    }
    public static void SelectFile(IntPtr filename, IntPtr button, string path) {
        IntPtr accepted;
        if (SendMessageTimeoutW(filename, 0x000C, IntPtr.Zero, path, 2, 3000, out accepted) == IntPtr.Zero ||
            accepted == IntPtr.Zero) throw new Win32Exception();
        Post(button, 0x00F5, 0, 0);
    }
    public static void Key(IntPtr hwnd, int key, int scan) {
        int data = (scan << 16) | 1;
        Post(hwnd, 0x0100, key, data);
        Post(hwnd, 0x0101, key, data | unchecked((int)0xC0000000));
    }
    public static void Resize(IntPtr hwnd, int width, int height) {
        if (!SetWindowPos(hwnd, IntPtr.Zero, 0, 0, width, height, 0x0016))
            throw new Win32Exception();
    }
}
'@

function Read-Terminal {
    $document = $window.FindFirst($tree::Descendants, (Named '终端'))
    if ($document) {
        $document.GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty)
    }
}

function Wait-Text([string]$Pattern, [int]$Seconds = 12) {
    Wait-For {
        $screen = Read-Terminal
        if ($screen) {
            $match = [regex]::Match($screen, $Pattern)
            if ($match.Success) { $match }
        }
    } "terminal output matching $Pattern" $Seconds
}

function Send-Line([string]$Text) {
    [TerminalWindowInput]::Text($handle, $Text)
    [TerminalWindowInput]::Enter($handle)
}
