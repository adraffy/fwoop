using System;
using System.Drawing;
using System.Windows.Forms;
using Microsoft.Win32;

namespace Fwoop
{
    /// <summary>Follows Windows' light and dark modes, which can differ for programs and for the taskbar.</summary>
    static class Theme
    {
        /// <summary>For tests and pictures.</summary>
        public static bool? Force;

        static int Read(string key, string name, int otherwise)
        {
            using (var k = Registry.CurrentUser.OpenSubKey(key)) return k?.GetValue(name) as int? ?? otherwise;
        }
        const string Personal = @"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
        public static bool Dark => Force ?? Read(Personal, "AppsUseLightTheme", 1) == 0;
        public static bool DarkTaskbar => Force ?? Read(Personal, "SystemUsesLightTheme", 0) == 0;
        static bool Contrast => SystemInformation.HighContrast;

        static Color Pick(Color contrast, int light, int dark) => Contrast ? contrast : Color.FromArgb(unchecked((int)0xFF000000) | (Dark ? dark : light));
        public static Color Back => Pick(SystemColors.Window, 0xF9F9F9, 0x2B2B2B);
        public static Color Field => Pick(SystemColors.Window, 0xFFFFFF, 0x1F1F1F);
        public static Color Text => Pick(SystemColors.WindowText, 0x1B1B1B, 0xF3F3F3);
        public static Color Dim => Pick(SystemColors.GrayText, 0x616161, 0xA8A8A8);
        public static Color Line => Pick(SystemColors.WindowText, 0xDCDCDC, 0x454545);
        public static Color Under => Pick(SystemColors.Highlight, 0xEAEAEA, 0x3D3D3D);
        public static Color UnderText => Contrast ? SystemColors.HighlightText : Text;
        public static Color Good => Pick(SystemColors.WindowText, 0x0F8A3C, 0x4CD071);
        public static Color Bad => Pick(SystemColors.WindowText, 0xC42B1C, 0xFF99A4);
        /// <summary>The color someone chose for Windows.</summary>
        public static Color Accent
        {
            get
            {
                if (Contrast) return SystemColors.Highlight;
                int c = Read(@"Software\Microsoft\Windows\DWM", "AccentColor", unchecked((int)0xFFD47800)); // Stored as alpha, blue, green, red.
                return Color.FromArgb(c & 0xFF, c >> 8 & 0xFF, c >> 16 & 0xFF);
            }
        }
        public static Color OnAccent => Contrast ? SystemColors.HighlightText : Accent.GetBrightness() > 0.65 ? Color.Black : Color.White;

        /// <summary>Goes in a control's Tag, if it has a color of its own that has to follow light and dark mode.</summary>
        public static Func<Color> Always(Func<Color> color) => color;
        /// <summary>Colors a window and everything in it.</summary>
        public static void Dress(Form f)
        {
            Win.DarkTitle(f.Handle, Dark && !Contrast);
            (f.BackColor, f.ForeColor) = (Back, Text);
            Dress(f.Controls);
        }
        static void Dress(Control.ControlCollection all)
        {
            foreach (Control c in all)
            {
                switch (c)
                {
                    case TextBox t:
                        (t.BackColor, t.ForeColor) = (Field, Text);
                        t.BorderStyle = BorderStyle.FixedSingle;
                        if (t.Multiline) Win.DarkBars(t.Handle, Dark && !Contrast);
                        break;
                    case Button b when Dark && !Contrast:
                        b.FlatStyle = FlatStyle.Flat;
                        (b.BackColor, b.ForeColor, b.FlatAppearance.BorderColor) = (Under, Text, Line);
                        break;
                    case Button b:
                        b.FlatStyle = FlatStyle.System;
                        break;
                    case ComboBox m when Dark && !Contrast:
                        m.FlatStyle = FlatStyle.Flat;
                        (m.BackColor, m.ForeColor) = (Under, Text);
                        break;
                    case LinkLabel l:
                        l.LinkColor = l.ActiveLinkColor = l.VisitedLinkColor = Dark ? Color.FromArgb(0x99, 0xCC, 0xFF) : Color.FromArgb(0x00, 0x5F, 0xB8);
                        break;
                }
                if (c.Tag is Func<Color> own) { if (c is Label) c.ForeColor = own(); else c.BackColor = own(); }
                Dress(c.Controls);
            }
        }
    }

