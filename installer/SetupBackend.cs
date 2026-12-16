using System;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Reflection;
using System.Security.AccessControl;
using System.Security.Cryptography;
using System.Security.Principal;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using Microsoft.Win32;
using System.Web.Script.Serialization;

public sealed class InstallChoices
{
    public readonly bool UserPath, Desktop;
    public InstallChoices(bool userPath, bool desktop) { UserPath = userPath; Desktop = desktop; }
}

public class InstallOutcome
{
    public bool Success, RestartRequired;
    public string Message, ClientConfig, OptionNotice;
}

public sealed class SetupBackend
{
    private const string ProductionProduct = "Viro";
    private const string QaProduct = "Viro Options QA";
    private const string ProductionId = "6DB894C5-8F25-482E-A426-0CD75EC4847C";
    private const string QaId = "27577F7F-98D7-4B49-9C78-6881D2C5263D";
    private const int RestartAfterSuccess = 3010;
    private const string Arguments = "/SP- /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /RESTARTEXITCODE=3010 /NOCLOSEAPPLICATIONS /NORESTARTAPPLICATIONS";
    private readonly bool qa;
    private int active;
    private volatile string installedFolder;

    public SetupBackend(bool qa) { this.qa = qa; }

    public InstallChoices PreviousChoices()
    {
        try { return new InstallChoices(ReadOption("WantPath") == 1, ReadOption("WantDesktop") == 1); }
        catch (Exception ex) { if (!IsAnticipated(ex)) throw; return new InstallChoices(false, false); }
    }

