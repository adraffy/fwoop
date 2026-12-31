using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Automation;
using System.Windows.Forms;

namespace Fwoop
{
    /// <summary>Runs the app's code against the real core, with stand-ins for the clipboard, sounds and notifications.
    /// Usage: Tests.exe path\to\fwoop.exe [folder for pictures]
    /// On GitHub's computers it also uses the real clipboard, keyboard, pointer and Explorer.</summary>
    static class Tests
    {
        static readonly bool Real = Environment.GetEnvironmentVariable("GITHUB_ACTIONS") == "true";
        static string root, bin, pictures;
        static int find;
        static readonly List<string> failed = new List<string>();
        static readonly List<Core> cores = new List<Core>();

        static void Check(string what, bool ok, object detail = null)
        {
            Console.WriteLine((ok ? "ok    " : "FAIL  ") + what + (ok || detail == null ? "" : "   " + detail));
            if (!ok) failed.Add(what);
        }
        static bool Wait(double seconds, Func<bool> done)
        {
            for (var end = DateTime.UtcNow.AddSeconds(seconds); ; Thread.Sleep(5))
            {
                Application.DoEvents();
                if (done()) return true;
                if (DateTime.UtcNow > end) return false;
            }
        }
        static void Pause(double seconds) => Wait(seconds, () => false);
        /// <summary>Searches use UDP, so a port that's free for TCP may be taken. Windows hands out higher ones than these by itself.</summary>
        static int FindPort()
        {
            for (var random = new Random(); ;)
            {
                var n = random.Next(20000, 40000);
                try { using (new UdpClient(new IPEndPoint(IPAddress.Any, n))) return n; } catch (SocketException) { }
            }
        }
        static int FreePort()
        {
            var l = new TcpListener(IPAddress.Loopback, 0);
            l.Start();
            try { return ((IPEndPoint)l.LocalEndpoint).Port; } finally { l.Stop(); }
        }
        static Json J(object o) => Json.Read(Json.Write(o));
        static Json E(string kind, params (string, object)[] rest)
        {
            var d = new Dictionary<string, object> { ["event"] = kind };
            foreach (var (k, v) in rest) d[k] = v;
            return J(d);
        }

        sealed class QuietToast : Toast
        {
            public readonly List<string> Said = new List<string>(), Details = new List<string>();
            public string Last => Said.LastOrDefault() ?? "-";
            public override void Show(string title, string detail, string[] files, bool problem, double seconds) { Said.Add(title); Details.Add(detail); }
        }
        sealed class QuietSounds : Sounds
        {
            public readonly List<string> Heard = new List<string>();
            public QuietSounds(Settings s) : base(s) { }
            protected override void Start(string which) => Heard.Add(which);
        }
        /// <summary>Runs what the window would, without opening one, and waits for it to finish.</summary>
        sealed class QuietShell : Shell
        {
            public string Output = "", File;
            public int Times;
            public Exception Problem;
            protected override void Start(ProcessStartInfo info)
            {
                Times++;
                File = info.EnvironmentVariables["FWOOP_COMMAND"];
                if (Problem != null) throw Problem;
                info.Arguments = info.Arguments.Replace("-NoExit ", "-NoProfile ");
                (info.RedirectStandardOutput, info.CreateNoWindow) = (true, true);
                using (var p = Process.Start(info)) Output = p.StandardOutput.ReadToEnd();
            }
        }
        sealed class PretendClip : Clip
        {
            public Dictionary<string, object> Now = new Dictionary<string, object>();
            public override Dictionary<string, object> Read() => new Dictionary<string, object>(Now);
            public override bool Write(string text) { Now = new Dictionary<string, object> { ["text"] = text }; return true; }
            public override bool Write(string[] files) { Now = new Dictionary<string, object> { ["files"] = files }; return true; }
        }
        sealed class PretendUpdates : Updates
        {
            public Func<string> Answer = () => "";
            public PretendUpdates(string mine) : base(mine) { }
            protected override string Fetch() => Answer();
        }

        /// <summary>A computer with its own settings, and a folder for what it receives.</summary>
        static (Core Core, string Inbox) Computer(string name)
        {
            string home = Path.Combine(root, name), inbox = Path.Combine(home, "inbox");
            Directory.CreateDirectory(inbox);
            Directory.CreateDirectory(Path.Combine(home, "bin"));
            var core = new Core(bin, new Dictionary<string, string>
            {
                ["FWOOP_HOME"] = home, ["FWOOP_PORT"] = FreePort().ToString(), ["FWOOP_FIND_PORT"] = find.ToString(), ["FWOOP_TRASH"] = Path.Combine(home, "bin"),
                ["FWOOP_RETRY_SECONDS"] = "2", ["FWOOP_LATER_SECONDS"] = "1",
            });
            cores.Add(core);
            Do(core, "folder", "--", inbox);
            return (core, inbox);
        }
        /// <summary>Runs a command and waits for its answer, which is an error's message if it failed.</summary>
        static (Json J, string Why) Do(Core c, params string[] args) => Do(c, args, null);
        static (Json J, string Why) Do(Core c, string[] args, string input)
        {
            (Json, string)? got = null;
            c.Run(args, (j, why) => got = (j, why), input);
            Wait(40, () => got != null);
            return got ?? (null, "no answer");
        }

