using System;
using System.IO;
using System.Reflection;
using System.Security.Cryptography;
using System.Windows;

internal static class Program {
  [STAThread]
  private static int Main(string[] args) {
#if QA
    bool qa = true;
    bool motionDemo = args.Length == 1 && args[0] == "--motion-demo";
    if (motionDemo) args = new string[0];
#else
    bool qa = false;
    bool motionDemo = false;
#endif
    if (args.Length != 0) {
#if QA
      if (args.Length == 1 && args[0] == "--inspect") return Inspect() ? 0 : 2;
      if (args.Length == 1 && (args[0] == "--test-install" || args[0] == "--test-choices")) {
        try {
          if (!Inspect()) return 2;
          InstallOutcome outcome = new SetupBackend(true).InstallAsync(new InstallChoices(args[0] == "--test-choices", args[0] == "--test-choices"), null).GetAwaiter().GetResult();
          return outcome.Success ? (outcome.RestartRequired ? 3010 : 0) : 3;
        } catch { return 4; }
      }
#endif
      return 64;
    }
    try {
      var app = new Application { ShutdownMode = ShutdownMode.OnMainWindowClose };
      var backend = new SetupBackend(qa);
      return app.Run(new SetupWindow(qa, backend.InstallAsync, qa ? null : new Action(backend.OpenApp), motionDemo, backend.PreviousChoices()));
    } catch (Exception) {
      MessageBox.Show("Setup could not open. If the problem persists, try downloading a fresh copy from the official Viro release.", "Viro Setup", MessageBoxButton.OK, MessageBoxImage.Error);
      return 5;
    }
  }
#if QA
  private static bool Inspect() {
    Assembly self = typeof(Program).Assembly;
    using (Stream payload = self.GetManifestResourceStream("ViroSetupPayload"))
    using (Stream expected = self.GetManifestResourceStream("ViroSetupPayloadSha256"))
    using (SHA256 sha = SHA256.Create()) {
      if (payload == null || expected == null || payload.Length < 1000000 || expected.Length > 128) return false;
      using (var reader = new StreamReader(expected)) {
        string digest = BitConverter.ToString(sha.ComputeHash(payload)).Replace("-", "");
        return String.Equals(reader.ReadToEnd().Trim(), digest, StringComparison.OrdinalIgnoreCase);
      }
    }
  }
#endif
}