    private int ReadOption(string value)
    {
        using (RegistryKey root = RegistryKey.OpenBaseKey(RegistryHive.CurrentUser, RegistryView.Registry64))
        using (RegistryKey key = root.OpenSubKey(@"Software\Viro\Setup\" + (qa ? QaId : ProductionId), false))
            return key == null ? 0 : (key.GetValue(value, 0) is int ? (int)key.GetValue(value, 0) : 0);
    }

    public Task<InstallOutcome> InstallAsync(InstallChoices choices, IProgress<string> progress)
    {
        if (Interlocked.CompareExchange(ref active, 1, 0) != 0)
            return Task.FromResult(Failure("Viro Setup is already running."));
        return Task.Run(() => {
            installedFolder = null;
            try { return Install(choices, progress); }
            finally { Interlocked.Exchange(ref active, 0); }
        });
    }

    public void OpenApp()
    {
        string appDir = installedFolder;
        if (qa || appDir == null || Volatile.Read(ref active) != 0)
            throw new InvalidOperationException("Viro is not ready to open from this installer.");
        string program = Path.Combine(appDir, "viro.exe");
        if (!File.Exists(program))
            throw new InvalidOperationException("Viro is no longer in its installed location.");
        string starter = Path.Combine(LocalAppData(), "Viro", "Quick Start");
        Directory.CreateDirectory(starter);
        var start = new ProcessStartInfo(program) { WorkingDirectory = starter, UseShellExecute = false };
        using (Process process = Process.Start(start))
            if (process == null) throw new InvalidOperationException("Windows could not open Viro.");
    }

    private InstallOutcome Install(InstallChoices choices, IProgress<string> progress)
    {
        string product = qa ? QaProduct : ProductionProduct;
        string id = qa ? QaId : ProductionId;
        string scratch = null;
        string pending = null;
        string engine = null;

        try
        {
            Report(progress, "Preparing installation");
            string defaultFolder = Path.Combine(LocalAppData(), "Programs", product);
            string previousFolder = ReadRegisteredFolder(id, product);
            if (qa && ((previousFolder != null && !SamePath(previousFolder, defaultFolder)) ||
                       (previousFolder == null && (Directory.Exists(defaultFolder) || File.Exists(defaultFolder)))))
                return Failure("The isolated test location is already in use. Setup made no changes.");
            if (!PayloadIsWritable(previousFolder ?? defaultFolder))
                return Failure("Close Viro and any MCP client using Viro, then try again.");

            Report(progress, "Checking installer files");
            scratch = CreateScratch();
            pending = Path.Combine(scratch, "payload.part");
            engine = Path.Combine(scratch, "ViroEngine.exe");
            if (!ExtractVerifiedEngine(pending, product))
                return Failure("Setup could not verify the installer. Download a fresh copy from Viro's official release page.");
            File.Move(pending, engine);

            Report(progress, "Installing Viro");
            var info = new ProcessStartInfo(engine, Arguments + (choices.UserPath ? " /ViroPath=1" : " /ViroPath=0") + (choices.Desktop ? " /ViroDesktop=1" : " /ViroDesktop=0")) {
                WorkingDirectory = scratch, UseShellExecute = false, CreateNoWindow = true
            };
            int code;
            using (Process process = Process.Start(info))
            {
                if (process == null) return Failure("Windows could not start the Viro installer.");
                // Inform, but never terminate a package process that may be writing files.
                if (!process.WaitForExit(45000))
                {
                    Report(progress, "Windows is still installing Viro. Leave Setup open.");
                    process.WaitForExit();
                }
                code = process.ExitCode;
            }

            if (code == RestartAfterSuccess)
                return new InstallOutcome {
                    Success = true, RestartRequired = true, Message = "Restart Windows to finish installing Viro."
                };
            if (code == 8)
                return Failure("Restart Windows, then run Viro Setup again.");
            if (code != 0)
                return Failure("Setup didn't finish (code " + code.ToString(CultureInfo.InvariantCulture) +
                               "). Close Viro if it's open, then try again.");

            Report(progress, "Checking installed files");
            string folder = ReadRegisteredFolder(id, product);
            if (folder == null || (qa && !SamePath(folder, defaultFolder)) ||
                !File.Exists(Path.Combine(folder, "viro.exe")) ||
                !File.Exists(Path.Combine(folder, "viro-mcp.exe")) ||
                !File.Exists(Path.Combine(folder, "LICENSE")) ||
                !File.Exists(Path.Combine(folder, "START_HERE.txt")))
                return Failure("Setup could not confirm the new installation. Try installing Viro again.");

            if (!qa) installedFolder = folder;
            int warnings = ReadOption("Warnings");
            string config = new JavaScriptSerializer().Serialize(new {
                mcpServers = new { viro = new {
                    command = Path.Combine(folder, "viro-mcp.exe"),
                    args = new[] { "--space", @"C:\path\to\your\notes" }
                } }
            });
            string notice = warnings == 3 ? "Setup couldn't update PATH or the desktop shortcut." :
                warnings == 1 ? "Setup couldn't update your PATH." :
                warnings == 2 ? "Setup couldn't update the desktop shortcut." :
                choices.UserPath ? "Open a new terminal to use the Viro commands." : null;
            return new InstallOutcome { Success = true, Message = "Viro is installed.", ClientConfig = config, OptionNotice = notice };
        }
        catch (InvalidDataException)
        {
            return Failure("Setup found an unexpected install record or package. It could not continue.");
        }
        catch (Exception ex)
        {
            if (!IsAnticipated(ex)) throw;
            return Failure("Windows couldn't complete Viro Setup. Try again from a local drive.");
        }
        finally
        {
            TryRemove(pending);
            TryRemove(engine);
            if (scratch != null)
            {
                try { Directory.Delete(scratch, false); }
                catch (IOException) { }
                catch (UnauthorizedAccessException) { }
            }
        }
    }

    private static bool IsAnticipated(Exception ex)
    {
        return ex is IOException || ex is UnauthorizedAccessException ||
            ex is System.ComponentModel.Win32Exception || ex is CryptographicException ||
            ex is System.Security.SecurityException || ex is InvalidOperationException ||
            ex is ArgumentException || ex is NotSupportedException;
    }

    private static void Report(IProgress<string> progress, string message)
    {
        if (progress == null) return;
        // A UI teardown must not interrupt an already-running installation.
        try { progress.Report(message); }
        catch (InvalidOperationException) { }
    }

    private static InstallOutcome Failure(string message)
    {
        return new InstallOutcome { Message = message };
    }

    private static string LocalAppData()
    {
        string dir = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        if (string.IsNullOrEmpty(dir)) throw new InvalidDataException("No local app data directory.");
        return dir;
    }

    private static string ReadRegisteredFolder(string id, string expectedProduct)
    {
        const string parent = @"Software\Microsoft\Windows\CurrentVersion\Uninstall\Viro.Genesis.";
        using (RegistryKey root = RegistryKey.OpenBaseKey(RegistryHive.CurrentUser, RegistryView.Registry64))
        using (RegistryKey key = root.OpenSubKey(parent + id + "_is1", false))
        {
            if (key == null) return null;
            string name = key.GetValue("DisplayName") as string;
            string path = key.GetValue("InstallLocation", null, RegistryValueOptions.DoNotExpandEnvironmentNames) as string;
            if (!string.Equals(name, expectedProduct, StringComparison.Ordinal) ||
                string.IsNullOrWhiteSpace(path))
                throw new InvalidDataException("Unexpected installation identity or location.");
            string expected = path.TrimEnd('\\');
            string full = Path.GetFullPath(expected);
            if (expected.Length < 4 || expected[1] != ':' || expected[2] != '\\' ||
                !SamePath(expected, full))
                throw new InvalidDataException("Installation is not in a local rooted folder.");
            return full;
        }
    }

    private static bool SamePath(string left, string right)
    {
        return string.Equals(left.TrimEnd('\\'), right.TrimEnd('\\'), StringComparison.OrdinalIgnoreCase);
    }

    private static bool PayloadIsWritable(string folder)
    {
        foreach (string name in new[] { "viro.exe", "viro-mcp.exe" })
        {
            string path = Path.Combine(folder, name);
            if (!File.Exists(path)) continue;
            try { using (FileStream file = new FileStream(path, FileMode.Open, FileAccess.Write, FileShare.None)) { } }
            catch (IOException) { return false; }
            catch (UnauthorizedAccessException) { return false; }
        }
        return true;
    }

    private static string CreateScratch()
    {
        string dir = Path.Combine(Path.GetTempPath(), "ViroSetup-" + Guid.NewGuid().ToString("N"));
        if (Directory.Exists(dir) || File.Exists(dir))
            throw new IOException("Scratch path collision.");
        using (WindowsIdentity identity = WindowsIdentity.GetCurrent())
        {
            var acl = new DirectorySecurity();
            acl.SetAccessRuleProtection(true, false);
            var system = new SecurityIdentifier(WellKnownSidType.LocalSystemSid, null);
            var inheritance = InheritanceFlags.ContainerInherit | InheritanceFlags.ObjectInherit;
            acl.AddAccessRule(new FileSystemAccessRule(identity.User, FileSystemRights.FullControl,
                inheritance, PropagationFlags.None, AccessControlType.Allow));
            acl.AddAccessRule(new FileSystemAccessRule(system, FileSystemRights.FullControl,
                inheritance, PropagationFlags.None, AccessControlType.Allow));
            Directory.CreateDirectory(dir, acl);
        }
        return dir;
    }

    private static bool ExtractVerifiedEngine(string pending, string product)
    {
        Assembly app = typeof(SetupBackend).Assembly;
        string expected;
        using (Stream source = app.GetManifestResourceStream("ViroSetupPayloadSha256"))
        {
            if (source == null || source.Length > 128) return false;
            using (var reader = new StreamReader(source, Encoding.UTF8, true))
                expected = reader.ReadToEnd().Trim();
        }
        if (expected.Length != 64) return false;
        using (Stream source = app.GetManifestResourceStream("ViroSetupPayload"))
        {
            if (source == null || source.Length == 0) return false;
            using (var output = new FileStream(pending, FileMode.CreateNew, FileAccess.Write,
                FileShare.None, 65536, FileOptions.SequentialScan))
            {
                source.CopyTo(output, 65536);
                output.Flush(true);
            }
        }
        using (var sha = SHA256.Create())
        using (var check = new FileStream(pending, FileMode.Open, FileAccess.Read, FileShare.Read))
        {
            byte[] hash = sha.ComputeHash(check);
            var actual = new StringBuilder(64);
            foreach (byte b in hash) actual.Append(b.ToString("x2", CultureInfo.InvariantCulture));
            if (!string.Equals(expected, actual.ToString(), StringComparison.OrdinalIgnoreCase)) return false;
        }
        // Inno pads this version-resource value to keep its cached header size fixed.
        string actualProduct = (FileVersionInfo.GetVersionInfo(pending).ProductName ?? string.Empty).TrimEnd();
        return string.Equals(actualProduct, product, StringComparison.Ordinal);
    }

    private static void TryRemove(string path)
    {
        if (path == null) return;
        try { File.Delete(path); }
        catch (IOException) { }
        catch (UnauthorizedAccessException) { }
    }
}
