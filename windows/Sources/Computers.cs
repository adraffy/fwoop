using System;
using System.Collections.Generic;
using System.Linq;

namespace Fwoop
{
    /// <summary>The computers this PC is paired with, and whether each one answers right now.</summary>
    sealed class Computers
    {
        public enum Status { Checking, Reachable, Away }
        public sealed class One
        {
            public string Name;
            /// <summary>Where it last answered on the local network, and what it's called there.</summary>
            public string Ip, Host;
            /// <summary>Where you said to look for it on other networks.</summary>
            public string Address;
            /// <summary>Whether it may run commands on this PC.</summary>
            public bool Commands;
        }

        readonly Core core;
        Dictionary<string, Status> status = new Dictionary<string, Status>();
        /// <summary>Where the ones that aren't on this network answered.</summary>
        Dictionary<string, string> elsewhere = new Dictionary<string, string>();
        bool checking, outdated;
        public One[] All { get; private set; } = new One[0];
        public IEnumerable<string> Names => All.Select(c => c.Name);
        /// <summary>Called when the list or a status changes, with whether it's the list.</summary>
        public Action<bool> OnChange = list => { };

        public Computers(Core core) { this.core = core; }

        /// <summary>Reads the list, which is quick.</summary>
        public void Refresh(Action then = null) { core.Run(new[] { "peers" }, (j, why) => { Take(j, false); then?.Invoke(); }); }

        /// <summary>Asks each one if it's there, which can take a few seconds. It also tells them how to get back to this PC.
        /// If the list changed during a check, that one's answer no longer counts, so it asks again.</summary>
        public void Check(bool changed = false)
        {
            if (checking)
            {
                if (changed) { outdated = true; Refresh(); }
                return;
            }
            (checking, outdated) = (true, false);
            Refresh(() => core.Run(new[] { "peers", "--check" }, (j, why) =>
            {
                checking = false;
                if (outdated) Check(); else Take(j, true);
            }));
        }

        void Take(Json j, bool isChecked)
        {
            if (j == null) return;
            var before = Names.ToArray();
            var list = j.Parts("peers").Where(p => p.Text("name") != null).ToArray();
            All = list.Select(p => new One { Name = p.Text("name"), Ip = p.Text("addr"), Host = p.Text("host"), Address = p.Text("address"), Commands = p.Flag("commands") == true }).ToArray();
            if (isChecked)
            {
                status = list.GroupBy(p => p.Text("name")).ToDictionary(g => g.Key, g => g.First().Text("via") != null ? Status.Reachable : Status.Away);
                elsewhere = list.Where(p => p.Text("via") == "address" && p.Text("at") != null).GroupBy(p => p.Text("name")).ToDictionary(g => g.Key, g => g.First().Text("at"));
            }
            OnChange(!before.SequenceEqual(Names));
        }

        public Status Of(One c) => status.TryGetValue(c.Name, out var s) ? s : Status.Checking;
        public string Describe(One c)
        {
            switch (Of(c))
            {
                case Status.Reachable: return "Reachable";
                case Status.Away: return "Offline";
                default: return "Checking…";
            }
        }

        /// <summary>Where it is, for finding out what's wrong. The local network always comes first.</summary>
        public string[] Routes(One c)
        {
            elsewhere.TryGetValue(c.Name, out var at);
            bool now = Of(c) != Status.Away && at == null;
            var local = c.Ip == null ? "Local network: not reached yet" : "Local network: " + (now ? "" : "last at ") + (c.Host == null ? c.Ip : c.Host + " (" + c.Ip + ")");
            // Somewhere it was found without being told, such as where it last connected from.
            return at == null || at == c.Address ? new[] { local } : new[] { local, "Reached at: " + at };
        }
    }
}
