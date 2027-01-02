using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;

namespace TokenTrackerWin;

/// <summary>
/// Resolves the embedded Rust backend binary (or legacy Node fallback) and
/// constructs child process arguments/environment without WPF dependencies so
/// unit tests execute cross-platform on net8.0.
/// </summary>
public static class EmbeddedServerLocator
{
    public static (string NodePath, string EntryPath)? FindEmbeddedServer(string baseDir)
    {
        var rustPath = Path.Combine(baseDir, "EmbeddedServer", "tokentracker-server.exe");
        if (File.Exists(rustPath))
            return (rustPath, string.Empty);

        var nodePath = Path.Combine(baseDir, "EmbeddedServer", "node.exe");
        var entryPath = Path.Combine(baseDir, "EmbeddedServer", "tokentracker", "bin", "tracker.js");
        return File.Exists(nodePath) && File.Exists(entryPath)
            ? (nodePath, entryPath)
            : null;
    }

    public static void ConfigureTrackerArgumentsAndEnvironment(
        ProcessStartInfo psi,
        string baseDir,
        string entryPath,
        IEnumerable<string> args)
    {
        if (!string.IsNullOrEmpty(entryPath))
            psi.ArgumentList.Add(entryPath);
        foreach (var a in args) psi.ArgumentList.Add(a);
        psi.Environment["TOKENTRACKER_PERSONAL"] = "1";
        psi.Environment["NODE_ENV"] = "production";
        psi.Environment["TOKENTRACKER_APP_SHELL"] = "windows";
        if (string.IsNullOrEmpty(entryPath))
        {
            var bundledDist = Path.Combine(baseDir, "EmbeddedServer", "dashboard", "dist");
            if (Directory.Exists(bundledDist))
                psi.Environment["TOKENTRACKER_DASHBOARD_DIR"] = bundledDist;
        }
    }
}
