using System;
using System.IO;
using System.Linq;
using System.Media;
using System.Net;
using Microsoft.Win32;

namespace Fwoop
{
    /// <summary>What the app remembers. Everything else is in the core's folder.</summary>
    sealed class Settings
    {
        readonly string key;
        /// <param name="key">Tests use their own.</param>
        public Settings(string key = @"Software\Fwoop") { this.key = key; }
        public string Get(string name) { using (var k = Registry.CurrentUser.OpenSubKey(key)) return k?.GetValue(name) as string; }
        public void Set(string name, string value) { using (var k = Registry.CurrentUser.CreateSubKey(key)) k.SetValue(name, value ?? ""); }

        const string Run = @"Software\Microsoft\Windows\CurrentVersion\Run";
        /// <summary>Quietly, so the pairing window doesn't open each time you sign in.</summary>
        static string Command => "\"" + System.Windows.Forms.Application.ExecutablePath + "\" --quiet";
        public bool StartsWithWindows
        {
            // Only this copy counts, so turning it on again fixes a Fwoop that has moved.
            get { using (var k = Registry.CurrentUser.OpenSubKey(Run)) return k?.GetValue("Fwoop") as string == Command; }
            set { using (var k = Registry.CurrentUser.CreateSubKey(Run)) if (value) k.SetValue("Fwoop", Command); else k.DeleteValue("Fwoop", false); }
        }
    }

    /// <summary>Plays the fwoop: up when something has been sent, down when something lands here.</summary>
    class Sounds
    {
        readonly Settings settings;
        public Sounds(Settings settings) { this.settings = settings; }
        public bool On { get => settings.Get("Sounds") != "off"; set => settings.Set("Sounds", value ? "on" : "off"); }
        public void Play(string which) { if (On) Start(which); }
        /// <summary>Tests replace it.</summary>
        protected virtual void Start(string which)
        {
            try { new SoundPlayer(typeof(Sounds).Assembly.GetManifestResourceStream(which + ".wav")).Play(); }
            catch (InvalidOperationException) { } // Nothing depends on hearing it.
        }
    }

    /// <summary>Asks GitHub for the newest version, and only when you choose Check for Updates. Nothing else in Fwoop contacts
    /// the internet. It doesn't download anything: that's for you to do, on the release's page.</summary>
    class Updates
    {
        /// <summary>Fixed, so nothing in the answer can send you somewhere else.</summary>
        public const string Page = "https://github.com/adraffy/fwoop/releases/latest";
        const string Question = "https://api.github.com/repos/adraffy/fwoop/releases/latest";

        /// <summary>The version that's running.</summary>
        public readonly string Mine;
        public bool Checking { get; private set; }
        public Updates(string mine = null) { Mine = mine ?? typeof(Updates).Assembly.GetName().Version.ToString(3); }

        /// <summary>Keeps no cookies or history. Tests replace it.</summary>
        protected virtual string Fetch()
        {
            var r = WebRequest.CreateHttp(Question);
            (r.Accept, r.UserAgent, r.Timeout) = ("application/vnd.github+json", "Fwoop", 15000);
            using (var a = r.GetResponse()) using (var s = new StreamReader(a.GetResponseStream())) return s.ReadToEnd();
        }

        /// <summary>Calls back with a newer version, or null if this is the newest, and why it couldn't find out.</summary>
        public void Check(Action<string, string> then)
        {
            if (Checking) return;
            Checking = true;
            System.Threading.ThreadPool.QueueUserWorkItem(_ =>
            {
                string newer = null, why = null;
                try
                {
                    var found = Numbers(Json.Read(Fetch())?.Text("tag_name"));
                    var mine = Numbers(Mine);
                    if (found == null || mine == null) why = "GitHub's answer wasn't a version number.";
                    else if (found > mine) newer = found.ToString(3);
                }
                catch (WebException e)
                {
                    var status = (int?)(e.Response as HttpWebResponse)?.StatusCode;
                    why = status == 403 || status == 429 ? "GitHub is limiting how often this network can ask. Try again in an hour."
                        : status != null ? $"GitHub answered with error {status}. Try again later." : e.Message;
                }
                catch (IOException e) { why = e.Message; }
                Ui.Run(() => { Checking = false; then(newer, why); });
            });
        }

        /// <summary>"v0.10.0" counts as newer than 0.9.0. Null for anything that isn't exactly three numbers.</summary>
        public static Version Numbers(string s)
        {
            var parts = (s ?? "").TrimStart('v').Split('.');
            return parts.Length == 3 && parts.All(p => p.Length > 0 && p.Length <= 6 && p.All(c => c >= '0' && c <= '9')) ? new Version(string.Join(".", parts)) : null;
        }
    }
}
