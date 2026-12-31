using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Windows.Forms;
using Microsoft.Win32;

namespace Fwoop
{
    /// <summary>The icon by the clock and its menu, and everything they lead to. The same as App.swift, in Windows' words.</summary>
    sealed class App
    {
        /// <summary>What it needs from outside. Tests replace these.</summary>
        public sealed class Parts
        {
            public Core Core;
            public Settings Settings = new Settings();
            public Toast Toast = new Toast();
            public Clip Clip = new Clip();
            public Updates Updates = new Updates();
            public Sounds Sounds;
            public Shell Shell = new Shell();
        }

        public static readonly Icon Picture = new Icon(typeof(App).Assembly.GetManifestResourceStream("Fwoop.ico"));
        public static readonly Bitmap Logo = new Icon(Picture, 256, 256).ToBitmap();

        readonly Core core;
        readonly Settings settings;
        readonly Toast toast;
        readonly Clip clip;
        readonly Updates updates;
        readonly Sounds sounds;
        readonly Shell shell;
        readonly Computers computers;
        readonly Moves moves = new Moves();
        readonly Waiting waiting;
        public readonly PairWindow Pairing;
        public readonly NoteWindow Note;
        public readonly DropZone Zone;
        public readonly ContextMenuStrip Menu = new ContextMenuStrip();
        public readonly TrayIcon Icon;
        readonly NotifyIcon tray = new NotifyIcon();
        /// <summary>Lines in the open menu that keep changing.</summary>
        readonly Dictionary<Moves.One, ToolStripItem> lines = new Dictionary<Moves.One, ToolStripItem>();
        readonly Dictionary<string, ToolStripMenuItem> rows = new Dictionary<string, ToolStripMenuItem>();
        string inbox, problem;
        bool replacing;

        string[] Peers => computers.Names.ToArray();

        /// <summary>The active computer: the one with the checkmark, which the shortcuts and the top of the menu use.
        /// Only choosing another one changes it, so a shortcut never goes somewhere you don't expect.</summary>
        string Active
        {
            get { var a = settings.Get("Active"); return Peers.Contains(a) ? a : Peers.FirstOrDefault(); }
            set => settings.Set("Active", value);
        }

        public App(Parts p)
        {
            (core, settings, toast, clip, updates, shell) = (p.Core, p.Settings, p.Toast, p.Clip, p.Updates, p.Shell);
            sounds = p.Sounds ?? new Sounds(settings);
            computers = new Computers(core) { OnChange = ComputersChanged };
            waiting = new Waiting(moves) { OnChange = Rebuild };
            moves.OnChange = MovesChanged;
            Pairing = new PairWindow(core) { Clip = clip };
            Note = new NoteWindow { Clip = clip, Names = () => Peers, OnSend = SendNote };
            Zone = new DropZone(settings) { Names = () => Peers, OnDrop = (name, files) => Send(files, name) };
            Icon = new TrayIcon(i => tray.Icon = i);
            Menu.Opening += (s, e) => { e.Cancel = false; Fill(); computers.Check(); ReadReplacing(); };
        }