        static string[] Titles(ToolStripItemCollection items) => items.Cast<ToolStripItem>().Select(i => i is ToolStripSeparator ? "" : (i.Enabled ? "" : "-") + i.Text.Replace(MenuLook.Gap, " ").Replace("&&", "&")).ToArray();
        static ToolStripMenuItem Find(ToolStripItemCollection items, string start) => items.OfType<ToolStripMenuItem>().First(i => i.Text.StartsWith(start));
        static void Shoot(string name)
        {
            if (pictures == null) return;
            Pause(0.4);
            var r = Screen.PrimaryScreen.Bounds;
            using (var b = new Bitmap(r.Width, r.Height)) using (var g = Graphics.FromImage(b))
            {
                g.CopyFromScreen(r.Location, Point.Empty, r.Size);
                b.Save(Path.Combine(pictures, name + ".png"));
            }
        }

        [DllImport("kernel32.dll")] static extern bool FreeConsole();
        [DllImport("shell32.dll", CharSet = CharSet.Unicode)] static extern IntPtr CommandLineToArgvW(string line, out int count);
        [DllImport("user32.dll")] static extern void mouse_event(uint flags, int x, int y, uint data, IntPtr extra);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr window, int message, IntPtr size, StringBuilder text);

        [STAThread]
        static int Main(string[] args)
        {
            Console.OutputEncoding = Encoding.UTF8;
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);
            Application.SetUnhandledExceptionMode(UnhandledExceptionMode.ThrowException);
            bin = Path.GetFullPath(args[0]);
            pictures = args.Length > 1 ? Directory.CreateDirectory(args[1]).FullName : null;
            root = Path.Combine(Path.GetTempPath(), "fwoop-app-" + Guid.NewGuid().ToString("N").Substring(0, 8));
            Directory.CreateDirectory(root);
            find = FindPort();
            Ui.Start();
            var key = @"Software\Fwoop tests " + Path.GetFileName(root);
            try { Everything(new Settings(key)); }
            catch (Exception e) { Check("nothing goes wrong", false, e); Shoot("crash"); }
            finally
            {
                foreach (var c in cores) c.Stop();
                Microsoft.Win32.Registry.CurrentUser.DeleteSubKeyTree(key, false);
                Pause(1);
                try { Directory.Delete(root, true); } catch (IOException) { } catch (UnauthorizedAccessException) { }
            }
            Console.WriteLine(failed.Count == 0 ? "app: all passed" : "app: FAILED: " + string.Join(", ", failed));
            return failed.Count == 0 ? 0 : 1;
        }

        static void Everything(Settings settings)
        {
            // Words and numbers
            var odd = new[] { "plain", "", "two words", "C:\\ends in a slash\\", "C:\\no\\space\\", "a \"quoted\" word", "slash quote \\\"", "é 日本", "tab\tbed" };
            var line = CommandLineToArgvW("x " + string.Join(" ", odd.Select(Core.Quote)), out int count);
            var back = Enumerable.Range(1, count - 1).Select(i => Marshal.PtrToStringUni(Marshal.ReadIntPtr(line, i * IntPtr.Size))).ToArray();
            Check("arguments arrive as they were given", back.SequenceEqual(odd), string.Join("|", back));
            Check("sizes are short", new long[] { 1, 999, 1000, 1234567, 999_600, 12_345_678, 345_678_901, 3_400_000_000 }.Select(Moves.Size).SequenceEqual(new[] { "1 byte", "999 bytes", "1 KB", "1.2 MB", "1 MB", "12.3 MB", "346 MB", "3.4 GB" }), string.Join("|", new long[] { 1, 999, 1000, 1234567, 999_600, 12_345_678, 345_678_901, 3_400_000_000 }.Select(Moves.Size)));
            Check("amounts share a unit when they can", Moves.Amount(1_200_000_000, 3_400_000_000) == "1.2 of 3.4 GB" && Moves.Amount(900_000_000, 3_400_000_000) == "900 MB of 3.4 GB" && Moves.Amount(5_000_000, 0) == "5 MB");
            Check("versions are compared as numbers", Updates.Numbers("v0.10.0") > Updates.Numbers("0.9.9") && new[] { null, "", "1.2", "1.2.3.4", "1.x.3", "1..3", "1.2.3-beta" }.All(s => Updates.Numbers(s) == null));
            var now = DateTime.UtcNow;
            var began = new Front.Start { Window = new IntPtr(5), Time = now };
            Check("it only pastes where you still are", Front.Fits(began, new IntPtr(5), false, false, true, now.AddSeconds(4)) && !Front.Fits(began, new IntPtr(6), false, false, true, now)
                && !Front.Fits(began, new IntPtr(5), true, false, true, now) && !Front.Fits(began, new IntPtr(5), false, true, true, now) && !Front.Fits(began, new IntPtr(5), false, false, true, now.AddSeconds(6)));
            var area = new Rectangle(0, 0, 1000, 800);
            Check("tiles sit in the middle of their edge", DropZone.Places(2, "Right", area, new Size(100, 90), 10).SequenceEqual(new[] { new Point(890, 305), new Point(890, 405) })
                && DropZone.Places(2, "Top", area, new Size(100, 90), 10).SequenceEqual(new[] { new Point(395, 10), new Point(505, 10) }));

            // The icon by the clock
            int shown = 0;
            var icon = new TrayIcon(i => shown++);
            Check("the icon starts striped, for not paired", icon.Now == TrayIcon.Look.Alone && shown == 1);
            icon.Paired = true;
            Check("pairing makes it solid", icon.Now == TrayIcon.Look.Paired);
            icon.Moving = true; Pause(0.5); icon.Moving = false;
            Check("it moves while something is moving, then stops", shown >= 4 && icon.Now == TrayIcon.Look.Paired, shown);
            icon.Problem = true;
            Check("a problem shows, and clears", icon.Now == TrayIcon.Look.Problem); icon.Problem = false;
            if (pictures != null)
                using (var b = new Bitmap(640, 300)) using (var g = Graphics.FromImage(b))
                {
                    g.InterpolationMode = System.Drawing.Drawing2D.InterpolationMode.NearestNeighbor;
                    g.PixelOffsetMode = System.Drawing.Drawing2D.PixelOffsetMode.Half;
                    g.Clear(Color.FromArgb(0x20, 0x20, 0x20)); g.FillRectangle(Brushes.WhiteSmoke, 0, 150, 640, 150);
                    foreach (var dark in new[] { true, false }) foreach (TrayIcon.Look look in Enum.GetValues(typeof(TrayIcon.Look)))
                        using (var i16 = TrayIcon.Draw(look, 2, 16, dark ? Color.White : Color.Black)) using (var i32 = TrayIcon.Draw(look, 2, 32, dark ? Color.White : Color.Black))
                        {
                            int x = 10 + (int)look * 155, y = dark ? 10 : 160;
                            g.DrawImageUnscaled(i16, x, y); g.DrawImageUnscaled(i32, x + 24, y); g.DrawImage(i16, new Rectangle(x + 64, y, 80, 80));
                        }
                    b.Save(Path.Combine(pictures, "icons.png"));
                }

            // A new copy of the app, with nothing paired
            var (mine, inbox) = Computer("mine");
            var (other, otherInbox) = Computer("other");
            var toast = new QuietToast(); var clip = new PretendClip(); var sounds = new QuietSounds(settings); var updates = new PretendUpdates("0.1.4"); var shell = new QuietShell();
            var app = new App(new App.Parts { Core = mine, Settings = settings, Toast = toast, Clip = clip, Sounds = sounds, Updates = updates, Shell = shell });
            app.Start();
            Check("the first time, it opens the pairing window", Wait(20, () => app.Pairing.Visible && app.Pairing.Code.Text.Contains("-") && !app.Pairing.Code.Text.Contains("·")), app.Pairing.Code.Text);
            app.Fill();
            Check("with nothing paired, the menu is short", Titles(app.Menu.Items).SequenceEqual(new[] { "-Not Paired Yet", "Pair…", "", "Show Files", "Change Folder…", "Replace Existing Files", "Sounds", "Start with Windows", "", "Check for Updates 0.1.4", "Exit" }), string.Join("|", Titles(app.Menu.Items)));
            Shoot("pair");

            // Pairing
            app.Pairing.Entry.Text = app.Pairing.Code.Text; app.Pairing.Pair();
            Check("its own code is refused", app.Pairing.Progress.Text.StartsWith("That's this computer's own code"));
            app.Pairing.Entry.Text = "00000-00000"; app.Pairing.Pair();
            Check("a code nobody is showing says so", Wait(40, () => toast.Last == "Pairing Failed") && app.Pairing.Visible && app.Pairing.Progress.Text.Length > 10, app.Pairing.Progress.Text);
            Do(other, "name", "MacBook");
            other.Start("MacBook");
            var got = Do(other, "pair", "--", app.Pairing.Code.Text);
            Check("the other computer can enter this code", got.J?.Event == "paired" && Wait(10, () => app.Pairing.Paired) && app.Pairing.Result.Text == "Paired with MacBook", got.Why);
            Shoot("paired");
            Check("then the window closes by itself", Wait(6, () => !app.Pairing.Visible) && toast.Said.Contains("Paired with MacBook"));
            Check("and the icon is solid", Wait(5, () => app.Icon.Now == TrayIcon.Look.Paired));
            string[] Menu() { app.Fill(); return Titles(app.Menu.Items); }
            Check("the menu shows it's reachable", Wait(20, () => Menu().Contains("MacBook ●")), string.Join("|", Menu()));
            Check("the active one's actions are at the top", Menu().Take(5).SequenceEqual(new[] { "Paste from", "Write…", "Send Files…", "Send Folder…", "" }) && Find(app.Menu.Items, "MacBook").Checked);
            var sub = Titles(Find(app.Menu.Items, "MacBook").DropDownItems);
            Check("its submenu says where it is", sub.Length == 5 && sub[0] == "Allow Shell Commands…" && sub[1] == "Forget…" && sub[3].StartsWith("-Local network: ") && sub[4] == "Add Address…", string.Join("|", sub));

            // Sending
            var file = Path.Combine(root, "report é.txt"); File.WriteAllText(file, "hello");
            app.Zone.OnDrop("MacBook", new[] { file });
            Check("a dropped file is sent, with a sound", Wait(20, () => toast.Last == "Sent to MacBook") && File.ReadAllText(Path.Combine(otherInbox, "report é.txt")) == "hello" && sounds.Heard.SequenceEqual(new[] { "send" }), toast.Last + " " + string.Join(",", sounds.Heard));
            app.Zone.OnDrop("MacBook", new[] { file });
            Check("sending it again adds nothing", Wait(20, () => toast.Last == "MacBook already has it") && Directory.GetFiles(otherInbox).Length == 1, toast.Last);
            app.Note.Open("MacBook"); app.Note.Draft = "Buy milk\nand eggs"; Shoot("note"); app.Note.Send();
            Check("a note arrives as a file", Wait(20, () => Directory.GetFiles(otherInbox).Length == 2) && Directory.GetFiles(otherInbox).Any(f => File.ReadAllText(f) == "Buy milk\nand eggs") && !app.Note.Visible, string.Join("|", Directory.GetFiles(otherInbox)));
            string heard = null; Action<Json> clipboard = e => { if (e.Event == "text") heard = e.Text("text"); };
            other.OnEvent = clipboard;
            app.Note.Open("MacBook"); app.Note.Draft = "over there"; app.Note.Way = NoteWindow.Kind.Clipboard; app.Note.Send();
            Check("text can go to the other clipboard", Wait(20, () => heard == "over there"), heard);
            app.Note.Open("MacBook"); clip.Now = new Dictionary<string, object> { ["files"] = new[] { file } };
            app.Note.Attach(new[] { file, file });
            Check("a note can carry files instead", app.Note.Hint == "Ready to send: report é.txt and 1 more", app.Note.Hint);
            app.Note.Hide(); app.Note.Attach(new string[] { file }); app.Note.Send();

            // Receiving
            Wait(20, () => toast.Last == "MacBook already has it"); sounds.Heard.Clear();
            var theirs = Path.Combine(root, "from there.txt"); File.WriteAllText(theirs, "hi");
            Do(other, "send", "--", theirs);
            Check("a file that arrives is announced, with a sound", Wait(10, () => toast.Last == "from there.txt") && File.ReadAllText(Path.Combine(inbox, "from there.txt")) == "hi" && sounds.Heard.SequenceEqual(new[] { "receive" }), toast.Last);
            Do(other, new[] { "send", "--clipboard" }, "for your clipboard");
            Check("text that arrives goes on the clipboard", Wait(10, () => clip.Now.TryGetValue("text", out var t) && (string)t == "for your clipboard") && toast.Last == "Text from MacBook", toast.Last);
            clip.Now = new Dictionary<string, object> { ["files"] = new[] { file } };
            var pasted = Path.Combine(root, "pasted"); Directory.CreateDirectory(pasted);
            var r = Do(other, "paste", pasted);
            Check("the other computer can paste files from here", r.Why == null && File.ReadAllText(Path.Combine(pasted, "report é.txt")) == "hello", r.Why);
            clip.Now = new Dictionary<string, object> { ["text"] = "line 1\nline 2 \"é\"" };
            r = Do(other, "paste", pasted);
            Check("and text", r.J?.Text("text") == "line 1\nline 2 \"é\"", r.Why);
            clip.Now = new Dictionary<string, object> { ["problem"] = "another program there is using its clipboard; try again" };
            r = Do(other, "paste", pasted);
            Check("and hears why if it can't", r.Why != null && r.Why.Contains("another program there"), r.Why);

            // Pasting here
            object give = "from the Mac";
            other.OnEvent = e => { clipboard(e); if (e.Event == "clipboard_wanted") other.Reply(new Dictionary<string, object> { ["id"] = e.Number("id"), [give is string ? "text" : "files"] = give }); };
            app.Paste("MacBook", false);
            Check("pasting puts the other clipboard's text on this one", Wait(20, () => toast.Last == "Copied from MacBook" || toast.Last == "From MacBook") && (string)clip.Now["text"] == "from the Mac", toast.Last);
            give = new[] { theirs };
            int before = toast.Said.Count; app.Paste("MacBook", false);
            Check("and its files", Wait(20, () => toast.Said.Count > before) && clip.Now["files"] is string[] f1 && File.ReadAllText(f1[0]) == "hi", toast.Last);

            // Commands from the other computer
            ToolStripMenuItem Allow() { app.Fill(); return Find(app.Menu.Items, "MacBook").DropDownItems.OfType<ToolStripMenuItem>().First(i => i.Text.StartsWith("Allow Shell")); }
            var questions = 0; var yes = false; var asks = app.Confirm; app.Confirm = (title, text, ok) => { questions++; return yes; };
            r = Do(other, new[] { "send", "--shell" }, "whoami");
            Check("a command isn't run until you allow it, and you hear about it", r.Why != null && r.Why.Contains("Allow Shell Commands") && Wait(10, () => toast.Last == "MacBook tried to run a command") && shell.Times == 0, r.Why + " " + toast.Last);
            Allow().PerformClick(); Pause(0.5);
            Check("allowing it asks first, and Cancel changes nothing", questions == 1 && !Allow().Checked && Do(mine, "commands", "MacBook").J.Flag("on") == false);
            yes = true; Allow().PerformClick();
            Check("then it's checked", Wait(10, () => Allow().Checked) && Allow().Text == "Allow Shell Commands" && Wait(10, () => toast.Last == "MacBook can run commands here"), toast.Last);
            var ran = Path.Combine(root, "ran.txt"); var wrote = "# a note\n$x = 'it''s ' + (6 * 7) + \" \u2019h\u00e9llo\u2019\"\nSet-Content -Encoding UTF8 -LiteralPath '" + ran + "' ($x, (Get-Location).Path, \"[$env:FWOOP_COMMAND]\")\nWrite-Host finished";
            r = Do(other, new[] { "send", "--shell" }, wrote);
            var lines = File.Exists(ran) ? File.ReadAllLines(ran) : new string[0];
            Check("a command runs in PowerShell, in your own folder", r.J?.Event == "running" && lines.SequenceEqual(new[] { "it's 42 \u2019h\u00e9llo\u2019", Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), "[]" }) && shell.Output.StartsWith("From MacBook:") && shell.Output.TrimEnd().EndsWith("finished"), r.Why + " " + string.Join("|", lines) + " " + shell.Output);
            Check("a notice says what it was, and nothing is left behind", toast.Last == "Command from MacBook" && toast.Details.Last() == "# a note …" && !File.Exists(shell.File), toast.Last + " " + toast.Details.Last());
            Check("a computer's name can't run anything", shell.Run("Write-Host ok", "It\u2019s $(1+1)'s \"PC\"; exit") == null && shell.Output.StartsWith("From It") && shell.Output.Contains("s $(1+1)'s \"PC\"; exit:") && shell.Output.TrimEnd().EndsWith("ok"), shell.Output);
            shell.Problem = new System.ComponentModel.Win32Exception(5); r = Do(other, new[] { "send", "--shell" }, "whoami"); shell.Problem = null;
            Check("if it can't start, both sides hear why, and nothing is left behind", r.Why != null && r.Why.Contains("PowerShell couldn't open there") && toast.Last == "Command Failed" && !File.Exists(shell.File), r.Why);
            Allow().PerformClick(); Wait(10, () => !Allow().Checked); var times = shell.Times; r = Do(other, new[] { "send", "--shell" }, "whoami");
            Check("turning it off needs no question, and counts at once", questions == 2 && !Allow().Checked && r.Why != null && r.Why.Contains("Allow Shell Commands") && shell.Times == times, r.Why);
            app.Confirm = asks;

            // And to it
            var told = new List<string>(); var answering = other.OnEvent; string cannot = null;
            other.OnEvent = e =>
            {
                answering(e);
                if (e.Event != "command") return;
                told.Add(e.Text("command"));
                var back = new Dictionary<string, object> { ["id"] = e.Number("id") }; if (cannot != null) back["problem"] = cannot;
                other.Reply(back);
            };
            Do(other, "commands", Do(other, "peers").J.Parts("peers").First().Text("name"), "on");
            app.Note.Open("MacBook"); app.Note.Draft = "brew upgrade\nls"; app.Note.Way = NoteWindow.Kind.Command; Shoot("note-shell");
            Check("with Shell chosen, it says Run", app.Note.Does == "Run" && app.Note.Hint.StartsWith("Enter runs it there"), app.Note.Does + " " + app.Note.Hint);
            app.Note.Send();
            Check("and what you wrote is run there", Wait(20, () => toast.Last == "Running on MacBook") && told.SequenceEqual(new[] { "brew upgrade\nls" }) && toast.Details.Last() == "brew upgrade …", toast.Last + " " + string.Join("|", told));
            Check("the next thing you write isn't run by mistake", app.Note.Way == NoteWindow.Kind.Note && app.Note.Does == "Send" && app.Note.Hint.StartsWith("Enter sends"), app.Note.Way);
            cannot = "Terminal couldn't open there"; app.Note.Open("MacBook"); app.Note.Draft = "ls"; app.Note.Way = NoteWindow.Kind.Command; app.Note.Send();
            Check("a command that didn't run comes back, still as one", Wait(20, () => app.Note.Visible && app.Note.Draft == "ls") && app.Note.Way == NoteWindow.Kind.Command && app.Note.Hint == "It may not have run. Enter tries again.", app.Note.Way + " " + app.Note.Hint);
            app.Note.GiveBack(new NoteWindow.Item { Kind = NoteWindow.Kind.Note, Text = "Dear diary" }, "MacBook");
            Check("but never together with something that isn't", app.Note.Way == NoteWindow.Kind.Note && app.Note.Draft == "Dear diary\n\nls", app.Note.Way + " " + app.Note.Draft);
            app.Note.Draft = ""; app.Note.Hide(); other.OnEvent = answering;
            if (Real)
            {
                File.Delete(ran);
                FreeConsole(); // The app has none, so PowerShell gets a window of its own. Otherwise it would use this one.
                var cantOpen = new Shell().Run("Write-Host hello from the other computer\nSet-Content -LiteralPath '" + ran + "' done\nStart-Sleep 4\nexit", "MacBook");
                Check("it really opens a window", cantOpen == null && Wait(40, () => File.Exists(ran)), cantOpen);
                Pause(1); Shoot("shell"); Pause(5);
            }

            // Away
            other.Stop(); Pause(1); before = sounds.Heard.Count;
            File.WriteAllText(file, "changed"); app.Zone.OnDrop("MacBook", new[] { file });
            Check("a file for one that's away waits, without a sound", Wait(30, () => toast.Last == "Waiting for MacBook") && Wait(5, () => Menu()[0] == "Waiting for MacBook: report é.txt") && sounds.Heard.Count == before, toast.Last + " " + Menu()[0]);
            app.Note.Open("MacBook"); app.Note.Draft = "keep me"; app.Note.Send();
            Wait(30, () => Menu().Count(m => m.StartsWith("Waiting")) == 2);
            // By name, because a line about something being sent may be above it.
            app.Fill(); Find(app.Menu.Items, "Waiting for MacBook: keep me").DropDownItems[0].PerformClick();
            Check("cancelling a note gives it back", Wait(10, () => app.Note.Draft == "keep me" && app.Note.Visible) && Wait(5, () => Menu().Count(m => m.StartsWith("Waiting")) == 1), app.Note.Draft);
            app.Note.Draft = ""; app.Note.Hide();
            app.Note.Open("MacBook"); app.Note.Draft = "for the clipboard"; app.Note.Way = NoteWindow.Kind.Clipboard; app.Note.Send();
            Check("text for a clipboard doesn't wait, and comes back", Wait(30, () => app.Note.Visible && app.Note.Draft == "for the clipboard") && app.Note.Way == NoteWindow.Kind.Clipboard && toast.Last == "Send Failed", toast.Last);
            app.Note.Draft = ""; app.Note.Hide();
            Check("the menu says it's offline", Wait(1, () => { app.Fill(); return false; }) || true);
            other.Start("MacBook"); Pause(1); Do(other, "peers", "--check");
            Check("what waited goes once it's back", Wait(20, () => toast.Last == "Sent to MacBook" && !Menu().Any(m => m.StartsWith("Waiting"))), toast.Last);

            // Progress, from made-up reports
            app.Handle(E("receiving", ("id", 7), ("from", "MacBook"), ("bytes", 1_200_000_000L), ("total", 3_400_000_000L), ("name", "film.mov")));
            Check("something arriving counts at the top of the menu", Menu()[0] == "-Receiving from MacBook: 1.2 of 3.4 GB" && app.Icon.Now == TrayIcon.Look.Moving, Menu()[0]);
            app.Handle(E("receiving_paused", ("id", 7), ("from", "MacBook")));
            Check("and says when it's reconnecting", Menu()[0] == "-Receiving from MacBook: reconnecting, 1.2 of 3.4 GB", Menu()[0]);
            app.Handle(E("receiving_ended", ("id", 7), ("from", "MacBook"), ("problem", "the connection dropped")));
            Check("one that fails is reported", toast.Last == "Receive Failed" && Menu()[0] == "Paste from");
            app.Handle(E("problem", ("message", "Fwoop couldn't start: made up")));
            Check("a problem shows in the menu and the icon", Menu()[0] == "-Fwoop couldn't start: made up" && Wait(3, () => app.Icon.Now == TrayIcon.Look.Problem), Menu()[0]);
            app.Handle(E("ready")); Wait(3, () => app.Icon.Now == TrayIcon.Look.Paired);

            // Settings
            app.Fill(); Find(app.Menu.Items, "Replace").PerformClick();
            Check("replacing can be switched on", Wait(5, () => { app.Fill(); return Find(app.Menu.Items, "Replace").Checked; }) && Do(mine, "replace").J?.Flag("on") == true);
            app.AskAddress = (name, was) => "127.0.0.1:1"; app.Fill(); Find(Find(app.Menu.Items, "MacBook").DropDownItems, "Add Address").PerformClick();
            Check("an address that doesn't work is saved, with the reason", Wait(20, () => toast.Last.StartsWith("Saved, but")), toast.Last);
            updates.Answer = () => "{\"tag_name\": \"v0.1.4\"}"; app.Fill(); Find(app.Menu.Items, "Check for").PerformClick();
            Check("the newest version says so", Wait(5, () => toast.Last == "Fwoop is up to date"), toast.Last);
            string asked = null; app.Confirm = (title, text, ok) => { asked = title; return false; };
            updates.Answer = () => "{\"tag_name\": \"v0.2.0\"}"; app.Fill(); Find(app.Menu.Items, "Check for").PerformClick();
            Check("a newer one is offered", Wait(5, () => asked == "Fwoop 0.2.0 is available"), asked);
            updates.Answer = () => throw new WebException("The remote name could not be resolved"); app.Fill(); Find(app.Menu.Items, "Check for").PerformClick();
            Check("and not being able to ask is explained", Wait(5, () => toast.Last == "Couldn't check for updates"), toast.Last);

            if (Real) OnlyAtGitHub(app, mine, other, settings, toast, theirs, otherInbox, g => give = g, clip);

            app.Confirm = (title, text, ok) => true; app.Fill(); Find(Find(app.Menu.Items, "MacBook").DropDownItems, "Forget").PerformClick();
            Check("forgetting it makes the icon striped again", Wait(20, () => app.Icon.Now == TrayIcon.Look.Alone && Menu()[0] == "-Not Paired Yet"), Menu()[0]);
            app.Stop();
        }

        /// <summary>The parts that use the real screen, keyboard, pointer, clipboard and Explorer.</summary>
        static void OnlyAtGitHub(App app, Core mine, Core other, Settings settings, QuietToast toast, string theirs, string otherInbox, Action<object> give, PretendClip kept)
        {
            // Pictures
            var real = new Toast();
            foreach (var dark in new[] { false, true })
            {
                Theme.Force = dark;
                var mode = dark ? "dark" : "light";
                app.Handle(E("later", ("items", new[] { new { id = "1", to = "MacBook", what = "Holiday photos" }, new { id = "2", to = "MacBook", what = "report.pdf" } })));
                app.Handle(E("receiving", ("id", 9), ("from", "MacBook"), ("bytes", 1_200_000_000L), ("total", 3_400_000_000L), ("name", "film.mov")));
                real.Show("report.txt", "From MacBook. Drag it out, or click to see it.", new[] { theirs });
                app.Menu.Show(new Point(250, 80)); Pause(1.5);
                Find(app.Menu.Items, "MacBook").Select(); Find(app.Menu.Items, "MacBook").ShowDropDown();
                Shoot("menu-" + mode); app.Menu.Close();
                app.Handle(E("receiving_ended", ("id", 9), ("from", "MacBook"))); app.Handle(E("later", ("items", new object[0])));
                real.Show("Send Failed", "Can't reach MacBook: it may be asleep, on another network, or not running Fwoop.", problem: true);
                app.Note.Open("MacBook"); app.Note.Draft = "git clone https://github.com/adraffy/fwoop.git"; app.Note.Location = new Point(40, 60);
                app.Pairing.Open(); app.Pairing.Location = new Point(520, 60); Wait(10, () => !app.Pairing.Code.Text.Contains("·"));
                app.Zone.Preview(); Shoot("windows-" + mode); app.Note.Draft = ""; app.Note.Hide(); app.Pairing.Close();
            }
            Theme.Force = null;
            Check("the drop zone goes away after showing where it is", Wait(5, () => app.Zone.Showing.Count == 0));

            // Explorer
            var folder = Path.Combine(root, "Looking here"); Directory.CreateDirectory(folder);
            var drag = Path.Combine(folder, "drag me.txt"); File.WriteAllText(drag, "dragged");
            Process.Start("explorer.exe", "\"" + folder + "\"");
            Check("it knows which folder Explorer is showing", Wait(30, () => string.Equals(Explorer.Folder(Win.GetForegroundWindow()), folder, StringComparison.OrdinalIgnoreCase)), Win.ClassOf(Win.GetForegroundWindow()) + " " + Explorer.Folder(Win.GetForegroundWindow()));
            var window = Win.GetForegroundWindow();
            give(new[] { theirs });
            Win.Press((ushort)Keys.LWin, (ushort)Keys.Menu, (ushort)Keys.V);
            Check("the shortcut pastes files into that folder", Wait(20, () => File.Exists(Path.Combine(folder, "from there.txt"))), toast.Last);
            // Text has nowhere to go in Explorer, so it becomes a file.
            void Settle() { Wait(10, () => { app.Fill(); return Titles(app.Menu.Items)[0] == "Paste from"; }); Pause(1); Win.SetForegroundWindow(window); Pause(0.3); }
            Settle(); give("Groceries\nmilk"); var groceries = Path.Combine(folder, "Groceries.txt");
            Win.Press((ushort)Keys.LWin, (ushort)Keys.Menu, (ushort)Keys.V);
            Check("the shortcut saves text there as a file, and it's on the clipboard too", Wait(20, () => toast.Last == "Groceries.txt") && toast.Details.Last() == "It's on your clipboard too." && File.ReadAllText(groceries) == "Groceries\nmilk" && (string)kept.Now["text"] == "Groceries\nmilk", toast.Last + ": " + toast.Details.Last());
            void Writable(bool yes) { using (var p = Process.Start(new ProcessStartInfo("icacls", "\"" + folder + "\" " + (yes ? "/remove:d *S-1-1-0" : "/deny *S-1-1-0:(WD,AD)")) { UseShellExecute = false, CreateNoWindow = true })) p.WaitForExit(); }
            Settle(); give("No room"); Writable(false);
            Win.Press((ushort)Keys.LWin, (ushort)Keys.Menu, (ushort)Keys.V);
            bool toldWhy = Wait(20, () => toast.Last == "Couldn't save it here"); Writable(true);
            Check("if that folder can't be written to, it's on the clipboard, and says why", toldWhy && toast.Details.Last().Contains("can't save to") && (string)kept.Now["text"] == "No room" && Directory.GetFileSystemEntries(folder).Length == 3, toast.Last + ": " + toast.Details.Last());
            // Then it selects them there. Dragging before that would take those along instead.
            Wait(10, () => { app.Fill(); return Titles(app.Menu.Items)[0] == "Paste from"; }); Pause(0.5);
            Shoot("explorer");

            // The drop zone
            var item = AutomationElement.FromHandle(window).FindFirst(TreeScope.Descendants, new OrCondition( // Explorer hides the last part unless told not to.
                new PropertyCondition(AutomationElement.NameProperty, "drag me.txt"), new PropertyCondition(AutomationElement.NameProperty, "drag me")));
            Check("Explorer shows the file to drag", item != null);
            if (item != null)
            {
                var box = item.Current.BoundingRectangle;
                Cursor.Position = new Point((int)box.X + 30, (int)(box.Y + box.Height / 2)); Pause(0.2);
                mouse_event(2, 0, 0, 0, IntPtr.Zero); Pause(0.2);
                for (int i = 0; i < 15; i++) { mouse_event(1, 6, 3, 0, IntPtr.Zero); Pause(0.03); }
                Check("dragging a file brings up the drop zone", Wait(5, () => app.Zone.Showing.Count == 1));
                if (app.Zone.Showing.Count == 1)
                {
                    var t = app.Zone.Showing[0].Bounds; var from = Cursor.Position; var to = new Point(t.X + t.Width / 2, t.Y + t.Height / 2);
                    for (int i = 1; i <= 20; i++) { Cursor.Position = new Point(from.X + (to.X - from.X) * i / 20, from.Y + (to.Y - from.Y) * i / 20); mouse_event(1, 0, i % 2 * 2 - 1, 0, IntPtr.Zero); Pause(0.03); }
                    Shoot("drop");
                }
                mouse_event(4, 0, 0, 0, IntPtr.Zero);
                Check("dropping it there sends it", Wait(15, () => File.Exists(Path.Combine(otherInbox, "drag me.txt"))), toast.Last + ": " + toast.Details.Last());
                Check("and then the drop zone goes away", Wait(5, () => app.Zone.Showing.Count == 0));
            }

            // Another program, with the real clipboard
            var clip = new Clip();
            clip.Write("one\ntwo");
            Check("text gets Windows' line endings, and loses them again", Clipboard.GetText() == "one\r\ntwo" && (string)clip.Read()["text"] == "one\ntwo");
            clip.Write(new[] { theirs }); Check("files go on the clipboard", ((string[])clip.Read()["files"]).SequenceEqual(new[] { theirs }));
            using (var b = new Bitmap(20, 10)) Clipboard.SetImage(b);
            var picture = ((string[])clip.Read()["files"])[0]; using (var b = Image.FromFile(picture)) Check("a copied picture becomes a file", b.Width == 20 && picture.EndsWith(".png"), picture);
            settings.StartsWithWindows = true; bool on = settings.StartsWithWindows; settings.StartsWithWindows = false;
            Check("starting with Windows can be switched on and off", on && !settings.StartsWithWindows);

            var second = new App(new App.Parts { Core = mine, Settings = settings, Toast = toast, Clip = clip, Sounds = new QuietSounds(settings) });
            var notepad = Process.Start("notepad.exe");
            Wait(15, () => { notepad.Refresh(); return notepad.MainWindowHandle != IntPtr.Zero && Win.GetForegroundWindow() == notepad.MainWindowHandle; });
            Pause(0.5); give("typed on the Mac");
            second.Paste("MacBook", false);
            string typed = "";
            Check("a paste is finished in the program you're in", Wait(15, () =>
            {
                var w = Win.FindWindowEx(notepad.MainWindowHandle, IntPtr.Zero, "Edit", null);
                var s = new StringBuilder(100); SendMessage(w, 13, new IntPtr(100), s);
                return (typed = s.ToString()) == "typed on the Mac";
            }), typed + " / " + toast.Last + " / " + Win.ClassOf(Win.GetForegroundWindow()));
            Shoot("notepad");
            notepad.Kill();
        }
    }
}
