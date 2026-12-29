using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Linq;
using System.Windows.Forms;

namespace Fwoop
{
    /// <summary>The icon by the clock: a leaning F cut from a sheet of paper. It's striped until a computer is paired, then
    /// solid. Speed lines stream off it while something is moving, and "!" means something's wrong.
    /// The shapes are the same as in MenuIcon.swift.</summary>
    sealed class TrayIcon
    {
        public enum Look { Alone, Paired, Moving, Problem }
        public const int Frames = 9;

        bool paired, problem, moving;
        public bool Paired { get => paired; set { paired = value; Update(); } }
        public bool Problem { get => problem; set { problem = value; Update(); } }
        public bool Moving { get => moving; set { moving = value; Update(); } }
        public Look Now { get; private set; } = Look.Alone;
        int frame;
        Timer timer;
        DateTime burstEnds;
        readonly Action<Icon> show;
        readonly Dictionary<(Look, int, bool), Icon> drawn = new Dictionary<(Look, int, bool), Icon>();

        public TrayIcon(Action<Icon> show) { this.show = show; Show(); }

        /// <summary>Streams for a moment, for things that arrive all at once.</summary>
        public void Burst(double seconds = 1) { burstEnds = DateTime.UtcNow.AddSeconds(seconds); Update(); }

        void Update()
        {
            bool busy = moving || burstEnds > DateTime.UtcNow;
            if (busy && timer == null)
            {
                frame = 0;
                timer = Ui.Every(0.1, () =>
                {
                    if (Win.Animations) frame = (frame + 1) % Frames;
                    Update();
                });
            }
            else if (!busy && timer != null)
            {
                timer.Dispose();
                timer = null;
            }
            var next = busy ? Look.Moving : problem ? Look.Problem : paired ? Look.Paired : Look.Alone;
            if (next == Now && !busy) return;
            Now = next;
            Show();
        }

        /// <summary>Also after the taskbar's color has changed.</summary>
        public void Show()
        {
            var which = (Now, Now == Look.Moving ? frame : 0, Theme.DarkTaskbar);
            if (!drawn.TryGetValue(which, out var icon))
            {
                using (var b = Draw(which.Item1, which.Item2, SystemInformation.SmallIconSize.Width, which.Item3 ? Color.White : Color.FromArgb(0x1B, 0x1B, 0x1B)))
                {
                    var handle = b.GetHicon();
                    using (var borrowed = Icon.FromHandle(handle)) drawn[which] = icon = (Icon)borrowed.Clone();
                    Win.DestroyIcon(handle); // The clone has its own.
                }
            }
            show(icon);
        }

        static readonly PointF[] letter = { P(4, 2), P(11, 2), P(14, 5), P(14, 7), P(7.5, 7), P(7.5, 9), P(12, 9), P(12, 12), P(7.5, 12), P(7.5, 16), P(4, 16) };
        static PointF P(double x, double y) => new PointF((float)x, (float)y);
        static GraphicsPath Shape(IEnumerable<PointF> points, double shift)
        {
            var p = new GraphicsPath();
            p.AddPolygon(points.Select(q => P(q.X + shift - q.Y * Math.Tan(10 * Math.PI / 180), q.Y)).ToArray()); // The lean.
            return p;
        }
        static GraphicsPath Bar(double x, double y, double right, double bottom, double shift) => Shape(new[] { P(x, y), P(right, y), P(right, bottom), P(x, bottom) }, shift);

        public static Bitmap Draw(Look look, int frame, int size, Color ink)
        {
            var b = new Bitmap(size, size);
            using (var g = Graphics.FromImage(b))
            using (var brush = new SolidBrush(ink))
            {
                g.SmoothingMode = SmoothingMode.AntiAlias;
                g.PixelOffsetMode = PixelOffsetMode.Half;
                // Drawn on an 18 by 18 grid. Icons here fill their space, so its margins are cut off.
                float scale = size / 16.4f;
                g.TranslateTransform(size / 2f, size / 2f);
                g.ScaleTransform(scale, scale);
                g.TranslateTransform(-8.6f, -9);
                void Fill(GraphicsPath p, Brush with) { using (p) g.FillPath(with, p); }
                switch (look)
                {
                    case Look.Paired: Fill(Shape(letter, 1.6), brush); break;
                    case Look.Alone:
                        // Thick stripes with thin gaps. Any thinner and it stops looking like an F at this size.
                        using (var f = Shape(letter, 1.6)) g.SetClip(f);
                        using (var pen = new Pen(ink, 1.9f))
                            for (int k = -8; k <= 8; k++)
                            {
                                float at = 9 + (float)(Math.Sqrt(0.5) * (0.3 + k * 2.7));
                                g.DrawLine(pen, at - 20, at + 20, at + 20, at - 20);
                            }
                        break;
                    case Look.Moving:
                        Fill(Shape(letter, 3.9), brush);
                        int i = 0;
                        foreach (var (x, y) in new[] { (2.5, 3.7), (1.0, 8.2), (3.0, 12.7) })
                        {
                            // Each line slides back and fades, a little out of step with the others.
                            double t = (frame + i++ * 3) % Frames / (double)Frames, slide = 0.9 - 1.6 * t;
                            using (var faint = new SolidBrush(Color.FromArgb((int)(255 * (0.3 + 0.7 * Math.Sin(t * Math.PI))), ink)))
                                Fill(Bar(x + slide, y, 5.2 + Math.Min(slide, 0.2), y + 1.6, 1.7), faint);
                        }
                        break;
                    case Look.Problem:
                        Fill(Shape(letter, 0.3), brush);
                        Fill(Bar(14.3, 9.2, 16.1, 13, 0.3), brush);
                        Fill(Bar(14.3, 14.2, 16.1, 16, 0.3), brush);
                        break;
                }
            }
            return b;
        }
    }
}