        /// <param name="quiet">Started by Windows, so nobody is waiting to see something happen.</param>
        public void Start(bool quiet = false)
        {
            Front.Watch();
            tray.ContextMenuStrip = Menu;
            // Either button opens it. This is how .NET itself shows it for the right one, which also puts it in the right place.
            var open = typeof(NotifyIcon).GetMethod("ShowContextMenu", BindingFlags.Instance | BindingFlags.NonPublic);
            tray.MouseUp += (s, e) => { if (e.Button == MouseButtons.Left) open.Invoke(tray, null); };
            tray.Visible = true;
            ShowState();

            core.OnEvent = Handle;
            core.Start(Environment.MachineName);
            computers.Refresh(() =>
            {
                RefreshInbox();
                computers.Check();
                if (Peers.Length == 0 && !quiet) Pairing.Open(); // Windows hides new icons, so otherwise nothing seems to happen.
            });
            ReadReplacing();
            // Lets the others know this PC is back, in case something is waiting for it. Wi-Fi can take a while to connect.
            SystemEvents.PowerModeChanged += (s, e) =>
            {
                if (e.Mode == PowerModes.Resume) Ui.Run(() => { foreach (var wait in new[] { 2, 10 }) Ui.After(wait, () => computers.Check(true)); });
            };
            SystemEvents.UserPreferenceChanged += (s, e) => { if (e.Category == UserPreferenceCategory.General) Ui.Run(() =>
            {
                Icon.Show();
                foreach (var f in Application.OpenForms.OfType<Sheet>().ToArray()) Theme.Dress(f);
            }); };
            Pairing.OnPaired = name => { Welcome(name); ListChanged(true); };
            Pairing.OnFailed = why => toast.Show("Pairing Failed", why, problem: true);
            Ui.OnAgain = () => { if (Peers.Length == 0) Pairing.Open(); else toast.Show("Fwoop is already running", "Its F is by the clock. If you don't see it, choose the arrow there."); };
            Zone.Start();

            var ok = new[] { Ui.AddShortcut(Keys.V, () => Paste(Active, false)), Ui.AddShortcut(Keys.N, () => Write(Active)) };
            if (ok.Contains(false)) toast.Show("A shortcut is taken", "Another program already uses it. The menu still works.", problem: true);
        }

        public void Stop()
        {
            tray.Visible = false;
            tray.Dispose();
            Pairing.Stop();
            core.Stop();
        }

        public void Handle(Json e)
        {
            var from = e.Text("from") ?? "Another computer";
            switch (e.Event)
            {
                case "ready":
                    problem = null;
                    ShowState();
                    moves.EndArriving();
                    waiting.Stopped();
                    break;
                case "receiving":
                    if (e.Number("id") is long started) moves.Update(moves.Arriving(started) ?? moves.Start("Receiving from " + from, started), e);
                    break;
                case "receiving_paused":
                    // The other computer keeps trying for a while, and then this ends or carries on.
                    if (e.Number("id") is long paused && moves.Arriving(paused) is Moves.One waits) moves.Update(waits, e);
                    break;
                case "receiving_ended":
                    // Something small never showed up here, so there's nothing to take away.
                    if (!(e.Number("id") is long ended) || !(moves.Arriving(ended) is Moves.One gone)) break;
                    moves.End(gone);
                    if (e.Text("problem") is string lost) toast.Show("Receive Failed", $"From {from}: {lost}", problem: true);
                    break;
                case "peers":
                    // Paired or forgotten outside this app: with the fwoop command. Or there may be a new way to reach one.
                    var added = e.Text("added");
                    if (added != null && !Pairing.Visible) Welcome(added); // The window has already said so.
                    ListChanged(added != null);
                    break;
                case "later": case "later_started": case "later_progress": case "later_paused": waiting.Take(e); break;
                case "later_ended":
                    waiting.Take(e);
                    var to = e.Text("to") ?? "Another computer";
                    if (e.Part("sent") is Json went) { WasSent(went, to); break; }
                    toast.Show("Send Failed", e.Text("problem") ?? "", problem: true, seconds: 10);
                    if (e.Text("text") is string mine) Note.GiveBack(new NoteWindow.Item { Kind = NoteWindow.Kind.Note, Text = mine }, to);
                    break;
                case "problem":
                    problem = e.Text("message");
                    ShowState();
                    break;
                case "clipboard_wanted":
                    if (!(e.Number("id") is long id)) break;
                    var answer = clip.Read();
                    answer["id"] = id;
                    core.Reply(answer);
                    break;
                case "text":
                    Icon.Burst();
                    sounds.Play("receive");
                    if (clip.Write(e.Text("text") ?? "")) toast.Show("Text from " + from, "It's on your clipboard.");
                    else toast.Show("Receive Failed", $"From {from}: another program is using the clipboard, so its text couldn't go there.", problem: true);
                    break;
                case "command":
                    if (!(e.Number("id") is long asked) || !(e.Text("command") is string command)) break;
                    var cant = shell.Run(command, from);
                    core.Reply(cant == null ? new Dictionary<string, object> { ["id"] = asked } : new Dictionary<string, object> { ["id"] = asked, ["problem"] = cant });
                    if (cant != null) { toast.Show("Command Failed", $"From {from}: {cant}", problem: true); break; }
                    Icon.Burst();
                    sounds.Play("receive");
                    toast.Show("Command from " + from, FirstLine(command), seconds: 10);
                    break;
                case "command_refused":
                    toast.Show(from + " tried to run a command", $"It isn't allowed to. To change that, choose {from} in the menu.", problem: true, seconds: 10);
                    break;
                case "received":
                    var files = e.Texts("paths");
                    if (files.Length == 0) break;
                    Icon.Burst();
                    sounds.Play("receive");
                    toast.Show(Title(files), $"From {from}. {About(e, files.Length) ?? "Drag it out, or click to see it."}", files, seconds: 10);
                    break;
            }
        }