    /// <summary>The menu's look: plain, roomy, and in Windows' own colors.</summary>
    sealed class MenuLook : ToolStripRenderer
    {
        /// <summary>Goes between an item's words and something small beside them, like a green dot.</summary>
        public const string Gap = "\u2003";
        public const string Dot = "●";

        static readonly Font small = Ui.Font(8);

        public static void Style(ToolStripDropDownMenu menu)
        {
            menu.Renderer = new MenuLook();
            menu.ShowImageMargin = false;
            menu.ShowCheckMargin = true;
            menu.Font = Ui.Font(9);
            menu.BackColor = Theme.Back;
            menu.Padding = new Padding(Ui.Px(2), Ui.Px(4), Ui.Px(2), Ui.Px(4));
            Win.Round(menu.Handle);
        }

        protected override void OnRenderToolStripBackground(ToolStripRenderEventArgs e) => e.Graphics.Clear(Theme.Back);
        protected override void OnRenderImageMargin(ToolStripRenderEventArgs e) { }
        protected override void OnRenderToolStripBorder(ToolStripRenderEventArgs e)
        {
            if (Win.Eleven) return;
            using (var pen = new Pen(Theme.Line)) e.Graphics.DrawRectangle(pen, 0, 0, e.ToolStrip.Width - 1, e.ToolStrip.Height - 1);
        }
        protected override void OnRenderMenuItemBackground(ToolStripItemRenderEventArgs e)
        {
            if (!e.Item.Selected || !e.Item.Enabled) return;
            using (var brush = new SolidBrush(Theme.Under)) e.Graphics.FillRectangle(brush, new Rectangle(Ui.Px(2), 0, e.Item.Width - Ui.Px(4), e.Item.Height));
        }
        protected override void OnRenderSeparator(ToolStripSeparatorRenderEventArgs e)
        {
            using (var pen = new Pen(Theme.Line)) e.Graphics.DrawLine(pen, Ui.Px(10), e.Item.Height / 2, e.Item.Width - Ui.Px(10), e.Item.Height / 2);
        }
        protected override void OnRenderItemCheck(ToolStripItemImageRenderEventArgs e)
        {
            var g = e.Graphics;
            g.SmoothingMode = System.Drawing.Drawing2D.SmoothingMode.AntiAlias;
            float x = e.ImageRectangle.X + e.ImageRectangle.Width / 2f, y = e.Item.Height / 2f, u = Ui.Px(100) / 100f;
            using (var pen = new Pen(Theme.Text, 1.5f * u)) g.DrawLines(pen, new[] { new PointF(x - 4.5f * u, y), new PointF(x - 1.5f * u, y + 3 * u), new PointF(x + 4.5f * u, y - 3.5f * u) });
        }
        protected override void OnRenderArrow(ToolStripArrowRenderEventArgs e)
        {
            var g = e.Graphics;
            g.SmoothingMode = System.Drawing.Drawing2D.SmoothingMode.AntiAlias;
            float x = e.ArrowRectangle.X + e.ArrowRectangle.Width / 2f, y = e.Item.Height / 2f, u = Ui.Px(100) / 100f;
            using (var pen = new Pen(Theme.Dim, 1.2f * u)) g.DrawLines(pen, new[] { new PointF(x - 2 * u, y - 4 * u), new PointF(x + 2 * u, y), new PointF(x - 2 * u, y + 4 * u) });
        }
        protected override void OnRenderItemText(ToolStripItemTextRenderEventArgs e)
        {
            var ink = !e.Item.Enabled || e.Text != e.Item.Text ? Theme.Dim : e.Item.Selected ? Theme.UnderText : Theme.Text; // The shortcut is dim too.
            int cut = e.Text.IndexOf(Gap, StringComparison.Ordinal);
            var words = cut < 0 ? e.Text : e.Text.Substring(0, cut);
            var r = e.TextRectangle;
            TextRenderer.DrawText(e.Graphics, words, e.TextFont, r, ink, e.TextFormat);
            if (cut < 0) return;
            var aside = e.Text.Substring(cut + Gap.Length);
            r.X += TextRenderer.MeasureText(e.Graphics, words, e.TextFont, r.Size, e.TextFormat).Width + Ui.Px(4);
            TextRenderer.DrawText(e.Graphics, aside, small, r, aside == Dot ? Theme.Good : Theme.Dim, e.TextFormat);
        }
    }
}
