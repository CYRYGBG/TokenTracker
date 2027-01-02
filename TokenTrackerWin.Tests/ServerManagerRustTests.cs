using System;
using System.Diagnostics;
using System.IO;
using Xunit;

namespace TokenTrackerWin;

public sealed class ServerManagerRustTests
{
    [Fact]
    public void PrefersRustServerBinaryWithoutEntryScriptAndSetsDashboardDir()
    {
        var tempDir = Path.Combine(Path.GetTempPath(), "tt-win-rust-" + Guid.NewGuid().ToString("N"));
        var embeddedDir = Path.Combine(tempDir, "EmbeddedServer");
        var distDir = Path.Combine(embeddedDir, "dashboard", "dist");
        Directory.CreateDirectory(distDir);
        try
        {
            var rustExe = Path.Combine(embeddedDir, "tokentracker-server.exe");
            File.WriteAllText(rustExe, "stub");

            var found = EmbeddedServerLocator.FindEmbeddedServer(tempDir);
            Assert.NotNull(found);
            Assert.Equal(rustExe, found!.Value.NodePath);
            Assert.Equal(string.Empty, found!.Value.EntryPath);

            var psi = new ProcessStartInfo { FileName = found.Value.NodePath };
            EmbeddedServerLocator.ConfigureTrackerArgumentsAndEnvironment(
                psi, tempDir, found.Value.EntryPath, new[] { "serve", "--port", "17680", "--no-open" });
            Assert.Equal(new[] { "serve", "--port", "17680", "--no-open" }, psi.ArgumentList);
            Assert.Equal(distDir, psi.Environment["TOKENTRACKER_DASHBOARD_DIR"]);
            Assert.Equal("1", psi.Environment["TOKENTRACKER_PERSONAL"]);
        }
        finally
        {
            Directory.Delete(tempDir, recursive: true);
        }
    }
}
