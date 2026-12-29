using System;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Windows.Forms;
using Microsoft.CSharp.RuntimeBinder;

namespace Fwoop
{
    /// <summary>File Explorer: which folder someone is looking at, showing files, and choosing a folder.</summary>
    static class Explorer
    {
        public static bool Is(IntPtr window) => new[] { "CabinetWClass", "Progman", "WorkerW" }.Contains(Win.ClassOf(window));

        /// <summary>The folder showing in an Explorer window, or the desktop. Null for any other window, and for places that
        /// aren't folders, like This PC.</summary>
        public static string Folder(IntPtr window)
        {
            if (!Is(window)) return null;
            if (Win.ClassOf(window) != "CabinetWClass") return Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory);
            try
            {
                // Windows 11 has tabs. They share a window, and the one in front comes first.
                var tab = Win.FindWindowEx(window, IntPtr.Zero, "ShellTabWindowClass", null);
                dynamic shell = Activator.CreateInstance(Type.GetTypeFromProgID("Shell.Application"));
                foreach (dynamic w in shell.Windows())
                {
                    if (w == null || Convert.ToInt64((object)w.HWND) != window.ToInt64()) continue;
                    if (tab != IntPtr.Zero && Tab((object)w) != tab) continue;
                    string path = w.Document.Folder.Self.Path;
                    return Directory.Exists(path) ? path : null;
                }
            }
            catch (COMException) { }
            catch (RuntimeBinderException) { }
            return null;
        }

