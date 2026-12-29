using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text;
using System.Threading;

namespace Fwoop
{
    /// <summary>Talks to the Rust program in the cli folder. Networking, encryption and files live there; this side only
    /// starts it and passes JSON lines back and forth.</summary>
    sealed class Core
    {
        readonly string helper;
        readonly Dictionary<string, string> environment;
        Process server;
        bool stopping;
        public Action<Json> OnEvent = e => { };

        public Core(string helper, Dictionary<string, string> environment = null)
        {
            this.helper = helper;
            this.environment = environment ?? new Dictionary<string, string>();
        }

        /// <summary>Quotes one argument the way every ordinary Windows program expects.</summary>
        public static string Quote(string s)
        {
            if (s.Length > 0 && s.IndexOfAny(new[] { ' ', '\t', '\n', '\v', '"' }) < 0) return s;
            var o = new StringBuilder("\"");
            int slashes = 0;
            foreach (char c in s)
            {
                if (c == '\\') { slashes++; continue; }
                // Backslashes only mean something special in front of a quote.
                o.Append('\\', c == '"' ? slashes * 2 + 1 : slashes).Append(c);
                slashes = 0;
            }
            return o.Append('\\', slashes * 2).Append('"').ToString();
        }

        Process Launch(IEnumerable<string> args, Action<Json> line, Action exit)
        {
            var p = new Process
            {
                StartInfo = new ProcessStartInfo(helper, string.Join(" ", args.Select(Quote)))
                {
                    UseShellExecute = false, CreateNoWindow = true, RedirectStandardInput = true,
                    RedirectStandardOutput = true, StandardOutputEncoding = new UTF8Encoding(false),
                }
            };
            foreach (var e in environment) p.StartInfo.EnvironmentVariables[e.Key] = e.Value;
            p.Start();
            new Thread(() =>
            {
                string s;
                while ((s = p.StandardOutput.ReadLine()) != null)
                {
                    var j = Json.Read(s);
                    if (j != null) Ui.Run(() => line(j));
                }
                p.WaitForExit();
                Ui.Run(exit);
            }) { IsBackground = true }.Start();
            return p;
        }

        /// <summary>Straight to the pipe, because the usual way would use an older encoding.</summary>
        static void Send(Process p, string s, bool last)
        {
            try
            {
                var bytes = Encoding.UTF8.GetBytes(s);
                var pipe = p.StandardInput.BaseStream;
                pipe.Write(bytes, 0, bytes.Length);
                pipe.Flush();
                if (last) pipe.Close();
            }
            catch (IOException) { } // It has stopped, which gets reported anyway.
            catch (ObjectDisposedException) { }
        }

        /// <summary>Keeps this PC reachable. Restarts itself if it ever stops.</summary>
        public void Start(string name)
        {
            stopping = false;
            try
            {
                server = Launch(new[] { "serve", "--app", "--name", name }, e => OnEvent(e), () =>
                {
                    if (!stopping) Ui.After(3, () => { if (!stopping) Start(name); });
                });
            }
            catch (Win32Exception e)
            {
                OnEvent(Json.Read(Json.Write(new Dictionary<string, object> { ["event"] = "problem", ["message"] = "Fwoop couldn't start: " + e.Message })));
            }
        }

        public void Stop()
        {
            stopping = true;
            if (server != null) Send(server, "", true);
            server = null;
        }

        public void Reply(Dictionary<string, object> answer) { if (server != null) Send(server, Json.Write(answer) + "\n", false); }

        /// <summary>Runs one command, such as sending a file. "--json" goes first, since anything after "--" is a file name.
        /// <paramref name="done"/> gets its last answer, or why it failed.</summary>
        public Process Run(IEnumerable<string> args, Action<Json, string> done, string input = null, Action<Json> heard = null)
        {
            Json last = null;
            try
            {
                var p = Launch(args.Take(1).Concat(new[] { "--json" }).Concat(args.Skip(1)), e => { last = e; heard?.Invoke(e); }, () =>
                {
                    // If the last thing it said is how far it got, it never finished.
                    if (last == null || new[] { "error", "progress", "checking", "waiting" }.Contains(last.Event))
                        done(null, last?.Text("message") ?? "Fwoop stopped unexpectedly");
                    else done(last, null);
                });
                ThreadPool.QueueUserWorkItem(_ => Send(p, input ?? "", true));
                return p;
            }
            catch (Win32Exception e)
            {
                done(null, e.Message);
                return null;
            }
        }

        public static void Kill(Process p)
        {
            try { p?.Kill(); }
            catch (InvalidOperationException) { } // Already gone.
            catch (Win32Exception) { }
        }
    }
}
