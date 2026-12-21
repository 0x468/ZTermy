Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;

public static class TerminalWindowInput {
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
    [StructLayout(LayoutKind.Sequential)]
    struct Position { public int x, y; }
    [StructLayout(LayoutKind.Sequential)]
    struct Rect { public int left, top, right, bottom; }
    [DllImport("user32.dll", SetLastError=true)] static extern bool GetClientRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll", SetLastError=true)] static extern bool ScreenToClient(IntPtr hwnd, ref Position point);
    [DllImport("user32.dll", SetLastError=true)] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Position point);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out int process);
    [DllImport("user32.dll")] static extern IntPtr GetKeyboardLayout(uint thread);
    [DllImport("user32.dll")] static extern uint MapVirtualKeyExW(uint key, uint mode, IntPtr layout);
    [DllImport("user32.dll", SetLastError=true)] static extern uint SendInput(uint length, Input[] inputs, int size);
    [DllImport("user32.dll", SetLastError=true)]
    static extern bool PostMessageW(IntPtr hwnd, uint message, IntPtr key, IntPtr data);
    [DllImport("user32.dll", SetLastError=true)]
    static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int w, int h, uint flags);
    [DllImport("user32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern IntPtr SendMessageTimeoutW(IntPtr hwnd, uint message, IntPtr key, System.Text.StringBuilder text,
        uint flags, uint timeout, out IntPtr result);

    static void Post(IntPtr hwnd, uint message, int key, int data) {
        if (!PostMessageW(hwnd, message, (IntPtr)key, (IntPtr)data))
            throw new Win32Exception();
    }
    public static IntPtr Layout(IntPtr hwnd) {
        int owner;
        return GetKeyboardLayout(GetWindowThreadProcessId(hwnd, out owner));
    }
    public static void PressKeys(IntPtr hwnd, int[] keys) {
        SendKeys(hwnd, keys, false);
    }
    public static void Chord(IntPtr hwnd, int[] keys) {
        SendKeys(hwnd, keys, true);
    }
    static void SendKeys(IntPtr hwnd, int[] keys, bool chord) {
        var inputs = new Input[keys.Length * 2];
        var layout = Layout(hwnd);
        const uint mapVkToScanExtended = 4, scanCode = 8, extendedKey = 1, keyUp = 2;
        for (int i = 0; i < keys.Length; i++) {
            uint key = (uint)keys[i];
            uint scan = MapVirtualKeyExW(key, mapVkToScanExtended, layout);
            uint flags = scanCode;
            // Some layouts return the shared keypad scan code even for a navigation-cluster key.
            bool navigation = (key >= (uint)ConsoleKey.PageUp && key <= (uint)ConsoleKey.DownArrow)
                || key == (uint)ConsoleKey.Insert || key == (uint)ConsoleKey.Delete;
            if (navigation || (scan >> 8) == 0xE0) flags |= extendedKey;
            var press = new Input();
            press.type = 1;
            press.payload.keyboard.scan = (ushort)(scan & 0xff);
            press.payload.keyboard.flags = flags;
            inputs[chord ? i : 2 * i] = press;
            press.payload.keyboard.flags |= keyUp;
            inputs[chord ? inputs.Length - 1 - i : 2 * i + 1] = press;
        }
        SendKeyboard(hwnd, inputs);
    }
    // Keep edits and Enter behind the preceding shortcut's key-up events.
    // Posted WM_CHAR / WM_KEYDOWN messages can overtake them.
    public static void TypeAndConfirm(IntPtr hwnd, string text) {
        const uint unicode = 4, keyUp = 2;
        var inputs = new Input[2 * (text.Length + 1)];
        for (int i = 0; i <= text.Length; i++) {
            var press = new Input();
            press.type = 1;
            if (i == text.Length) {
                press.payload.keyboard.key = (ushort)ConsoleKey.Enter;
            } else {
                press.payload.keyboard.scan = text[i];
                press.payload.keyboard.flags = unicode;
            }
            inputs[2 * i] = press;
            press.payload.keyboard.flags |= keyUp;
            inputs[2 * i + 1] = press;
        }
        SendKeyboard(hwnd, inputs);
    }
    static void SendKeyboard(IntPtr hwnd, Input[] inputs) {
        if (GetForegroundWindow() != hwnd) throw new InvalidOperationException("Test window lost foreground focus.");
        if (SendInput((uint)inputs.Length, inputs, Marshal.SizeOf(typeof(Input))) != inputs.Length)
            throw new Win32Exception();
    }
    public static void Text(IntPtr hwnd, string text) {
        foreach (char unit in text) Post(hwnd, 0x0102, unit, 1);
    }
    public static void Enter(IntPtr hwnd) {
        Key(hwnd, 13, 0x1C);
    }
    public static void SelectFile(IntPtr filename, IntPtr button, string path, string expectedName) {
        IntPtr accepted;
        if (!String.IsNullOrEmpty(expectedName)) {
            var name = new System.Text.StringBuilder(expectedName.Length + 2);
            if (SendMessageTimeoutW(filename, 0x000D, (IntPtr)name.Capacity, name, 2, 3000, out accepted) == IntPtr.Zero)
                throw new Win32Exception();
            if (name.ToString() != expectedName)
                throw new InvalidOperationException("Expected file name '" + expectedName + "', got '" + name + "'.");
        }
        // WM_SETTEXT can leave Save As using its original name when extensions are hidden.
        Post(filename, 0x00B1, 0, -1); // EM_SETSEL
        Text(filename, path);
        Post(button, 0x00F5, 0, 0);
    }
    public static void Key(IntPtr hwnd, int key, int scan) {
        int data = (scan << 16) | 1;
        Post(hwnd, 0x0100, key, data);
        Post(hwnd, 0x0101, key, data | unchecked((int)0xC0000000));
    }
    public static void Pointer(IntPtr hwnd, uint message, int screenX, int screenY, int buttons) {
        var p = new Position { x = screenX, y = screenY };
        if (message != 0x020A && !ScreenToClient(hwnd, ref p)) throw new Win32Exception();
        Post(hwnd, message, buttons, (p.x & 0xffff) | (p.y << 16));
    }
    public static void MovePointer(IntPtr hwnd, int x, int y) {
        if (GetForegroundWindow() != hwnd) throw new InvalidOperationException("Test window lost foreground focus.");
        if (GetAncestor(WindowFromPoint(new Position { x = x, y = y }), 2) != hwnd)
            throw new InvalidOperationException("Another window covers the pointer target.");
        if (!SetCursorPos(x, y)) throw new Win32Exception();
    }
    public static void LeftButton(bool down) {
        var input = new Input();
        input.payload.mouse.flags = down ? 2u : 4u;
        if (SendInput(1, new[] { input }, Marshal.SizeOf(typeof(Input))) != 1) throw new Win32Exception();
    }
    public static void RightClick() {
        var click = new Input[2];
        click[0].payload.mouse.flags = 8;
        click[1].payload.mouse.flags = 16;
        if (SendInput(2, click, Marshal.SizeOf(typeof(Input))) != 2) throw new Win32Exception();
    }
    public static void ControlWheel(IntPtr hwnd, int x, int y, int delta) {
        ControlMouse(hwnd, x, y, new MouseData { flags = 0x0800, data = unchecked((uint)delta) });
    }
    public static void ControlClick(IntPtr hwnd, int x, int y) {
        ControlMouse(hwnd, x, y, new MouseData { flags = 2 }, new MouseData { flags = 4 });
    }
    public static void ReleaseControlBeforeMouseUp(IntPtr hwnd, int x, int y) {
        ControlMouse(hwnd, x, y, new MouseData { flags = 2 });
        LeftButton(false);
    }
    static void ControlMouse(IntPtr hwnd, int x, int y, params MouseData[] events) {
        MovePointer(hwnd, x, y);
        var inputs = new Input[events.Length + 2];
        int last = inputs.Length - 1;
        inputs[0].type = inputs[last].type = 1;
        inputs[0].payload.keyboard.key = inputs[last].payload.keyboard.key = 0x11;
        inputs[last].payload.keyboard.flags = 2;
        for (int i = 0; i < events.Length; i++) inputs[i + 1].payload.mouse = events[i];
        if (SendInput((uint)inputs.Length, inputs, Marshal.SizeOf(typeof(Input))) != inputs.Length) throw new Win32Exception();
    }
    public static void Resize(IntPtr hwnd, int width, int height) {
        if (!SetWindowPos(hwnd, IntPtr.Zero, 0, 0, width, height, 0x0016))
            throw new Win32Exception();
    }
    public static bool Contains(IntPtr hwnd, int x, int y, int width, int height) {
        var origin = new Position { x = x, y = y };
        Rect rect;
        if (!GetClientRect(hwnd, out rect) || !ScreenToClient(hwnd, ref origin)) throw new Win32Exception();
        return origin.x >= 0 && origin.y >= 0 && width > 0 && height > 0 &&
            origin.x + width <= rect.right && origin.y + height <= rect.bottom;
    }
}
'@