        [ComImport, Guid("6D5140C1-7436-11CE-8034-00AA006009FA"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        interface IServices { [PreserveSig] int QueryService(ref Guid service, ref Guid kind, [MarshalAs(UnmanagedType.IUnknown)] out object found); }
        [ComImport, Guid("00000114-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        interface IOleWindow { [PreserveSig] int GetWindow(out IntPtr window); }

        static IntPtr Tab(object w)
        {
            var browser = new Guid("000214E2-0000-0000-C000-000000000046");
            return w is IServices s && s.QueryService(ref browser, ref browser, out var found) == 0 && found is IOleWindow o && o.GetWindow(out var tab) == 0 ? tab : IntPtr.Zero;
        }

        [DllImport("shell32.dll", CharSet = CharSet.Unicode)] static extern IntPtr ILCreateFromPath(string path);
        [DllImport("shell32.dll")] static extern IntPtr ILFindLastID(IntPtr item);
        [DllImport("shell32.dll")] static extern void ILFree(IntPtr item);
        [DllImport("shell32.dll")] static extern int SHOpenFolderAndSelectItems(IntPtr folder, uint count, IntPtr[] items, uint flags);

        /// <summary>Selects files in their folder's window, opening one if needed. They're all in the same folder.</summary>
        public static void Select(string[] files)
        {
            if (files.Length == 0) return;
            var folder = ILCreateFromPath(Path.GetDirectoryName(files[0]));
            var items = files.Select(ILCreateFromPath).Where(i => i != IntPtr.Zero).ToArray();
            if (folder != IntPtr.Zero && items.Length > 0) SHOpenFolderAndSelectItems(folder, (uint)items.Length, items.Select(ILFindLastID).ToArray(), 0);
            foreach (var i in items) ILFree(i);
            if (folder != IntPtr.Zero) ILFree(folder);
        }

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        struct FileInfo
        {
            public IntPtr Icon; public int Index; public uint Attributes;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string Name;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 80)] public string Kind;
        }
        [DllImport("shell32.dll", CharSet = CharSet.Unicode)] static extern IntPtr SHGetFileInfo(string path, uint attributes, ref FileInfo info, int size, uint flags);
        /// <summary>The icon Explorer shows for a file or folder.</summary>
        public static System.Drawing.Icon IconOf(string path)
        {
            var info = new FileInfo();
            if (SHGetFileInfo(path, 0, ref info, Marshal.SizeOf(info), 0x100) == IntPtr.Zero || info.Icon == IntPtr.Zero) return null;
            using (var borrowed = System.Drawing.Icon.FromHandle(info.Icon))
            {
                var mine = (System.Drawing.Icon)borrowed.Clone();
                Win.DestroyIcon(info.Icon);
                return mine;
            }
        }

        // The modern folder chooser, which .NET Framework doesn't offer.
        [ComImport, Guid("DC1C5A9C-E88A-4DDE-A5A1-60F82A20AEF7")] class FileOpenDialog { }
        [ComImport, Guid("42F85136-DB7E-439C-85F1-E4075D135FC8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        interface IFileDialog
        {
            [PreserveSig] int Show(IntPtr owner);
            void SetFileTypes(uint count, IntPtr types); void SetFileTypeIndex(uint i); void GetFileTypeIndex(out uint i);
            void Advise(IntPtr events, out uint cookie); void Unadvise(uint cookie);
            void SetOptions(uint options); void GetOptions(out uint options);
            void SetDefaultFolder(IShellItem folder); void SetFolder(IShellItem folder); void GetFolder(out IShellItem folder); void GetCurrentSelection(out IShellItem item);
            void SetFileName([MarshalAs(UnmanagedType.LPWStr)] string name); void GetFileName([MarshalAs(UnmanagedType.LPWStr)] out string name);
            void SetTitle([MarshalAs(UnmanagedType.LPWStr)] string title); void SetOkButtonLabel([MarshalAs(UnmanagedType.LPWStr)] string text); void SetFileNameLabel([MarshalAs(UnmanagedType.LPWStr)] string text);
            void GetResult(out IShellItem item);
        }
        [ComImport, Guid("43826D1E-E718-42EE-BC55-A1E261C37BFE"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        interface IShellItem
        {
            void BindToHandler(IntPtr context, ref Guid handler, ref Guid kind, out IntPtr found); void GetParent(out IShellItem parent);
            void GetDisplayName(uint form, [MarshalAs(UnmanagedType.LPWStr)] out string name);
        }
        [DllImport("shell32.dll", CharSet = CharSet.Unicode, PreserveSig = false)]
        static extern void SHCreateItemFromParsingName(string path, IntPtr context, ref Guid kind, out IShellItem item);

        /// <summary>Null if it's cancelled.</summary>
        public static string ChooseFolder(string title, string button, string start = null)
        {
            var d = (IFileDialog)new FileOpenDialog();
            d.GetOptions(out uint options);
            d.SetOptions(options | 0x20 | 0x40); // Folders, and only real ones.
            d.SetTitle(title);
            d.SetOkButtonLabel(button);
            if (start != null && Directory.Exists(start))
            {
                var kind = typeof(IShellItem).GUID;
                SHCreateItemFromParsingName(start, IntPtr.Zero, ref kind, out var item);
                d.SetFolder(item);
            }
            if (d.Show(IntPtr.Zero) != 0) return null;
            d.GetResult(out var chosen);
            chosen.GetDisplayName(0x80058000, out var path);
            return path;
        }
    }

    /// <summary>Which window someone is working in, and pressing Ctrl+V there. Unlike on a Mac, that needs no permission.</summary>
    static class Front
    {
        /// <summary>Where someone was when they asked for a paste, so nothing is ever pasted anywhere else.</summary>
        public struct Start { public IntPtr Window; public DateTime Time; }

        static IntPtr last;
        static Win.WinEvent heard; // Kept, because Windows has the only other reference to it.

        /// <summary>Remembers the last window that wasn't Fwoop's or the taskbar's, which come to the front when the menu opens.</summary>
        public static void Watch()
        {
            last = Win.GetForegroundWindow();
            heard = (hook, kind, window, thing, child, thread, time) => { if (!Passing(window)) last = window; };
            Win.Listen(3, 3, heard);
        }
        static bool Mine(IntPtr window) => Win.GetWindowThreadProcessId(window, out int p) != 0 && p == System.Diagnostics.Process.GetCurrentProcess().Id;
        static bool Passing(IntPtr window) => window == IntPtr.Zero || Mine(window)
            || new[] { "Shell_TrayWnd", "Shell_SecondaryTrayWnd", "NotifyIconOverflowWindow", "TopLevelWindowForOverflowXamlIsland", "XamlExplorerHostIslandWindow" }.Contains(Win.ClassOf(window));

        /// <summary>From the menu, goes back to the window that was in front before it.</summary>
        public static Start Now(bool fromMenu)
        {
            if (fromMenu && Win.IsWindow(last)) Win.SetForegroundWindow(last);
            return new Start { Window = fromMenu ? last : Win.GetForegroundWindow(), Time = DateTime.UtcNow };
        }

        /// <summary>Only if you're still in the same window, and it was quick enough that you're surely still waiting for it.</summary>
        public static bool Fits(Start start, IntPtr now, bool mine, bool explorer, bool text, DateTime time)
        {
            if (start.Window == IntPtr.Zero || start.Window != now || mine) return false;
            if (explorer && text) return false; // Explorer has nowhere to put text.
            return (time - start.Time).TotalSeconds < 5;
        }

        /// <summary>Calls back with whether it pressed Ctrl+V.</summary>
        public static void Finish(Start start, bool text, Action<bool> done)
        {
            var now = Win.GetForegroundWindow();
            if (!Fits(start, now, Mine(now), Explorer.Is(now), text, DateTime.UtcNow)) { done(false); return; }
            // You may still be holding Win and Alt from the shortcut, which would make it a different one.
            if (new[] { Keys.ShiftKey, Keys.ControlKey, Keys.Menu, Keys.LWin, Keys.RWin }.Any(k => Win.Held((int)k))) { Ui.After(0.03, () => Finish(start, text, done)); return; }
            done(Win.Press((ushort)Keys.ControlKey, (ushort)Keys.V));
        }
    }
}
