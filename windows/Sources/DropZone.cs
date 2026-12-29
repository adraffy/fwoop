using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Linq;
using System.Windows.Forms;

namespace Fwoop
{
    /// <summary>One computer you can drop files on.</summary>
    sealed class Tile : Quiet
    {
        readonly string name;
        readonly Action<string[]> dropped;
        bool hot;

        public Tile(string name, Action<string[]> dropped)
        {
            (this.name, this.dropped) = (name, dropped);
            Text = "Send to " + name;
            Size = new Size(Ui.Px(DropZone.Wide), Ui.Px(DropZone.High));
            AllowDrop = true;
        }

        void Heat(bool on) { hot = on; Invalidate(); }
        protected override void OnDragEnter(DragEventArgs e)
        {
            if (!e.Data.GetDataPresent(DataFormats.FileDrop) || (e.AllowedEffect & (DragDropEffects.Copy | DragDropEffects.Link)) == 0) return;
            e.Effect = (e.AllowedEffect & DragDropEffects.Copy) != 0 ? DragDropEffects.Copy : DragDropEffects.Link;
            Heat(true);
        }
        protected override void OnDragLeave(EventArgs e) => Heat(false);
        protected override void OnDragDrop(DragEventArgs e)
        {
            Heat(false);
            // Later, so the program it came from isn't kept waiting.
            if (e.Data.GetData(DataFormats.FileDrop) is string[] files && files.Length > 0) Ui.Run(() => dropped(files));
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            var g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.Clear(hot ? Theme.Accent : Theme.Back);
            var ink = hot ? Theme.OnAccent : Theme.Text;
            float x = Width / 2f, u = Ui.Px(100) / 100f, y = 38 * u;
            using (var pen = new Pen(ink, 2 * u) { StartCap = LineCap.Round, EndCap = LineCap.Round, LineJoin = LineJoin.Round })
            {
                if (hot)
                {
                    g.DrawLine(pen, x, y - 13 * u, x, y + 9 * u);
                    g.DrawLines(pen, new[] { new PointF(x - 8 * u, y + 1 * u), new PointF(x, y + 9 * u), new PointF(x + 8 * u, y + 1 * u) });
                    g.DrawLine(pen, x - 13 * u, y + 16 * u, x + 13 * u, y + 16 * u);
                }
                else // A laptop.
                {
                    g.DrawRectangle(pen, x - 14 * u, y - 11 * u, 28 * u, 19 * u);
                    g.DrawLine(pen, x - 20 * u, y + 13 * u, x + 20 * u, y + 13 * u);
                }
            }
            using (var f = Ui.Font(9.5f)) TextRenderer.DrawText(g, name, f, new Rectangle(Ui.Px(8), Ui.Px(66), Width - Ui.Px(16), Ui.Px(22)), ink, TextFormatFlags.HorizontalCenter | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix | TextFormatFlags.SingleLine);
            Border(g);
        }
    }

    /// <summary>Shows a tile per computer at the edge of the screen, only while something is being dragged.</summary>
    sealed class DropZone
    {
        public const int Wide = 124, High = 96, Space = 8;
        public static readonly string[] Edges = { "Left", "Right", "Top", "Bottom" };

        readonly Settings settings;
        public Func<IEnumerable<string>> Names = () => new string[0];
        public Action<string, string[]> OnDrop = (name, files) => { };
        Win.WinEvent heard; // Kept, because Windows has the only other reference to it.
        Timer watching;
        Tile[] tiles = new Tile[0];
        public IReadOnlyList<Form> Showing => tiles;

        public DropZone(Settings settings) { this.settings = settings; }

        /// <summary>Which edge they appear at. Remembered.</summary>
        public string Edge
        {
            get => Edges.Contains(settings.Get("DropZone")) ? settings.Get("DropZone") : "Right";
            set => settings.Set("DropZone", value);
        }

        /// <summary>Windows doesn't say when a drag starts, but it makes a small window for the picture that follows the pointer.
        /// Hearing about that costs nothing while nobody is dragging.</summary>
        public void Start()
        {
            heard = (hook, kind, window, thing, child, thread, time) =>
            {
                if (thing == 0 && kind != 0x8001 && Win.ClassOf(window) == "SysDragImage") Began();
            };
            Win.Listen(0x8000, 0x8002, heard); // Made, gone or shown.
        }

        void Began()
        {
            if (watching != null || !Win.Dragging) return;
            // From Explorer it's sure to be files. Anything else could be text or a picture, so those have to come close first.
            bool files = Explorer.Is(Win.GetForegroundWindow());
            watching = Ui.Every(0.05, () =>
            {
                if (!Win.Dragging)
                {
                    watching.Dispose();
                    watching = null;
                    Hide(0.4); // Gives a drop a moment to land before the tile goes away.
                }
                else if (tiles.Length == 0 && (files || Near(Cursor.Position))) Show();
            });
        }

        bool Near(Point at)
        {
            var screen = Screen.FromPoint(at).Bounds;
            switch (Edge)
            {
                case "Left": return at.X < screen.Left + screen.Width / 6;
                case "Top": return at.Y < screen.Top + screen.Height / 6;
                case "Bottom": return at.Y > screen.Bottom - screen.Height / 6;
                default: return at.X > screen.Right - screen.Width / 6;
            }
        }

        /// <summary>Where tiles go: the middle of the edge, clear of the taskbar.</summary>
        public static Point[] Places(int count, string edge, Rectangle area, Size tile, int space)
        {
            bool across = edge == "Top" || edge == "Bottom"; // Along the top or bottom, they go side by side.
            int step = (across ? tile.Width : tile.Height) + space, length = step * count - space;
            int x = edge == "Left" ? area.Left + space : area.Right - tile.Width - space, y = edge == "Top" ? area.Top + space : area.Bottom - tile.Height - space;
            return Enumerable.Range(0, count).Select(i => across ? new Point(area.Left + (area.Width - length) / 2 + step * i, y) : new Point(x, area.Top + (area.Height - length) / 2 + step * i)).ToArray();
        }

        public void Show()
        {
            Clear();
            var names = Names().ToArray();
            var places = Places(names.Length, Edge, Screen.FromPoint(Cursor.Position).WorkingArea, new Size(Ui.Px(Wide), Ui.Px(High)), Ui.Px(Space));
            tiles = names.Select((n, i) => new Tile(n, files => OnDrop(n, files)) { Location = places[i] }).ToArray();
            foreach (var t in tiles) t.Show();
        }
        void Hide(double seconds)
        {
            var these = tiles;
            Ui.After(seconds, () => { if (tiles == these) Clear(); });
        }
        void Clear()
        {
            foreach (var t in tiles) { t.Close(); t.Dispose(); }
            tiles = new Tile[0];
        }
        /// <summary>Shows them for a moment without a drag, so you can see where they'll be.</summary>
        public void Preview() { Show(); Hide(1.5); }
    }
}
