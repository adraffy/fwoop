using System;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Windows.Forms;

namespace Fwoop
{
    /// <summary>A window that never takes you away from what you're doing.</summary>
    class Quiet : Form
    {
        protected Quiet()
        {
            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            StartPosition = FormStartPosition.Manual;
            AutoScaleMode = AutoScaleMode.None;
            DoubleBuffered = true;
        }
        protected override bool ShowWithoutActivation => true;
        protected override CreateParams CreateParams
        {
            get
            {
                var p = base.CreateParams;
                p.ExStyle |= 0x08000000 | 0x80 | 0x8; // Never active, not in Alt+Tab, and on top.
                if (!Win.Eleven) p.ClassStyle |= 0x20000; // A shadow, which Windows 11 adds itself.
                return p;
            }
        }
        protected override void OnHandleCreated(EventArgs e) { base.OnHandleCreated(e); Win.Round(Handle); }
        protected void Border(Graphics g)
        {
            if (Win.Eleven) return;
            using (var pen = new Pen(Theme.Line)) g.DrawRectangle(pen, 0, 0, Width - 1, Height - 1);
        }
    }

    /// <summary>A small message in the corner, with Fwoop's icon so it's clear who it's from. When files arrive it shows theirs
    /// instead, and you can drag them straight out of it.</summary>
    class Toast
    {
        sealed class Note : Quiet
        {
            readonly string title, detail;
            readonly string[] files;
            readonly bool problem;
            readonly Icon icon;
            Point? pressed;

            public Note(string title, string detail, string[] files, bool problem)
            {
                (this.title, this.detail, this.files, this.problem) = (title, detail, files, problem);
                icon = files.Length > 0 ? Explorer.IconOf(files[0]) : null;
                Text = title;
                AccessibleDescription = detail;
                Size = new Size(Ui.Px(340), Ui.Px(72));
                BackColor = Theme.Back;
            }
            protected override void Dispose(bool all) { if (all) icon?.Dispose(); base.Dispose(all); }

            protected override void OnPaint(PaintEventArgs e)
            {
                var g = e.Graphics;
                g.SmoothingMode = SmoothingMode.AntiAlias;
                g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                var at = new Rectangle(Ui.Px(14), Ui.Px(18), Ui.Px(36), Ui.Px(36));
                if (icon != null) using (var b = icon.ToBitmap()) g.DrawImage(b, at); else g.DrawImage(App.Logo, at);
                if (problem)
                {
                    float x = Ui.Px(35), y = Ui.Px(38), w = Ui.Px(20);
                    using (var yellow = new SolidBrush(Color.FromArgb(0xFF, 0xCC, 0x00))) using (var edge = new Pen(yellow, w / 8) { LineJoin = LineJoin.Round })
                    {
                        var triangle = new[] { new PointF(x + w / 2, y + w * 0.12f), new PointF(x + w * 0.94f, y + w * 0.86f), new PointF(x + w * 0.06f, y + w * 0.86f) };
                        g.FillPolygon(yellow, triangle);
                        g.DrawPolygon(edge, triangle);
                        g.FillRectangle(Brushes.Black, x + w * 0.44f, y + w * 0.34f, w * 0.12f, w * 0.28f);
                        g.FillRectangle(Brushes.Black, x + w * 0.44f, y + w * 0.69f, w * 0.12f, w * 0.12f);
                    }
                }
                int left = Ui.Px(64), width = Width - left - Ui.Px(12);
                const TextFormatFlags plain = TextFormatFlags.NoPrefix | TextFormatFlags.NoPadding;
                using (var bold = Ui.Font(9.5f, true)) using (var small = Ui.Font(8.5f))
                {
                    TextRenderer.DrawText(g, title, bold, new Rectangle(left, Ui.Px(9), width, Ui.Px(20)), Theme.Text, plain | TextFormatFlags.PathEllipsis | TextFormatFlags.SingleLine);
                    TextRenderer.DrawText(g, detail, small, new Rectangle(left, Ui.Px(29), width, Ui.Px(36)), Theme.Dim, plain | TextFormatFlags.WordBreak | TextFormatFlags.EndEllipsis | TextFormatFlags.TextBoxControl);
                }
                Border(g);
            }

            protected override void OnMouseDown(MouseEventArgs e) => pressed = e.Location;
            protected override void OnMouseMove(MouseEventArgs e)
            {
                if (pressed is Point p && files.Length > 0 && (Math.Abs(e.X - p.X) > SystemInformation.DragSize.Width || Math.Abs(e.Y - p.Y) > SystemInformation.DragSize.Height))
                {
                    pressed = null;
                    if (DoDragDrop(new DataObject(DataFormats.FileDrop, files), DragDropEffects.Copy | DragDropEffects.Move) != DragDropEffects.None) Close();
                }
            }
            protected override void OnMouseUp(MouseEventArgs e)
            {
                if (pressed == null) return;
                Close();
                if (files.Length > 0) Explorer.Select(files);
            }
        }

        Form now;
        Timer hide;

        public virtual void Show(string title, string detail, string[] files = null, bool problem = false, double seconds = 6)
        {
            hide?.Dispose();
            now?.Close();
            var n = new Note(title, detail, files ?? new string[0], problem);
            now = n;
            var area = Screen.PrimaryScreen.WorkingArea;
            n.Location = new Point(area.Right - n.Width - Ui.Px(12), area.Bottom - n.Height - Ui.Px(12));
            n.FormClosed += (s, e) => n.Dispose();
            n.Show();
            hide = Ui.After(seconds, () => { if (!n.IsDisposed) n.Close(); });
        }
    }
}