        void Welcome(string name) => toast.Show("Paired with " + name, "Drag a file, and a drop zone appears at the edge of your screen.");
        void ListChanged(bool added)
        {
            if (added) RefreshInbox();
            computers.Check(true);
        }

        // Words

        public static string Sentence(string s) => s.Length == 0 ? s : char.ToUpper(s[0]) + s.Substring(1) + (s.EndsWith(".") ? "" : ".");
        public static string FirstLine(string s)
        {
            var lines = s.Split('\r', '\n').Select(l => l.Trim()).Where(l => l != "").ToArray();
            return (lines.FirstOrDefault() ?? "") + (lines.Length > 1 ? " …" : "");
        }
        public static string Title(string[] files) => Path.GetFileName(files[0]) + (files.Length == 1 ? "" : $" and {files.Length - 1} more");
        /// <summary>What to say about files that arrived when you had some of them before, or null if they're all new.</summary>
        public static string About(Json e, int count)
        {
            long already = e.Number("already") ?? 0, replaced = e.Number("replaced") ?? 0;
            if (already > 0 && already == count) return count == 1 ? "You already have it, so there's no second copy." : "You already have these, so there are no second copies.";
            if (replaced > 0) return replaced == 1 ? "The old one is in the Recycle Bin." : $"{replaced} old ones are in the Recycle Bin.";
            return already > 0 ? $"You already had {already} of these." : null;
        }
        /// <summary>The same for the computer that sent them.</summary>
        public static (string Title, string Detail) Sent(Json j, string name)
        {
            var names = j.Texts("names");
            int skipped = j.Texts("skipped").Length;
            long already = j.Number("already") ?? 0, bytes = j.Number("bytes") ?? 0, reused = j.Number("reused") ?? 0;
            var what = names.Length == 0 ? "Text" : names.Length == 1 ? names[0] : names.Length + " items";
            bool nothingNew = already > 0 && already == names.Length;
            var more = new List<string>();
            if (already > 0 && !nothingNew) more.Add($"{already} already there.");
            // Worth saying when it saved some waiting.
            if (reused >= 1_000_000 && reused < bytes) more.Add($"Only {Moves.Size(bytes - reused)} had to be sent.");
            if (skipped > 0) more.Add($"Skipped {skipped} link{(skipped == 1 ? "" : "s")}.");
            return (nothingNew ? name + " already has it" : "Sent to " + name, string.Join(" ", new[] { what + (more.Count == 0 ? "" : ".") }.Concat(more)));
        }

        // State

        /// <summary>Finds out where received files really go.</summary>
        void RefreshInbox(Action<string> then = null) => core.Run(Peers.Length == 0 ? new[] { "folder" } : new[] { "folder", "--check" }, (j, why) =>
        {
            if (why != null) { toast.Show("Can't save received files", why, problem: true, seconds: 10); return; }
            inbox = j.Text("path");
            if (inbox != null) then?.Invoke(inbox);
        });

