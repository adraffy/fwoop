using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace Fwoop
{
    /// <summary>What's on its way to or from other computers. There's a line for each at the top of the menu, and the icon by
    /// the clock says how much is done when you point at it.</summary>
    sealed class Moves
    {
        public sealed class One
        {
            internal string What, Doing;
            internal long? Id;
            internal long Bytes, Total;
            public string Name { get; internal set; }
            public string Text
            {
                get
                {
                    var details = new[] { Doing, Bytes == 0 ? null : Amount(Bytes, Total) }.Where(s => s != null).ToArray();
                    return details.Length == 0 ? What : What + ": " + string.Join(", ", details);
                }
            }
        }

        readonly List<One> all = new List<One>();
        public IReadOnlyList<One> All => all;
        /// <summary>True if a line came or went, not just changed.</summary>
        public Action<bool> OnChange = lines => { };

        /// <param name="id">The core's number for something arriving.</param>
        public One Start(string what, long? id = null)
        {
            var one = new One { What = what, Id = id };
            all.Add(one);
            OnChange(true);
            return one;
        }
        public One Arriving(long id) => all.Find(m => m.Id == id);

        /// <summary>Takes a report from the core. Its last answer has no total, so that changes nothing.</summary>
        public void Update(One one, Json e)
        {
            switch (e.Event)
            {
                case "checking": one.Doing = "comparing"; break;
                case "waiting": case "receiving_paused": one.Doing = "reconnecting"; break;
                default:
                    if (!(e.Number("bytes") is long bytes) || !(e.Number("total") is long total)) return;
                    (one.Bytes, one.Total, one.Doing, one.Name) = (bytes, total, null, e.Text("name"));
                    break;
            }
            OnChange(false);
        }

        public void End(One one) { if (all.Remove(one)) OnChange(true); }
        /// <summary>For when the core has restarted, so nothing it was receiving will ever finish.</summary>
        public void EndArriving() { foreach (var m in all.Where(m => m.Id != null).ToArray()) End(m); }

        /// <summary>How much of everything is done, like "42%". Empty if there's nothing to say yet.</summary>
        public string Label
        {
            get
            {
                var known = all.Where(m => m.Bytes > 0).ToArray();
                if (known.Length == 0) return "";
                if (known.Any(m => m.Total <= 0)) return string.Join(" + ", known.Select(m => Size(m.Bytes)));
                // These come from another computer, so add them up in a way that can't overflow.
                return (int)Math.Min(100, 100 * known.Sum(m => (double)m.Bytes) / known.Sum(m => (double)m.Total)) + "%";
            }
        }

        /// <summary>"1.2 of 3.4 GB", "900 MB of 3.4 GB", or "1.2 GB" from an older copy that doesn't say the total.</summary>
        public static string Amount(long bytes, long total)
        {
            if (total <= 0) return Size(bytes);
            string[] a = Size(bytes).Split(' '), b = Size(total).Split(' ');
            return (a[1] == b[1] ? a[0] : Size(bytes)) + " of " + Size(total);
        }
        /// <summary>Counts in thousands, so both computers show the same numbers.</summary>
        public static string Size(long n)
        {
            if (n < 1000) return n + (n == 1 ? " byte" : " bytes");
            double d = n;
            int unit = -1;
            while (d >= 999.5 && unit < 4) { d /= 1000; unit++; }
            return d.ToString(unit > 0 && d < 99.95 ? "0.#" : "0", CultureInfo.CurrentCulture) + " " + new[] { "KB", "MB", "GB", "TB", "PB" }[unit];
        }
    }

    /// <summary>What's waiting for computers that are away. The core keeps the list and sends each thing when it can.</summary>
    sealed class Waiting
    {
        public sealed class One
        {
            public string Id, To, What;
            public string Title => "Waiting for " + To + ": " + (What.Length > 36 ? What.Substring(0, 20) + "…" + What.Substring(What.Length - 12) : What);
        }

        List<One> all = new List<One>();
        readonly Dictionary<string, Moves.One> going = new Dictionary<string, Moves.One>();
        readonly Moves moves;
        public Action OnChange = () => { };
        public Waiting(Moves moves) { this.moves = moves; }

        /// <summary>The ones that aren't being sent right now.</summary>
        public One[] Still => all.Where(o => !going.ContainsKey(o.Id)).ToArray();

        public void Take(Json e)
        {
            var before = string.Join("\n", Still.Select(o => o.Id));
            var id = e.Text("id") ?? "";
            switch (e.Event)
            {
                case "later":
                    all = e.Parts("items").Select(i => new One { Id = i.Text("id"), To = i.Text("to"), What = i.Text("what") }).Where(o => o.Id != null && o.To != null && o.What != null).ToList();
                    break;
                case "later_started": going[id] = moves.Start("Sending to " + (e.Text("to") ?? "another computer")); break;
                case "later_progress": if (going.TryGetValue(id, out var one) && e.Part("step") is Json step) moves.Update(one, step); break;
                default: // Paused or ended.
                    if (going.TryGetValue(id, out var gone)) { going.Remove(id); moves.End(gone); }
                    if (e.Event == "later_ended") all.RemoveAll(o => o.Id == id);
                    break;
            }
            if (string.Join("\n", Still.Select(o => o.Id)) != before) OnChange();
        }

        /// <summary>For when the core has restarted. It says again what's waiting.</summary>
        public void Stopped()
        {
            foreach (var m in going.Values) moves.End(m);
            going.Clear();
        }
    }
}
