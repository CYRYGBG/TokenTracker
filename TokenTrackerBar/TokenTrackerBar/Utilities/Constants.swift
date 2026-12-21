import Foundation

enum Constants {
    static var trackerDirectory: URL {
        let home = ProcessInfo.processInfo.environment["HOME"] ?? FileManager.default.homeDirectoryForCurrentUser.path
        return URL(fileURLWithPath: home).appendingPathComponent(".tokentracker-personal/tracker", isDirectory: true)
    }
    /// Fixed by default so the dashboard keeps a single localStorage origin.
    /// An explicit `TOKENTRACKER_PERSONAL_PORT` moves the server and the origin
    /// together. It exists to launch a second, isolated copy (HOME redirected)
    /// next to the installed app for verification; nothing sets it otherwise.
    private static let portOverride = ProcessInfo.processInfo.environment["TOKENTRACKER_PERSONAL_PORT"]
        .flatMap { Int($0) }
        .flatMap { (1024...65535).contains($0) ? $0 : nil }
    static let serverBaseURL = NativeQAProfile.current?.origin ?? "http://localhost:\(serverPort)"
    static let serverPort = NativeQAProfile.current?.baseURL.port ?? portOverride ?? 17680
    static let autoRefreshInterval: TimeInterval = 300
    static let healthCheckInterval: TimeInterval = 30
    static let maxHeatmapWeeks = 52
}
