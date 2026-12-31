using System;
using System.Drawing;
using System.Linq;
using System.Windows.Forms;

namespace Fwoop
{
    /// <summary>What Fwoop's ordinary windows have in common: one column, in Windows' colors.</summary>
    class Sheet : Form
    {
        protected const int Wide = 372;
        protected readonly TableLayoutPanel Column;

        protected Sheet(string title)
        {
            Text = title;
            Icon = App.Picture;
            AutoScaleMode = AutoScaleMode.None;
            Font = Ui.Font(9);
            FormBorderStyle = FormBorderStyle.FixedDialog;
            MaximizeBox = MinimizeBox = false;
            StartPosition = FormStartPosition.CenterScreen;
            Column = NewColumn();
            Column.Location = new Point(Ui.Px(20), Ui.Px(16));
            Controls.Add(Column);
        }
        protected static TableLayoutPanel NewColumn() => new TableLayoutPanel
        {
            ColumnCount = 1, AutoSize = true, AutoSizeMode = AutoSizeMode.GrowAndShrink, GrowStyle = TableLayoutPanelGrowStyle.AddRows, Margin = Padding.Empty,
        };
        /// <summary>The window is as big as its column.</summary>
        protected void Fit() => ClientSize = new Size(Ui.Px(Wide + 40), Column.PreferredSize.Height + Ui.Px(32));