        /// <summary>Keeps the icon and its words in step with what's true now.</summary>
        void ShowState()
        {
            (Icon.Paired, Icon.Problem) = (Peers.Length > 0, problem != null);
            var words = problem ?? (moves.All.Count > 0 ? moves.All[0].Text : Peers.Length == 0 ? "Fwoop: no computers paired yet"
                : "Fwoop: paired with " + (Peers.Length == 1 ? Active : $"{Peers.Length} computers, using {Active}"));
            tray.Text = words.Length > 63 ? words.Substring(0, 62) + "…" : words; // Windows takes no more.
        }

        void ComputersChanged(bool list)
        {
            ShowState();
            if (!Menu.Visible) return;
            if (list) { Rebuild(); return; }
            foreach (var c in computers.All) if (rows.TryGetValue(c.Name, out var row)) Describe(row, c);
        }

        void MovesChanged(bool list)
        {
            ShowState();
            if (list) Rebuild();
            else foreach (var m in moves.All) if (lines.TryGetValue(m, out var line)) line.Text = m.Text;
            bool moving = moves.All.Count > 0;
            if (moving == Icon.Moving) return;
            if (!moving) Icon.Burst(0.6); // So even a tiny file gets its moment.
            Icon.Moving = moving;
        }

        // Moving things

        void Send(string[] files, string name, Action failed = null) => Transfer(new[] { "send", "--wait", "--to", name, "--" }.Concat(files), name, null, failed);
        void SendNote(string name, NoteWindow.Item what)
        {
            void Failed() => Note.GiveBack(what, name);
            if (what.Kind == NoteWindow.Kind.Files) Send(what.Files, name, Failed);
            else if (what.Kind == NoteWindow.Kind.Note) Transfer(new[] { "send", "--wait", "--text", "--to", name }, name, what.Text, Failed);
            else Transfer(new[] { "send", what.Kind == NoteWindow.Kind.Command ? "--shell" : "--clipboard", "--to", name }, name, what.Text, Failed);
        }

        public void Transfer(IEnumerable<string> args, string name, string input = null, Action failed = null)
        {
            var move = moves.Start("Sending to " + name);
            core.Run(args, (j, why) =>
            {
                moves.End(move);
                if (why != null)
                {
                    toast.Show("Send Failed", App.Sentence(why), problem: true, seconds: 10);
                    failed?.Invoke();
                }
                else if (j.Event == "later_added") toast.Show("Waiting for " + name, (j.Text("what") ?? "It") + " goes when it's back. The menu can cancel it.");
                else if (j.Event == "running")
                {
                    sounds.Play("send");
                    toast.Show("Running on " + name, FirstLine(input ?? ""), seconds: 3);
                }
                else WasSent(j, name);
            }, input, e => moves.Update(move, e));
        }
        void WasSent(Json j, string name)
        {
            var (title, detail) = Sent(j, name);
            sounds.Play("send");
            toast.Show(title, detail, seconds: 3);
        }
        void Cancel(string id) => core.Run(new[] { "waiting", "cancel", id }, (j, why) =>
        {
            if (j == null) return; // It has just gone.
            foreach (var g in j.Parts("items"))
                if (g.Text("text") is string s) Note.GiveBack(new NoteWindow.Item { Kind = NoteWindow.Kind.Note, Text = s }, g.Text("to"), "Cancelled. Enter sends it.");
        });

