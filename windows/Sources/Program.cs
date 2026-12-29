using System;
using System.IO;
using System.Linq;
using System.Threading;
using System.Windows.Forms;

namespace Fwoop
{
    static class Program
    {
        [STAThread]
        static void Main(string[] args)
        {
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);
            using (new Mutex(true, "Local\\Fwoop.Running", out bool first))
            {
                if (!first)
                {
                    // One is enough, so this asks that one to show itself.
                    Win.AllowSetForegroundWindow(-1);
                    Win.PostMessage(new IntPtr(0xFFFF), Ui.Again, IntPtr.Zero, IntPtr.Zero);
                    return;
                }
                // Not beside this program, because Windows wouldn't tell Fwoop.exe and fwoop.exe apart.
                var helper = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "cli", "fwoop.exe");
                if (!File.Exists(helper))
                {
                    MessageBox.Show("Part of Fwoop is missing. If you opened it inside the zip file, extract the whole folder first, and then open Fwoop there.", "Fwoop", MessageBoxButtons.OK, MessageBoxIcon.Warning);
                    return;
                }
                Ui.Start();
                var app = new App(new App.Parts { Core = new Core(helper) });
                app.Start(args.Contains("--quiet"));
                Application.Run();
                app.Stop();
            }
        }
    }
}
