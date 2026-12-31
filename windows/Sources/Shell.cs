using System;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;

namespace Fwoop
{
    /// <summary>Runs a command from another computer in a new PowerShell window, where you can see it. The core has already
    /// checked that the other computer may do this.</summary>
    class Shell
    {
        /// <summary>Says who the command is from, runs it, and leaves you at a prompt in the same window. The name and the command
        /// come from a file, so nothing in them can be mistaken for a part of this.</summary>
        const string Script = "$f = $env:FWOOP_COMMAND; $env:FWOOP_COMMAND = $null; $fwoop = [IO.File]::ReadAllText($f).Split([char[]]0, 2); Remove-Item -LiteralPath $f; "
            + "Write-Host ('From ' + $fwoop[0] + ':'); Write-Host; Write-Host $fwoop[1]; Write-Host; Invoke-Expression $fwoop[1]";

        /// <summary>Says why it couldn't start, or null once it has.</summary>
        public string Run(string command, string name)
        {
            // Your temporary folder, which only you can read.
            var file = Path.Combine(Path.GetTempPath(), "fwoop-" + Guid.NewGuid().ToString("N").Substring(0, 8) + ".txt");
            void Clean() { try { File.Delete(file); } catch (IOException) { } catch (UnauthorizedAccessException) { } }
            try
            {
                File.WriteAllText(file, name + "\0" + command);
                var info = new ProcessStartInfo(Path.Combine(Environment.SystemDirectory, @"WindowsPowerShell\v1.0\powershell.exe"), "-NoLogo -NoExit -Command \"" + Script + "\"")
                {
                    UseShellExecute = false,
                    WorkingDirectory = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile),
                };
                info.EnvironmentVariables["FWOOP_COMMAND"] = file;
                Start(info);
                Ui.After(60, Clean); // Usually it's gone already.
                return null;
            }
            catch (Exception e) when (e is Win32Exception || e is IOException || e is UnauthorizedAccessException)
            {
                Clean();
                return "PowerShell couldn't open there: " + e.Message;
            }
        }

        protected virtual void Start(ProcessStartInfo info) => Process.Start(info)?.Dispose();
    }
}
