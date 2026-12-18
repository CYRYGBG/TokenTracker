using System.IO;
using System.Text.Json.Nodes;

namespace TokenTrackerWin;

/// <summary>
/// Persists the Windows automatic-update preference alongside the other native
/// settings. Missing means disabled; manual checks remain available. Only the
/// personal GitHub release channel is accepted.
/// </summary>
internal static class AutoUpdatePolicy
{
    public const string EnabledKey = "UpdateChecker.autoUpdateEnabled";
    public const string OpenAfterUpdateKey = "UpdateChecker.openAfterUpdate";

    private static readonly string SettingsPath = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
        "TokenTrackerPersonal",
        "native-settings.json");

    public static bool IsEnabled() => ResolveEnabled(ReadSettings());

    /// <summary>
    /// Resolve a persisted settings object, defaulting to disabled. A valid
    /// boolean must survive; only a missing or malformed value (e.g. persisted
    /// as a string by an older build) falls back to disabled.
    /// </summary>
    internal static bool ResolveEnabled(JsonObject? settings)
    {
        if (settings?[EnabledKey] is JsonValue value
            && value.TryGetValue<bool>(out var enabled))
        {
            return enabled;
        }

        return false;
    }

    public static bool IsOpenAfterUpdateEnabled() => ResolveOpenAfterUpdate(ReadSettings());

    /// <summary>
    /// Resolve whether the dashboard should open automatically after an update
    /// relaunch. Defaults to false to keep relaunches quiet in the tray (#1096)
    /// unless the user opts in via Settings.
    /// </summary>
    internal static bool ResolveOpenAfterUpdate(JsonObject? settings)
    {
        if (settings?[OpenAfterUpdateKey] is JsonValue value
            && value.TryGetValue<bool>(out var enabled))
        {
            return enabled;
        }

        return false;
    }

    public static void SetOpenAfterUpdateEnabled(bool enabled)
    {
        try
        {
            Directory.CreateDirectory(Path.GetDirectoryName(SettingsPath)!);
            var settings = ReadSettings();
            settings[OpenAfterUpdateKey] = enabled;
            File.WriteAllText(SettingsPath, settings.ToJsonString());
        }
        catch
        {
            // Preferences are best effort. A failed write leaves the default-off
            // behaviour intact for the next launch.
        }
    }

    public static void SetEnabled(bool enabled)
    {
        try
        {
            Directory.CreateDirectory(Path.GetDirectoryName(SettingsPath)!);
            var settings = ReadSettings();
            settings[EnabledKey] = enabled;
            File.WriteAllText(SettingsPath, settings.ToJsonString());
        }
        catch
        {
            // Preferences are best effort. A failed write leaves the default-off
            // behaviour intact for the next launch.
        }
    }

    private static JsonObject ReadSettings()
    {
        try
        {
            if (!File.Exists(SettingsPath)) return new JsonObject();
            return JsonNode.Parse(File.ReadAllText(SettingsPath))?.AsObject() ?? new JsonObject();
        }
        catch
        {
            return new JsonObject();
        }
    }
}