function Assert-VisibleControl($Item) {
    $r = $Item.Current.BoundingRectangle
    if ($Item.Current.IsOffscreen -or ![TerminalWindowInput]::Contains($handle, $r.X, $r.Y, $r.Width, $r.Height)) {
        throw "'$($Item.Current.Name)' outside the client area ($r)"
    }
}

function Click-VisibleButton([string]$Name) {
    Click-VisibleControl (Wait-For { Find-Button $Name } "button $Name")
}

function Select-SettingsCategory([ValidateSet('终端', '文件管理')][string]$Name) {
    # The full list remains mounted while navigation scrolls the selected section into view.
    Click-VisibleButton $Name
    $row = if ($Name -eq '终端') { '选中即复制' } else { '双击' }
    $null = Wait-For {
        $nav = Find-Button $Name
        if (!$nav -or $nav.GetCurrentPropertyValue([System.Windows.Automation.TogglePattern]::ToggleStateProperty) -ne [System.Windows.Automation.ToggleState]::On) { return $false }
        $button = Find-Button $row
        if (!$button -or $button.Current.IsOffscreen) { return $false }
        $r = $button.Current.BoundingRectangle
        [TerminalWindowInput]::Contains($handle, $r.X, $r.Y, $r.Width, $r.Height)
    } "settings category $Name"
}

