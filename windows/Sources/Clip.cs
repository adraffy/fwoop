using System;
using System.Collections.Generic;
using System.Collections.Specialized;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Windows.Forms;

namespace Fwoop
{
    /// <summary>The clipboard. Tests replace it, except on GitHub's computers.</summary>
    class Clip
    {
        /// <summary>What's on it, as the core wants it: files, or text, or why it can't be read.</summary>
        public virtual Dictionary<string, object> Read()
        {
            try
            {
                var d = Retry(Clipboard.GetDataObject);
                if (d == null) return new Dictionary<string, object>();
                if (d.GetDataPresent(DataFormats.FileDrop) && d.GetData(DataFormats.FileDrop) is string[] files && files.Length > 0) return Files(files);
                // Other systems end lines with one character, not two.
                if (d.GetData(DataFormats.UnicodeText) is string text && text.Length > 0) return new Dictionary<string, object> { ["text"] = text.Replace("\r\n", "\n") };
                var picture = Picture(d);
                return picture == null ? new Dictionary<string, object>() : Files(new[] { picture });
            }
            catch (ExternalException)
            {
                return new Dictionary<string, object> { ["problem"] = "another program there is using its clipboard; try again" };
            }
        }
        static Dictionary<string, object> Files(string[] files) => new Dictionary<string, object> { ["files"] = files };

        /// <summary>Another program can have the clipboard open for a moment.</summary>
        static T Retry<T>(Func<T> work)
        {
            for (int left = 10; ; left--)
            {
                try { return work(); }
                catch (ExternalException) when (left > 0) { System.Threading.Thread.Sleep(30); }
            }
        }

        static string Picture(IDataObject d)
        {
            // Many programs offer a PNG, which keeps see-through parts.
            var png = d.GetDataPresent("PNG") ? d.GetData("PNG") as Stream : null;
            var bitmap = png == null && d.GetDataPresent(DataFormats.Bitmap) ? d.GetData(DataFormats.Bitmap) as Image : null;
            if (png == null && bitmap == null) return null;
            var file = Path.Combine(NewFolder(), "Image " + DateTime.Now.ToString("yyyy-MM-dd 'at' HH.mm.ss", System.Globalization.CultureInfo.InvariantCulture) + ".png");
            using (var to = File.Create(file)) { if (png != null) png.CopyTo(to); else bitmap.Save(to, ImageFormat.Png); }
            return file;
        }

        /// <summary>Somewhere in the temporary folder, for things that only pass through.</summary>
        public static string NewFolder() => Directory.CreateDirectory(Path.Combine(Path.GetTempPath(), "Fwoop-" + Guid.NewGuid())).FullName;

        /// <summary>False if another program wouldn't let go of the clipboard.</summary>
        public virtual bool Write(string text)
        {
            // Some programs here run lines together if they end with only one character.
            return Set(new DataObject(DataFormats.UnicodeText, text.Replace("\r\n", "\n").Replace("\n", "\r\n")));
        }
        public virtual bool Write(string[] files)
        {
            var list = new StringCollection();
            list.AddRange(files);
            var d = new DataObject();
            d.SetFileDropList(list);
            return Set(d);
        }
        static bool Set(DataObject d)
        {
            try { Clipboard.SetDataObject(d, true, 10, 50); return true; }
            catch (ExternalException) { return false; }
        }
    }
}