        protected static T Add<T>(TableLayoutPanel to, T c, int below = 8) where T : Control
        {
            c.Margin = new Padding(0, 0, 0, Ui.Px(below));
            to.Controls.Add(c);
            return c;
        }
        /// <param name="lines">Leaves room for this many, so nothing jumps around when the words change.</param>
        protected static Label Words(string text, float size = 9, bool bold = false, bool dim = false, int lines = 0)
        {
            var l = new Label { Text = text, Font = Ui.Font(size, bold), UseMnemonic = false, AutoSize = lines == 0, MaximumSize = new Size(Ui.Px(Wide), 0) };
            if (dim) l.Tag = Theme.Always(() => Theme.Dim);
            if (lines > 0) { l.MaximumSize = Size.Empty; l.Size = new Size(Ui.Px(Wide), l.Font.Height * lines + 2); }
            return l;
        }
        protected static Button Push(string text, Action pressed)
        {
            var b = new Button { Text = text, AutoSize = true, MinimumSize = new Size(Ui.Px(84), Ui.Px(28)), Margin = Padding.Empty };
            b.Click += (s, e) => pressed();
            return b;
        }
        /// <summary>A box and a button on one line.</summary>
        protected static TableLayoutPanel Row(Control first, params Control[] rest)
        {
            var row = new TableLayoutPanel { ColumnCount = 1 + rest.Length, RowCount = 1, AutoSize = true, Width = Ui.Px(Wide), MinimumSize = new Size(Ui.Px(Wide), 0), Margin = Padding.Empty };
            row.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100));
            first.Margin = Padding.Empty;
            first.Anchor = AnchorStyles.Left | AnchorStyles.Right;
            row.Controls.Add(first, 0, 0);
            for (int i = 0; i < rest.Length; i++)
            {
                row.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
                rest[i].Margin = new Padding(Ui.Px(8), 0, 0, 0);
                rest[i].Anchor = AnchorStyles.Right;
                row.Controls.Add(rest[i], i + 1, 0);
            }
            return row;
        }
        /// <summary>Gray words inside an empty box.</summary>
        protected static void Hint(TextBox box, string words) => box.HandleCreated += (s, e) => Win.SendMessage(box.Handle, 0x1501, new IntPtr(1), words);

        /// <summary>Every time, because Windows may have gone from light to dark since the last one.</summary>
        protected override void OnVisibleChanged(EventArgs e) { if (Visible) Theme.Dress(this); base.OnVisibleChanged(e); }
        protected override bool ProcessCmdKey(ref Message m, Keys k)
        {
            if (k == Keys.Escape) { Close(); return true; }
            return base.ProcessCmdKey(ref m, k);
        }
        public void Forward() { Show(); if (WindowState == FormWindowState.Minimized) WindowState = FormWindowState.Normal; Activate(); Win.SetForegroundWindow(Handle); }
    }

    /// <summary>A question whose button says what it does, sometimes with a box to type in.</summary>
    sealed class Ask : Sheet
    {
        readonly TextBox box;
        Ask(string title, string text, string ok, string typed, string hint) : base("Fwoop")
        {
            Add(Column, Words(title, 11, true));
            Add(Column, Words(text), 14);
            if (typed != null)
            {
                box = Add(Column, new TextBox { Text = typed, Width = Ui.Px(Wide), Font = Ui.Font(10) }, 14);
                Hint(box, hint);
            }
            var yes = Push(ok, () => { DialogResult = DialogResult.OK; });
            var no = Push("Cancel", Close);
            Add(Column, Row(new Label(), yes, no), 0);
            AcceptButton = yes;
            Fit();
        }
        protected override void OnShown(EventArgs e) { base.OnShown(e); Win.SetForegroundWindow(Handle); }

        public static bool Confirm(string title, string text, string ok)
        {
            using (var a = new Ask(title, text, ok, null, null)) return a.ShowDialog() == DialogResult.OK;
        }
        /// <summary>Null if it's cancelled.</summary>
        public static string Words(string title, string text, string ok, string typed, string hint)
        {
            using (var a = new Ask(title, text, ok, typed, hint)) return a.ShowDialog() == DialogResult.OK ? a.box.Text.Trim() : null;
        }
    }

    /// <summary>Shows this PC's code and takes the other computer's, whichever you'd rather do. It stays open and says what it's
    /// waiting for until there's a result, and only closes itself after a success.</summary>
    sealed class PairWindow : Sheet
    {
        /// <summary>The same as PORT in lan.rs.</summary>
        public const int Port = 47801;
        public static readonly string PortNote = $"Fwoop uses TCP port {Port} there. Add a different one, like name:5000, only if you've set one up.";

        /// <summary>Called with the new computer's name.</summary>
        public Action<string> OnPaired = name => { };
        /// <summary>Called with the reason, each time a code runs out or an attempt fails.</summary>
        public Action<string> OnFailed = why => { };
        public double CloseAfter = 2.5;

        readonly Core core;
        public readonly Label Code, Waiting, Progress, Result;
        public readonly TextBox Entry, Address;
        readonly Button copy, pair;
        readonly LinkLabel elsewhere;
        readonly TableLayoutPanel done;
        System.Diagnostics.Process showing, entering;
        DateTime? runsOut;
        Timer timer;
        string note = "";
        bool away;
        public bool Paired { get; private set; }

        public PairWindow(Core core) : base("Pair")
        {
            this.core = core;
            Add(Column, Words("Enter this code on the other computer", 9.5f, true), 4);
            Code = new Label { Font = Ui.Mono(24, true), AutoSize = true, UseMnemonic = false, Tag = Theme.Always(() => runsOut == null ? Theme.Dim : Theme.Text) };
            copy = Push("Copy", CopyPressed);
            Add(Column, Row(Code, copy), 4);
            Waiting = Add(Column, Words("", 8.5f, dim: true, lines: 2));
            Add(Column, Words($"On the other computer, open Fwoop, choose Pair, and enter this code. On another network, it also needs this PC's address, and has to be able to reach TCP port {Port} on it.", 8.5f, dim: true), 14);
            Add(Column, new Panel { Size = new Size(Ui.Px(Wide), 1), Tag = Theme.Always(() => Theme.Line) }, 14);
            Add(Column, Words("Or enter the code it's showing", 9.5f, true));
            Entry = new TextBox { Font = Ui.Mono(12), CharacterCasing = CharacterCasing.Upper };
            Hint(Entry, "7K2QF-M9XRD");
            pair = Push("Pair", Pair);
            Add(Column, Row(Entry, pair));
            Address = Add(Column, new TextBox { Width = Ui.Px(Wide), Font = Ui.Font(10) });
            Hint(Address, "Its name or IP address, like mac.example.com");
            Progress = Add(Column, Words("", 8.5f, dim: true, lines: 4));
            elsewhere = Add(Column, new LinkLabel { AutoSize = true, Font = Ui.Font(8.5f), LinkBehavior = LinkBehavior.HoverUnderline }, 0);
            elsewhere.LinkClicked += (s, e) => { Away = !away; };
            AcceptButton = pair;
            away = true;
            Fit(); // With everything showing, so it can be the same size in every state.

            done = NewColumn();
            done.Visible = false;
            done.Controls.Add(new Label { Text = "✓", Font = Ui.Font(36), Tag = Theme.Always(() => Theme.Good), AutoSize = true, Anchor = AnchorStyles.None });
            Result = Words("", 13, true);
            Result.Anchor = AnchorStyles.None;
            done.Controls.Add(Result);
            var next = Words("Drag a file to the drop zone at the screen edge, or copy on the other computer and press Win+Alt+V here.", 9, dim: true);
            (next.TextAlign, next.Anchor, next.Margin) = (ContentAlignment.TopCenter, AnchorStyles.None, new Padding(0, Ui.Px(8), 0, 0));
            done.Controls.Add(next);
            Controls.Add(done);
            Away = false;
        }

        /// <summary>The other computer is on another network, so it needs an address.</summary>
        bool Away
        {
            set
            {
                away = Address.Visible = value;
                elsewhere.Text = value ? "It's on this network" : "It's on another network";
                Say(Progress, value ? PortNote : "");
                (value && Entry.Text != "" ? Address : Entry).Focus();
            }
        }

        public void Open()
        {
            if (!Visible) Begin();
            Forward();
            Entry.Focus();
        }

        /// <summary>Starts fresh with a new code.</summary>
        public void Begin()
        {
            Stop();
            Paired = false;
            Away = false;
            Entry.Text = Address.Text = "";
            Column.Visible = true;
            done.Visible = false;
            NewCode();
        }

        /// <summary>Ends the code and any attempt. Closing the window or quitting does this too.</summary>
        public void Stop()
        {
            timer?.Dispose();
            var both = new[] { showing, entering };
            (showing, entering, timer, runsOut) = (null, null, null, null);
            foreach (var p in both) Core.Kill(p);
            Busy(false);
        }

        /// <summary>Closing only hides it, so it can be opened again.</summary>
        protected override void OnFormClosing(FormClosingEventArgs e)
        {
            Stop();
            if (e.CloseReason == CloseReason.UserClosing) { e.Cancel = true; Hide(); }
            base.OnFormClosing(e);
        }

        void NewCode()
        {
            note = "";
            Code.Text = "·····-·····";
            Code.ForeColor = Theme.Dim;
            (copy.Text, copy.Enabled) = ("Copy", false);
            Say(Waiting, "Getting a code…");
            System.Diagnostics.Process mine = null;
            mine = core.Run(new[] { "pair" }, (j, why) =>
            {
                if (mine == null || showing != mine) return;
                timer?.Dispose();
                (showing, timer, runsOut) = (null, null, null);
                var name = Outcome(j, ref why);
                if (name != null) { Succeed(name); return; }
                Code.ForeColor = Theme.Dim;
                (copy.Text, copy.Enabled) = ("New Code", true);
                Say(Waiting, why, true);
                OnFailed(why);
            }, heard: e =>
            {
                if (mine == null || showing != mine) return;
                if (e.Event == "code")
                {
                    Code.Text = e.Text("code") ?? "";
                    Code.ForeColor = Theme.Text;
                    copy.Enabled = true;
                    runsOut = DateTime.UtcNow.AddSeconds(e.Number("seconds") ?? 180);
                    Tick();
                    timer = Ui.Every(1, Tick);
                }
                else if (e.Event == "wrong_code")
                {
                    var left = e.Number("left") ?? 0;
                    note = $"Someone entered a wrong code. {left} {(left == 1 ? "try" : "tries")} left.\n";
                    Tick();
                }
            });
            showing = mine;
        }

        void Tick()
        {
            if (!(runsOut is DateTime end)) return;
            int left = Math.Max(0, (int)Math.Ceiling((end - DateTime.UtcNow).TotalSeconds));
            Say(Waiting, $"{note}Waiting for the other computer… {left / 60}:{left % 60:00} left");
        }

        /// <summary>Tests replace it.</summary>
        public Clip Clip = new Clip();
        void CopyPressed()
        {
            if (showing == null) { NewCode(); return; }
            Clip.Write(Code.Text);
            copy.Text = "Copied";
            Ui.After(1.5, () => { if (copy.Text == "Copied") copy.Text = "Copy"; });
        }

        public void Pair()
        {
            string typed = Entry.Text.Trim(), place = away ? Address.Text.Trim() : "";
            if (entering != null || typed == "") return;
            if (away && place == "") { Address.Focus(); return; }
            string Plain(string s) => new string(s.ToUpperInvariant().Where(char.IsLetterOrDigit).ToArray());
            if (Plain(typed) == Plain(Code.Text)) { Say(Progress, "That's this computer's own code. Enter the one showing on the other computer.", true); return; }
            Busy(true);
            Say(Progress, away ? $"Connecting to {place}{(place.Contains(":") ? "" : " on port " + Port)}…" : "Looking for the other computer…");
            System.Diagnostics.Process mine = null;
            mine = core.Run(new[] { "pair" }.Concat(away ? new[] { "--at", place } : new string[0]).Concat(new[] { "--", typed }), (j, why) =>
            {
                if (mine == null || entering != mine) return;
                entering = null;
                Busy(false);
                var name = Outcome(j, ref why);
                if (name != null) { Succeed(name); return; }
                Say(Progress, why, true);
                Entry.Focus();
                OnFailed(why);
            });
            entering = mine;
            if (mine == null) Busy(false);
        }

        void Busy(bool on) => Entry.Enabled = pair.Enabled = Address.Enabled = elsewhere.Enabled = !on;

        /// <summary>The other computer's name. A stopped program's last word can be something other than a result, so check for one.</summary>
        static string Outcome(Json j, ref string why)
        {
            if (j?.Event == "paired" && j.Text("name") is string name) return name;
            why = App.Sentence(why ?? "Pairing stopped unexpectedly");
            return null;
        }

        void Succeed(string name)
        {
            if (Paired) return;
            Stop();
            Paired = true;
            Result.Text = "Paired with " + name;
            Column.Visible = false;
            done.Location = new Point((ClientSize.Width - done.PreferredSize.Width) / 2, (ClientSize.Height - done.PreferredSize.Height) / 2);
            done.Visible = true;
            OnPaired(name);
            Ui.After(CloseAfter, () => { if (Paired) Hide(); });
        }

        static void Say(Label l, string s, bool bad = false)
        {
            l.Text = s;
            l.ForeColor = bad ? Theme.Bad : Theme.Dim;
        }
    }

    /// <summary>For typing or pasting something to send.</summary>
    sealed class NoteWindow : Form
    {
        public enum Kind { Note, Clipboard, Command, Files }
        public sealed class Item { public Kind Kind; public string Text; public string[] Files; }

        /// <summary>Enter sends, Shift+Enter adds a line, and pasting a picture or files attaches them.</summary>
        sealed class Box : TextBox
        {
            public Action Send;
            public Func<bool> Attach;
            protected override bool ProcessCmdKey(ref Message m, Keys k)
            {
                if (k == Keys.Enter) { Send(); return true; }
                if ((k == (Keys.Control | Keys.V) || k == (Keys.Shift | Keys.Insert)) && Attach()) return true;
                if (k == (Keys.Control | Keys.A)) { SelectAll(); return true; } // Older .NET leaves this out.
                return base.ProcessCmdKey(ref m, k);
            }
        }

        public Func<string[]> Names = () => new string[0];
        public Action<string, Item> OnSend = (name, item) => { };
        public Clip Clip = new Clip();
        readonly Box box;
        readonly ComboBox who = new ComboBox { DropDownStyle = ComboBoxStyle.DropDownList, Width = Ui.Px(130) };
        readonly RadioButton file = new RadioButton { Text = "File", AutoSize = true, Checked = true }, clipboard = new RadioButton { Text = "Clipboard", AutoSize = true }, shell = new RadioButton { Text = "Shell", AutoSize = true };
        readonly Button send = new Button { Text = "Send", AutoSize = true, MinimumSize = new Size(Ui.Px(84), Ui.Px(28)), Anchor = AnchorStyles.Right };
        readonly ToolTip tips = new ToolTip();
        readonly Label hint = new Label { AutoEllipsis = true, Font = Ui.Font(8.5f), UseMnemonic = false, Dock = DockStyle.Fill, TextAlign = ContentAlignment.MiddleLeft };
        string[] attached = new string[0];
        bool quietly;

        public NoteWindow()
        {
            Text = "Fwoop";
            Icon = App.Picture;
            AutoScaleMode = AutoScaleMode.None;
            Font = Ui.Font(9);
            ClientSize = new Size(Ui.Px(460), Ui.Px(270));
            MinimumSize = new Size(Ui.Px(400), Ui.Px(230));
            MaximizeBox = MinimizeBox = ShowInTaskbar = false;
            StartPosition = FormStartPosition.CenterScreen;
            TopMost = true;
            Padding = new Padding(Ui.Px(14));

            // Often code, a command or a link. No limit on its length.
            box = new Box { Multiline = true, AcceptsReturn = true, ScrollBars = ScrollBars.Vertical, Font = Ui.Mono(10), Dock = DockStyle.Fill, MaxLength = 0, Send = Send, Attach = TryAttach };
            send.Click += (s, e) => Send();
            tips.SetToolTip(file, "It arrives as a text file.");
            tips.SetToolTip(clipboard, "It replaces what's on the clipboard there.");
            tips.SetToolTip(shell, "It runs in a new terminal window there, if that computer allows it.");
            shell.CheckedChanged += (s, e) => Explain();
            var bar = new TableLayoutPanel { ColumnCount = 6, RowCount = 1, AutoSize = true, Dock = DockStyle.Fill, Margin = Padding.Empty };
            foreach (var c in new Control[] { file, clipboard, shell, new Label { Width = 1 }, who, send })
            {
                bar.ColumnStyles.Add(c is Label ? new ColumnStyle(SizeType.Percent, 100) : new ColumnStyle(SizeType.AutoSize));
                c.Anchor = AnchorStyles.Left;
                bar.Controls.Add(c);
            }
            var all = new TableLayoutPanel { ColumnCount = 1, RowCount = 3, Dock = DockStyle.Fill, Margin = Padding.Empty };
            all.RowStyles.Add(new RowStyle(SizeType.Percent, 100));
            all.RowStyles.Add(new RowStyle(SizeType.Absolute, Ui.Px(26)));
            all.RowStyles.Add(new RowStyle(SizeType.AutoSize));
            all.Controls.Add(box);
            all.Controls.Add(hint);
            all.Controls.Add(bar);
            Controls.Add(all);
            Reset();
        }

        void Reset()
        {
            box.Text = "";
            attached = new string[0];
            file.Enabled = clipboard.Enabled = shell.Enabled = true;
            // Shell doesn't stay chosen, so the next thing you write isn't run by mistake.
            if (Way == Kind.Command) Way = Kind.Note;
            Explain();
        }

        /// <summary>Says what Enter does now.</summary>
        void Explain()
        {
            send.Text = Way == Kind.Command ? "Run" : "Send";
            hint.Text = Way == Kind.Command ? "Enter runs it there. Shift+Enter adds a line." : "Enter sends. Shift+Enter adds a line.";
        }

        public string Draft { get => box.Text.Replace("\r\n", "\n"); set => box.Text = value.Replace("\r\n", "\n").Replace("\n", "\r\n"); }
        public string Hint => hint.Text;
        public string Does => send.Text;
        /// <summary>Where what you wrote goes.</summary>
        public Kind Way
        {
            get => shell.Checked ? Kind.Command : clipboard.Checked ? Kind.Clipboard : Kind.Note;
            set => (value == Kind.Command ? shell : value == Kind.Clipboard ? clipboard : file).Checked = true;
        }
        public string Chosen => who.SelectedItem as string;

        bool TryAttach()
        {
            if (!Clip.Read().TryGetValue("files", out var files)) return false;
            Attach((string[])files);
            return true;
        }
        public void Attach(string[] files)
        {
            attached = files;
            file.Checked = true;
            file.Enabled = clipboard.Enabled = shell.Enabled = false;
            hint.Text = "Ready to send: " + System.IO.Path.GetFileName(files[0].TrimEnd('\\')) + (files.Length == 1 ? "" : $" and {files.Length - 1} more");
        }

        void Choose(string name)
        {
            who.Items.Clear();
            who.Items.AddRange(Names());
            if (name != null && who.Items.Contains(name)) who.SelectedItem = name;
            else if (who.Items.Count > 0) who.SelectedIndex = 0;
            who.Visible = who.Items.Count > 1;
        }

        public void Open(string name)
        {
            Choose(name);
            hint.ForeColor = Theme.Dim;
            Show();
            Theme.Dress(this);
            Activate();
            Win.SetForegroundWindow(Handle);
            box.Focus();
        }

        /// <summary>Puts back something that didn't send, so nothing you wrote is lost. Shows the window without taking you
        /// away from what you're doing now.</summary>
        public void GiveBack(Item what, string name, string why = null)
        {
            bool empty = box.Text == "" && attached.Length == 0;
            if (what.Kind == Kind.Files)
            {
                if (!empty) return;
                Attach(what.Files);
            }
            else
            {
                // With something else already here, what isn't a command must never end up being run.
                if (empty) Way = what.Kind; else if (Way == Kind.Command && what.Kind != Kind.Command) Way = Kind.Note;
                Draft = box.Text == "" ? what.Text : what.Text + "\n\n" + Draft;
            }
            Choose(name);
            hint.Text = why ?? (what.Kind != Kind.Command ? "Send failed. Enter tries again." : Way == Kind.Command ? "It may not have run. Enter tries again." : "It may not have run.");
            hint.ForeColor = Theme.Dim;
            if (Visible) return;
            quietly = true;
            Show();
            quietly = false;
            Theme.Dress(this);
        }
        protected override bool ShowWithoutActivation => quietly;

        public void Send()
        {
            if (!(Chosen is string name)) return;
            var item = attached.Length > 0 ? new Item { Kind = Kind.Files, Files = attached }
                : Draft.Trim() == "" ? null : new Item { Kind = Way, Text = Draft };
            if (item == null) return;
            Reset();
            Hide();
            OnSend(name, item);
        }

        protected override bool ProcessCmdKey(ref Message m, Keys k)
        {
            if (k == Keys.Escape) { Close(); return true; }
            return base.ProcessCmdKey(ref m, k);
        }
        /// <summary>Closing only hides it, and what you wrote is still there next time.</summary>
        protected override void OnFormClosing(FormClosingEventArgs e)
        {
            if (e.CloseReason == CloseReason.UserClosing) { e.Cancel = true; Hide(); }
            base.OnFormClosing(e);
        }
    }
}