function Click-VisibleTab([string]$Name) {
    Click-VisibleControl (Wait-For { Find-Tab $Name } "tab $Name")
}

function Click-VisibleControl($Control) {
    Assert-VisibleControl $Control
    $r = $Control.Current.BoundingRectangle
    [TerminalWindowInput]::MovePointer($handle, [int]($r.Left + $r.Width / 2), [int]($r.Top + $r.Height / 2))
    [TerminalWindowInput]::LeftButton($true)
    [TerminalWindowInput]::LeftButton($false)
}

function Invoke-ControlRightClick($Control) {
    $bounds = $Control.Current.BoundingRectangle
    $x = [int]($bounds.Left + $bounds.Width / 2)
    $y = [int]($bounds.Top + $bounds.Height / 2)
    [TerminalWindowInput]::Pointer($handle, 0x0204, $x, $y, 2)
    [TerminalWindowInput]::Pointer($handle, 0x0205, $x, $y, 0)
}

function Scroll-PastRow([string]$Name, [switch]$ReturnToStart) {
    $row = (Find-Button $Name).Current.BoundingRectangle
    $x = [int]($row.Left + $row.Width / 2)
    $y = [int]($row.Top + $row.Height / 2)
    [TerminalWindowInput]::Pointer($handle, 0x020A, $x, $y, (-120 * 20 -shl 16))
    $null = Wait-For { !(Find-Button $Name) } "scrolling $Name out of the virtual list"
    if ($ReturnToStart) {
        [TerminalWindowInput]::Pointer($handle, 0x020A, $x, $y, (120 * 20 -shl 16))
    }
}

function Focus-Terminal {
    $null = Wait-For {
        $terminal = $window.FindFirst($tree::Descendants,(Named '终端'))
        $terminal -and $terminal.Current.HasKeyboardFocus
    } 'terminal ready for keyboard input'
}

function Get-GridHints {
    $status = [System.Windows.Automation.PropertyCondition]::new(
        $element::ControlTypeProperty, [System.Windows.Automation.ControlType]::StatusBar)
    foreach ($item in $window.FindAll($tree::Descendants, $status)) {
        if ($item.Current.Name -match '^(\d+) 列，(\d+) 行$') {
            [pscustomobject]@{
                Columns = [int]$Matches[1]
                Rows = [int]$Matches[2]
                Left = $item.Current.BoundingRectangle.Left
            }
        }
    }
}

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

function Find-Tab([string]$Name) {
    $type = [System.Windows.Automation.PropertyCondition]::new($element::ControlTypeProperty, [System.Windows.Automation.ControlType]::TabItem)
    $window.FindFirst($tree::Descendants, [System.Windows.Automation.AndCondition]::new($type, (Named $Name)))
}

function Wait-Tab([string]$Name) {
    $null = Wait-For {
        $tab = Find-Tab $Name
        $tab -and $tab.GetCurrentPropertyValue([System.Windows.Automation.SelectionItemPattern]::IsSelectedProperty)
    } "selected $Name tab"
}

function Wait-TabSwitcher {
    Wait-For {
        $field = Find-Control '切换标签页' ([System.Windows.Automation.ControlType]::Edit)
        if ($field -and $field.Current.HasKeyboardFocus) { $field }
    } 'focused tab search'
}

function Wait-WindowClosePrompt([int]$Terminals) {
    $title = Named "关闭窗口中的 $Terminals 个终端？"
    $null = Wait-For {
        (Find-Button '全部关闭') -and $window.FindFirst($tree::Descendants, $title)
    } "window close confirmation for $Terminals live terminals"
}

function Start-MenuShell([string]$Name) {
    Invoke-Button '选择终端类型'
    $type = [System.Windows.Automation.ControlType]::MenuItem
    $null = Wait-For { Find-Control $Name $type } "menu item $Name"
    # Older archived builds open on the menu container before the first arrow.
    if (!(Find-Control 'PowerShell' $type).Current.HasKeyboardFocus) {
        [TerminalWindowInput]::Key($handle, 0x28, 0x50)
    }
    if ($Name -in '命令提示符','WSL') { [TerminalWindowInput]::Key($handle, 0x28, 0x50) }
    if ($Name -eq 'WSL') { [TerminalWindowInput]::Key($handle, 0x28, 0x50) }
    [TerminalWindowInput]::Enter($handle)
}

function Select-Shell([string]$Name, [string]$TabName = $Name) {
    Start-MenuShell $Name
    Wait-Tab $TabName
}
