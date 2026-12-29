using System;
using System.Runtime.InteropServices;
using System.Text;

namespace Fwoop
{
    /// <summary>The parts of Windows that .NET doesn't cover.</summary>
    static class Win
    {
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int RegisterWindowMessage(string name);
        [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, int message, IntPtr w, IntPtr l);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr window, int message, IntPtr w, string l);
        [DllImport("user32.dll", SetLastError = true)] public static extern bool RegisterHotKey(IntPtr window, int id, uint modifiers, uint key);
        [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
        [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
        [DllImport("user32.dll")] public static extern bool AllowSetForegroundWindow(int process);
        [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr window);
        [DllImport("user32.dll")] public static extern int GetWindowThreadProcessId(IntPtr window, out int process);
        [DllImport("user32.dll")] public static extern short GetAsyncKeyState(int key);
        [DllImport("user32.dll")] public static extern int GetSystemMetrics(int which);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder name, int size);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string kind, string title);
        [DllImport("user32.dll")] public static extern bool DestroyIcon(IntPtr icon);
        [DllImport("user32.dll")] static extern uint SendInput(uint count, Input[] inputs, int size);
        [DllImport("dwmapi.dll")] static extern int DwmSetWindowAttribute(IntPtr window, int which, ref int value, int size);

        public delegate void WinEvent(IntPtr hook, uint kind, IntPtr window, int thing, int child, uint thread, uint time);
        [DllImport("user32.dll")] public static extern IntPtr SetWinEventHook(uint first, uint last, IntPtr module, WinEvent heard, uint process, uint thread, uint flags);
        [DllImport("user32.dll")] public static extern bool UnhookWinEvent(IntPtr hook);
        /// <summary>Told about other programs' windows, without putting any code in those programs.</summary>
        public static IntPtr Listen(uint first, uint last, WinEvent heard) => SetWinEventHook(first, last, IntPtr.Zero, heard, 0, 0, 2);

        public static string ClassOf(IntPtr window)
        {
            var s = new StringBuilder(256);
            return GetClassName(window, s, s.Capacity) > 0 ? s.ToString() : "";
        }

        public static bool Held(int key) => (GetAsyncKeyState(key) & 0x8000) != 0;
        /// <summary>The button that drags, which is the right one if they're swapped.</summary>
        public static bool Dragging => Held(GetSystemMetrics(23) != 0 ? 2 : 1);

        [StructLayout(LayoutKind.Sequential)] struct KeyInput { public ushort Key, Scan; public uint Flags, Time; public IntPtr Extra; }
        [StructLayout(LayoutKind.Sequential)] struct MouseInput { public int X, Y; public uint Data, Flags, Time; public IntPtr Extra; }
        [StructLayout(LayoutKind.Explicit)] struct Either { [FieldOffset(0)] public MouseInput Mouse; [FieldOffset(0)] public KeyInput Key; }
        [StructLayout(LayoutKind.Sequential)] struct Input { public uint Kind; public Either What; }

        /// <summary>Presses keys together: all down in order, then up in reverse.</summary>
        public static bool Press(params ushort[] keys)
        {
            var all = new Input[keys.Length * 2];
            for (int i = 0; i < keys.Length; i++)
            {
                all[i] = new Input { Kind = 1, What = new Either { Key = new KeyInput { Key = keys[i] } } };
                all[all.Length - 1 - i] = new Input { Kind = 1, What = new Either { Key = new KeyInput { Key = keys[i], Flags = 2 } } };
            }
            return SendInput((uint)all.Length, all, Marshal.SizeOf(typeof(Input))) == all.Length;
        }

        [DllImport("user32.dll")] static extern bool SystemParametersInfo(int which, int zero, out bool value, int flags);
        /// <summary>Off if someone turned off animation effects in Windows' settings.</summary>
        public static bool Animations => !SystemParametersInfo(0x1042, 0, out bool on, 0) || on;

        /// <summary>Rounded corners, from Windows 11. Older versions ignore it.</summary>
        public static void Round(IntPtr window) { int round = 2; DwmSetWindowAttribute(window, 33, ref round, 4); }
        public static void DarkTitle(IntPtr window, bool on) { int dark = on ? 1 : 0; DwmSetWindowAttribute(window, 20, ref dark, 4); }
        [DllImport("uxtheme.dll", CharSet = CharSet.Unicode)] static extern int SetWindowTheme(IntPtr window, string program, string parts);
        [DllImport("uxtheme.dll", EntryPoint = "#135")] static extern int AllowDark(int yes);
        /// <summary>Dark scrollbars. Windows has them for older kinds of programs too, but only its own use them unless asked this
        /// way, which isn't documented. If it ever stops working, they're light again.</summary>
        public static void DarkBars(IntPtr control, bool on)
        {
            if (Environment.OSVersion.Version.Build < 17763) return;
            try { AllowDark(1); SetWindowTheme(control, on ? "DarkMode_Explorer" : null, null); }
            catch (EntryPointNotFoundException) { }
        }
        /// <summary>Windows 11 rounds corners and draws a border itself.</summary>
        public static readonly bool Eleven = Environment.OSVersion.Version.Build >= 22000;
    }
}