        public void Paste(string name, bool fromMenu)
        {
            if (name == null) { toast.Show("No computers yet", "Pair one from the Fwoop menu."); return; }
            var start = Front.Now(fromMenu);
            var folder = Explorer.Folder(start.Window);
            var move = moves.Start("Pasting from " + name);
            // Explorer has nowhere to put text, so there it becomes a file.
            var how = folder == null ? new[] { "paste", "--from", name, "--", Clip.NewFolder() } : new[] { "paste", "--from", name, "--file", "--", folder };
            core.Run(how, (j, why) =>
            {
                moves.End(move);
                if (why != null) { toast.Show("Paste Failed", App.Sentence(why), problem: true); return; }
                sounds.Play("receive");
                var files = j.Texts("paths");
                var text = j.Text("text");
                if (folder != null && files.Length > 0)
                {
                    Explorer.Select(files);
                    var say = string.Join(" ", new[] { About(j, files.Length), text != null && clip.Write(text) ? "It's on your clipboard too." : null }.Where(s => s != null));
                    if (say != "") toast.Show(Title(files), say, files);
                    return;
                }
                if (!(text != null ? clip.Write(text) : clip.Write(files))) { toast.Show("Paste Failed", "Another program is using the clipboard. Try again.", files, true); return; }
                if (j.Text("why") is string unsaved) { toast.Show("Couldn't save it here", $"It's on your clipboard instead. The reason: {unsaved}.", problem: true, seconds: 10); return; }
                // It's on the clipboard now. Finishes the job if you haven't moved on, or says how to.
                Front.Finish(start, text != null, pressed =>
                {
                    if (pressed) toast.Show("From " + name, "It's on your clipboard too.", files, seconds: 2);
                    else toast.Show("Copied from " + name, files.Length == 0 ? "Press Ctrl+V to paste it." : "Press Ctrl+V to paste, or drag it out.", files, seconds: files.Length == 0 ? 3 : 6);
                });
            }, heard: e => moves.Update(move, e));
        }

        void Write(string name)
        {
            if (name == null) toast.Show("No computers yet", "Pair one from the Fwoop menu.");
            else Note.Open(name);
        }

        // Menu

        /// <summary>Changes the menu while it's open, keeping its bottom where it is if it opened upward.</summary>
        void Rebuild()
        {
            if (!Menu.Visible) return;
            var before = Menu.Bounds;
            Fill();
            bool up = before.Bottom > Screen.FromRectangle(before).Bounds.Height / 2;
            if (up) Menu.Location = new Point(before.Left, before.Bottom - Menu.Height);
        }

        static string Plain(string s) => s.Replace("&", "&&"); // One would underline a letter.
        ToolStripMenuItem Item(string text, Action chosen, bool on = false)
        {
            var i = new ToolStripMenuItem(Plain(text)) { Enabled = chosen != null, Checked = on, Padding = new Padding(0, Ui.Px(3), 0, Ui.Px(3)) };
            if (chosen != null) i.Click += (s, e) => chosen();
            return i;
        }
        ToolStripMenuItem Sub(string text, bool on, params ToolStripItem[] items)
        {
            var i = Item(text, () => { }, on);
            i.DropDownItems.AddRange(items);
            MenuLook.Style((ToolStripDropDownMenu)i.DropDown);
            return i;
        }

        /// <summary>What you can do with a computer. The active one's are at the top, with the shortcuts. The checkmark, or the
        /// submenu they're in, says which computer they're for.</summary>
        IEnumerable<ToolStripItem> Actions(string name, bool first)
        {
            var paste = Item("Paste from", () => Paste(name, true));
            var write = Item("Write…", () => Write(name));
            if (first) (paste.ShortcutKeyDisplayString, write.ShortcutKeyDisplayString) = ("Win+Alt+V", "Win+Alt+N");
            return new ToolStripItem[] { paste, write, Item("Send Files…", () => ChooseFiles(name)), Item("Send Folder…", () => ChooseFolder(name)) };
        }

        /// <summary>The name, then a green dot if it answers, or a few words if it doesn't, and where it is in its submenu.</summary>
        void Describe(ToolStripMenuItem row, Computers.One c)
        {
            bool there = computers.Of(c) == Computers.Status.Reachable;
            row.Text = Plain(c.Name) + MenuLook.Gap + (there ? MenuLook.Dot : computers.Describe(c));
            row.AccessibleName = c.Name + ", " + computers.Describe(c);
            row.ToolTipText = there ? "" : computers.Of(c) == Computers.Status.Away ? "It may be asleep, on another network, or not running Fwoop." : "";
            var routes = computers.Routes(c).Concat(new[] { c.Address == null ? "Add Address…" : "Address: " + c.Address }).ToArray();
            var old = row.DropDownItems.Cast<ToolStripItem>().Where(i => i.Tag is string).ToArray();
            if (old.Select(i => (string)i.Tag).SequenceEqual(routes)) return; // Leave it alone while someone may be pointing at it.
            foreach (var i in old) row.DropDownItems.Remove(i);
            foreach (var r in routes)
            {
                var i = Item(r, r == routes.Last() ? () => EditAddress(c) : (Action)null);
                i.Tag = r;
                row.DropDownItems.Add(i);
            }
        }

