using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Drawing;
using System.Windows.Forms;

namespace Fwoop
{
    /// <summary>Work on the main thread, timers, sizes, and the two shortcuts. All through one hidden window.</summary>
    static class Ui
    {
        const int Work = 0x8001, Hotkey = 0x0312;
        /// <summary>What a second copy says to the first one, when someone opens Fwoop again.</summary>
        public static readonly int Again = Win.RegisterWindowMessage("Fwoop.OpenedAgain");
        static readonly ConcurrentQueue<Action> waiting = new ConcurrentQueue<Action>();
        static readonly Dictionary<int, Action> keys = new Dictionary<int, Action>();
        static Window window;
        public static Action OnAgain = () => { };

        sealed class Window : NativeWindow
        {
            public Window() { CreateHandle(new CreateParams { Caption = "Fwoop" }); }
            protected override void WndProc(ref Message m)
            {
                if (m.Msg == Work) { if (waiting.TryDequeue(out var work)) work(); }
                else if (m.Msg == Hotkey && keys.TryGetValue(m.WParam.ToInt32(), out var pressed)) pressed();
                else if (m.Msg == Again) OnAgain();
                else base.WndProc(ref m);
            }
        }

        /// <summary>Call it first, on the main thread.</summary>
        public static void Start() { if (window == null) window = new Window(); }

        /// <summary>Runs on the main thread, even while a dialog is open.</summary>
        public static void Run(Action work)
        {
            waiting.Enqueue(work);
            Win.PostMessage(window.Handle, Work, IntPtr.Zero, IntPtr.Zero);
        }

        public static Timer Every(double seconds, Action work)
        {
            var t = new Timer { Interval = Math.Max(1, (int)(seconds * 1000)) };
            t.Tick += (s, e) => work();
            t.Start();
            return t;
        }
        public static Timer After(double seconds, Action work)
        {
            Timer t = null;
            t = Every(seconds, () => { t.Dispose(); work(); });
            return t;
        }

        /// <summary>Win+Alt and a letter. False if something else already uses it. Not Ctrl+Alt: that types letters on some
        /// keyboards, and Ctrl+Alt+V is Paste Special in Office.</summary>
        public static bool AddShortcut(Keys letter, Action pressed)
        {
            const uint alt = 1, win = 8, once = 0x4000;
            keys[(int)letter] = () =>
            {
                // Letting go of Win or Alt with nothing else pressed opens the Start menu or a program's menu, and
                // Windows kept the letter to itself. So this presses a key that does nothing.
                Win.Press(0xE8);
                pressed();
            };
            return Win.RegisterHotKey(window.Handle, (int)letter, alt | win | once, (uint)letter);
        }

        static readonly float dpi = GetDpi();
        static float GetDpi() { using (var g = Graphics.FromHwnd(IntPtr.Zero)) return g.DpiX; }
        /// <summary>Sizes are written for a screen at 100%.</summary>
        public static int Px(double n) => (int)Math.Round(n * dpi / 96);
        public static Font Font(float points, bool bold = false) => new Font(bold ? "Segoe UI Semibold" : "Segoe UI", points);
        public static Font Mono(float points, bool bold = false) => new Font("Consolas", points, bold ? FontStyle.Bold : FontStyle.Regular);
    }
}
