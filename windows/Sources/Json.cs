using System.Collections;
using System.Collections.Generic;
using System.Linq;
using System.Web.Script.Serialization;

namespace Fwoop
{
    /// <summary>One line from the core. Anything missing, or of another kind than expected, is null.</summary>
    sealed class Json
    {
        readonly Dictionary<string, object> all;
        Json(Dictionary<string, object> all) { this.all = all; }

        static JavaScriptSerializer Tool() => new JavaScriptSerializer { MaxJsonLength = int.MaxValue };
        public static Json Read(string line)
        {
            try { return Tool().DeserializeObject(line) is Dictionary<string, object> d ? new Json(d) : null; }
            catch (System.ArgumentException) { return null; }
            catch (System.InvalidOperationException) { return null; }
        }
        public static string Write(object value) => Tool().Serialize(value);

        object Get(string key) => all.TryGetValue(key, out var v) ? v : null;
        public string Event => Text("event") ?? "";
        public string Text(string key) => Get(key) as string;
        public bool? Flag(string key) => Get(key) as bool?;
        public long? Number(string key)
        {
            switch (Get(key))
            {
                case int i: return i;
                case long l: return l;
                case decimal d when d >= long.MinValue && d <= long.MaxValue: return (long)d;
                default: return null;
            }
        }
        public Json Part(string key) => Get(key) is Dictionary<string, object> d ? new Json(d) : null;
        IEnumerable List(string key) => Get(key) as IEnumerable ?? new object[0];
        public string[] Texts(string key) => Get(key) is string ? new string[0] : List(key).OfType<string>().ToArray();
        public Json[] Parts(string key) => List(key).OfType<Dictionary<string, object>>().Select(d => new Json(d)).ToArray();
    }
}