        public void Fill()
        {
            MenuLook.Style(Menu);
            Menu.SuspendLayout();
            Menu.Items.Clear();
            lines.Clear();
            rows.Clear();
            void Add(params ToolStripItem[] items) => Menu.Items.AddRange(items);
            void Line() => Menu.Items.Add(new ToolStripSeparator());

            foreach (var m in moves.All) Add(lines[m] = Item(m.Text, null));
            if (moves.All.Count > 0) Line();
            var still = waiting.Still;
            // A long list doesn't push the rest of the menu away.
            foreach (var w in still.Take(5))
            {
                var cancel = new List<ToolStripItem> { Item("Cancel", () => Cancel(w.Id)) };
                if (still.Length > 1) cancel.Add(Item("Cancel All", () => Cancel("all")));
                Add(Sub(w.Title, false, cancel.ToArray()));
            }
            if (still.Length > 5) Add(Item($"And {still.Length - 5} more", null));
            if (still.Length > 0) Line();
            if (problem != null) { Add(Item(problem.Length > 60 ? problem.Substring(0, 59) + "…" : problem, null)); Menu.Items[Menu.Items.Count - 1].ToolTipText = problem; Line(); }

            var active = Active;
            if (active != null)
            {
                Add(Actions(active, true).ToArray());
                Line();
                foreach (var c in computers.All)
                {
                    var items = new List<ToolStripItem>();
                    if (c.Name != active)
                    {
                        items.AddRange(Actions(c.Name, false));
                        items.Add(new ToolStripSeparator());
                        items.Add(Item("Make Active", () => { Active = c.Name; ShowState(); }));
                    }
                    var allow = Item(c.Commands ? "Allow Shell Commands" : "Allow Shell Commands…", () => ToggleCommands(c), c.Commands);
                    allow.ToolTipText = $"Whether {c.Name} can run something on this PC, in a PowerShell window.";
                    items.Add(allow);
                    items.Add(Item("Forget…", () => Forget(c.Name)));
                    items.Add(new ToolStripSeparator());
                    var row = Sub(c.Name, c.Name == active, items.ToArray());
                    Describe(row, c);
                    rows[c.Name] = row;
                    Add(row);
                }
            }
            else Add(Item("Not Paired Yet", null));
            Add(Item("Pair…", Pairing.Open));
            Line();
            Add(Item("Show Files", () => RefreshInbox(path => Open(path))), Item("Change Folder…", ChangeFolder));
            var replace = Item("Replace Existing Files", () => ReadReplacing(replacing ? "off" : "on"), replacing);
            replace.ToolTipText = "When a file with the same name arrives, the old one goes to the Recycle Bin. When this is off, the new one gets a number, like “report 2.pdf”.";
            Add(replace);
            if (active != null) Add(Sub("Drop Zone", false, DropZone.Edges.Select(e => (ToolStripItem)Item(e, () => { Zone.Edge = e; Zone.Preview(); }, e == Zone.Edge)).ToArray()));
            Add(Item("Sounds", () => { sounds.On = !sounds.On; sounds.Play("receive"); }, sounds.On)); // So you hear what you've switched on.
            Add(Item("Start with Windows", () => settings.StartsWithWindows = !settings.StartsWithWindows, settings.StartsWithWindows));
            Line();
            Add(updates.Checking ? Item("Checking for Updates", null) : Item("Check for Updates" + MenuLook.Gap + updates.Mine, CheckForUpdates));
            Add(Item("Exit", Application.Exit));
            Menu.ShowItemToolTips = true;
            Menu.ResumeLayout();
        }

        static void Open(string what) { try { Process.Start(what)?.Dispose(); } catch (System.ComponentModel.Win32Exception) { } }

        void ChooseFiles(string name)
        {
            using (var d = new OpenFileDialog { Multiselect = true, Title = "Send to " + name, DereferenceLinks = false })
                if (d.ShowDialog() == DialogResult.OK) Send(d.FileNames, name);
        }
        void ChooseFolder(string name) { if (Explorer.ChooseFolder("Send to " + name, "Send") is string path) Send(new[] { path }, name); }

        void ChangeFolder()
        {
            if (!(Explorer.ChooseFolder("Choose where files from your other computers go", "Save Here", inbox) is string path)) return;
            core.Run(new[] { "folder", "--", path }, (j, why) =>
            {
                if (why != null) { toast.Show("Couldn't change the folder", App.Sentence(why), problem: true); return; }
                inbox = path;
                toast.Show("Received files go to " + (Path.GetFileName(path) is string n && n != "" ? n : path), "Files you already have stay where they are.", seconds: 4);
            });
        }

        void ReadReplacing(string change = null) => core.Run(change == null ? new[] { "replace" } : new[] { "replace", change }, (j, why) =>
        {
            if (j?.Flag("on") is bool on) replacing = on;
            else if (change != null) toast.Show("Couldn't change that", why, problem: true);
        });

        /// <summary>Tests replace these, so nothing waits for an answer.</summary>
        public Func<string, string, string, bool> Confirm = Ask.Confirm;
        public Func<string, string, string> AskAddress = (name, now) => Ask.Words("Address for " + name,
            "On the same network, Fwoop finds it by itself. To reach it from anywhere else, enter its name or IP address, such as its Tailscale name. " + PairWindow.PortNote + (now == "" ? "" : " To stop using an address, leave this empty."), "Save", now, "mac.example.com");

        void ToggleCommands(Computers.One c)
        {
            if (!c.Commands && !Confirm($"Let {c.Name} run commands on this PC?", $"Whoever is using {c.Name} can then open a PowerShell window here and do anything you can do on this PC. Only allow this for a computer that nobody else uses.", "Allow")) return;
            core.Run(new[] { "commands", "--", c.Name, c.Commands ? "off" : "on" }, (j, why) =>
            {
                computers.Refresh();
                if (why != null) toast.Show("Couldn't change that", App.Sentence(why), problem: true);
                else if (c.Commands) toast.Show(c.Name + " can't run commands here now", "You can allow it again in the menu.");
                else toast.Show(c.Name + " can run commands here", $"On {c.Name}, choose Write, then Shell.");
            });
        }

        void Forget(string name)
        {
            if (Confirm($"Forget {name}?", "It won't be able to reach this PC until you pair again. Forget this PC there too.", "Forget")) core.Run(new[] { "forget", name }, (j, why) => computers.Refresh());
        }

        void EditAddress(Computers.One c)
        {
            var typed = AskAddress(c.Name, c.Address ?? "");
            if (typed == null || typed == (c.Address ?? "")) return;
            core.Run(new[] { "address", "--", c.Name, typed == "" ? "off" : typed }, (j, failed) =>
            {
                computers.Check(true);
                if (failed != null) toast.Show("Address not saved", App.Sentence(failed), problem: true, seconds: 10);
                else if (!(j.Text("address") is string at)) toast.Show("Address removed", $"Fwoop only looks for {c.Name} on this network now.");
                else if (j.Text("why") is string why) toast.Show("Saved, but it doesn't work right now", App.Sentence(why), problem: true, seconds: 12);
                else toast.Show($"{c.Name} answers at {at}", "Fwoop uses this when it isn't on the same network.");
            });
        }

        void CheckForUpdates() => updates.Check((newer, why) =>
        {
            if (why != null) toast.Show("Couldn't check for updates", why, problem: true, seconds: 10);
            else if (newer == null) toast.Show("Fwoop is up to date", updates.Mine + " is the newest version.");
            else if (Confirm($"Fwoop {newer} is available", $"You have {updates.Mine}. Download the new one, exit Fwoop and replace its folder. Your paired computers stay.", "Open Download Page")) Open(Updates.Page);
        });
    }
}
