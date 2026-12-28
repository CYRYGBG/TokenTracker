import XCTest

final class WidgetSnapshotTests: XCTestCase {

    func testYesterdayDeltaIsUnavailableWhenDailyTrendSkipsYesterday() {
        let snapshot = WidgetSnapshot(
            generatedAt: date(year: 2026, month: 8, day: 10),
            today: PeriodTotals(tokens: 200),
            dailyTrend: [
                DailyPoint(
                    day: date(year: 2026, month: 8, day: 7),
                    totalTokens: 100,
                    costUsd: 0
                ),
                DailyPoint(
                    day: date(year: 2026, month: 8, day: 10),
                    totalTokens: 200,
                    costUsd: 0
                ),
            ]
        )

        XCTAssertEqual(snapshot.yesterdayTokens, 0)
        XCTAssertNil(snapshot.todayDeltaPercent)
    }

    func testYesterdayUsesTheSnapshotGenerationDate() {
        let snapshot = WidgetSnapshot(
            generatedAt: date(year: 2024, month: 2, day: 10),
            today: PeriodTotals(tokens: 150),
            dailyTrend: [
                DailyPoint(
                    day: date(year: 2024, month: 2, day: 9),
                    totalTokens: 75,
                    costUsd: 0
                ),
                DailyPoint(
                    day: date(year: 2024, month: 2, day: 10),
                    totalTokens: 150,
                    costUsd: 0
                ),
            ]
        )

        XCTAssertEqual(snapshot.yesterdayTokens, 75)
        XCTAssertEqual(snapshot.todayDeltaPercent, 100)
    }

    // MARK: - Antigravity widget limit projection
    //
    // Personal fork: Antigravity shows only the Gemini quota. The personal
    // server marks its row with quota_scope "gemini" and carries the Gemini
    // windows in primary (weekly) / secondary (5h); an unmarked row still has
    // upstream's layout, where they sit in tertiary / quaternary beside the
    // plan's Claude/GPT add-on pool.

    func testAntigravityWidgetEmitsNothingWhenUnconfigured() {
        let limits = makeAntigravityLimits(
            configured: false,
            quotaScope: "gemini",
            secondary: GenericLimitWindow(usedPercent: 45, resetAt: "2026-11-27T17:00:00Z")
        )
        XCTAssertEqual(limits.widgetLimitProviders(parseReset: parseISO), [])
    }

    func testAntigravityWidgetEmitsGemini5hAbove7dFromThePersonalServerRow() {
        let limits = makeAntigravityLimits(
            quotaScope: "gemini",
            primary: GenericLimitWindow(usedPercent: 16, resetAt: "2026-12-03T23:49:38Z"),
            secondary: GenericLimitWindow(usedPercent: 45, resetAt: "2026-11-27T16:41:32Z"),
            // Leftovers of the add-on pool must not be read on a marked row.
            tertiary: GenericLimitWindow(usedPercent: 90),
            quaternary: GenericLimitWindow(usedPercent: 95)
        )

        let rows = limits.widgetLimitProviders(parseReset: parseISO)

        XCTAssertEqual(rows.map(\.label), [
            "Antigravity · Gemini 5h",
            "Antigravity · Gemini 7d",
        ])
        XCTAssertEqual(rows.map(\.source), ["antigravity", "antigravity"])
        XCTAssertEqual(rows[0].fraction, 0.45, accuracy: 0.0001)
        XCTAssertEqual(rows[0].resetsAt, parseISO("2026-11-27T16:41:32Z"))
        XCTAssertEqual(rows[1].fraction, 0.16, accuracy: 0.0001)
        XCTAssertEqual(rows[1].resetsAt, parseISO("2026-12-03T23:49:38Z"))
    }

    func testAntigravityWidgetReadsAnUnmarkedUpstreamRowFromItsGeminiSlotsOnly() {
        let limits = makeAntigravityLimits(
            // The Claude/GPT pool in upstream's primary/secondary slots.
            primary: GenericLimitWindow(usedPercent: 32, resetAt: "2026-12-03T00:00:00Z"),
            secondary: GenericLimitWindow(usedPercent: 55, resetAt: "2026-11-27T19:00:00Z"),
            tertiary: GenericLimitWindow(usedPercent: 12),
            quaternary: GenericLimitWindow(usedPercent: 34)
        )

        let rows = limits.widgetLimitProviders(parseReset: parseISO)

        XCTAssertEqual(rows.map(\.label), [
            "Antigravity · Gemini 5h",
            "Antigravity · Gemini 7d",
        ])
        XCTAssertEqual(rows[0].fraction, 0.34, accuracy: 0.0001)
        XCTAssertEqual(rows[1].fraction, 0.12, accuracy: 0.0001)
    }

    func testAntigravityWidgetOmitsAMissingGeminiWindow() {
        let weeklyOnly = makeAntigravityLimits(
            quotaScope: "gemini",
            primary: GenericLimitWindow(usedPercent: 20)
        )
        XCTAssertEqual(weeklyOnly.widgetLimitProviders(parseReset: parseISO).map(\.label), ["Antigravity · Gemini 7d"])

        // The row the server sends while the IDE is closed and no Gemini quota was reported.
        let unavailable = makeAntigravityLimits(quotaScope: "gemini", error: "Antigravity did not report Gemini quota.")
        XCTAssertEqual(unavailable.widgetLimitProviders(parseReset: parseISO), [])
    }

    func testAntigravityLimitsDecodeTheQuotaScopeMarkerAndBothWindowLayouts() throws {
        let decoder = JSONDecoder()

        let personal = try decoder.decode(AntigravityLimits.self, from: Data("""
        {
          "configured": true,
          "error": null,
          "account_plan": "Pro",
          "quota_scope": "gemini",
          "primary_window": { "used_percent": 19, "reset_at": "2027-01-03T02:14:27.000Z" },
          "secondary_window": { "used_percent": 42, "reset_at": "2026-12-27T16:19:56.000Z" }
        }
        """.utf8))
        XCTAssertEqual(personal.quotaScope, "gemini")
        XCTAssertEqual(personal.geminiWeeklyWindow?.usedPercent, 19)
        XCTAssertEqual(personal.geminiFiveHourWindow?.usedPercent, 42)

        let upstream = try decoder.decode(AntigravityLimits.self, from: Data("""
        {
          "configured": true,
          "error": null,
          "primary_window": { "used_percent": 42, "reset_at": null },
          "secondary_window": { "used_percent": 18, "reset_at": null },
          "tertiary_window": { "used_percent": 60, "reset_at": "2027-01-03T02:14:27.000Z" },
          "quaternary_window": { "used_percent": 10, "reset_at": "2026-12-27T16:19:56.000Z" }
        }
        """.utf8))
        XCTAssertNil(upstream.quotaScope)
        XCTAssertEqual(upstream.geminiWeeklyWindow?.usedPercent, 60)
        XCTAssertEqual(upstream.geminiFiveHourWindow?.usedPercent, 10)

        let hidden = try decoder.decode(AntigravityLimits.self, from: Data(#"{"configured": false}"#.utf8))
        XCTAssertFalse(hidden.configured)
        XCTAssertNil(hidden.geminiWeeklyWindow)
    }

    // MARK: - Limits display mode (used vs remaining)

    func testLimitPresentationInUsedMode() {
        let low = LimitProvider(source: "codex", label: "Codex · 5h", fraction: 0.28, resetsAt: nil)
            .presentation(for: .used)
        XCTAssertEqual(low.usedFraction, 0.28, accuracy: 0.0001)
        XCTAssertEqual(low.displayFraction, 0.28, accuracy: 0.0001)
        XCTAssertFalse(low.isUrgent)

        let urgent = LimitProvider(source: "codex", label: "Codex · 5h", fraction: 0.92, resetsAt: nil)
            .presentation(for: .used)
        XCTAssertEqual(urgent.usedFraction, 0.92, accuracy: 0.0001)
        XCTAssertEqual(urgent.displayFraction, 0.92, accuracy: 0.0001)
        XCTAssertTrue(urgent.isUrgent)

        let negative = LimitProvider(source: "codex", label: "Codex · 5h", fraction: -0.2, resetsAt: nil)
            .presentation(for: .used)
        XCTAssertEqual(negative.usedFraction, 0.0, accuracy: 0.0001)
        XCTAssertEqual(negative.displayFraction, 0.0, accuracy: 0.0001)
        XCTAssertFalse(negative.isUrgent)

        let over = LimitProvider(source: "codex", label: "Codex · 5h", fraction: 1.25, resetsAt: nil)
            .presentation(for: .used)
        XCTAssertEqual(over.usedFraction, 1.0, accuracy: 0.0001)
        XCTAssertEqual(over.displayFraction, 1.0, accuracy: 0.0001)
        XCTAssertTrue(over.isUrgent)
    }

    func testLimitPresentationInRemainingModeKeepsColorAndUrgencyAnchoredToUsage() {
        let untouched = LimitProvider(source: "antigravity", label: "Antigravity · Gemini 5h", fraction: 0.0, resetsAt: nil)
            .presentation(for: .remaining)
        XCTAssertEqual(untouched.usedFraction, 0.0, accuracy: 0.0001)
        XCTAssertEqual(untouched.displayFraction, 1.0, accuracy: 0.0001)
        XCTAssertFalse(untouched.isUrgent)

        let partial = LimitProvider(source: "antigravity", label: "Antigravity · Gemini 7d", fraction: 0.28, resetsAt: nil)
            .presentation(for: .remaining)
        XCTAssertEqual(partial.usedFraction, 0.28, accuracy: 0.0001)
        XCTAssertEqual(partial.displayFraction, 0.72, accuracy: 0.0001)
        XCTAssertFalse(partial.isUrgent)

        let lowRemaining = LimitProvider(source: "antigravity", label: "Antigravity · Gemini 5h", fraction: 0.92, resetsAt: nil)
            .presentation(for: .remaining)
        XCTAssertEqual(lowRemaining.usedFraction, 0.92, accuracy: 0.0001)
        XCTAssertEqual(lowRemaining.displayFraction, 0.08, accuracy: 0.0001)
        XCTAssertTrue(lowRemaining.isUrgent)

        let exhausted = LimitProvider(source: "antigravity", label: "Antigravity · Gemini 5h", fraction: 1.2, resetsAt: nil)
            .presentation(for: .remaining)
        XCTAssertEqual(exhausted.usedFraction, 1.0, accuracy: 0.0001)
        XCTAssertEqual(exhausted.displayFraction, 0.0, accuracy: 0.0001)
        XCTAssertTrue(exhausted.isUrgent)
    }

    func testWidgetSnapshotDecodesLegacyJSONWithoutLimitsDisplayModeAsUsed() throws {
        let original = WidgetSnapshot(
            generatedAt: fixedNow,
            serverOnline: true,
            limits: [LimitProvider(source: "codex", label: "Codex · 5h", fraction: 0.15, resetsAt: nil)],
            limitsDisplayMode: .remaining
        )
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        let data = try encoder.encode(original)

        var json = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        json.removeValue(forKey: "limitsDisplayMode")
        let legacyData = try JSONSerialization.data(withJSONObject: json)

        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601
        let decoded = try decoder.decode(WidgetSnapshot.self, from: legacyData)

        XCTAssertEqual(decoded.limitsDisplayMode, .used)
        XCTAssertEqual(decoded.limits, original.limits)
    }

    func testWidgetSnapshotRoundTripsRemainingDisplayMode() throws {
        let original = WidgetSnapshot(
            generatedAt: fixedNow,
            serverOnline: true,
            limits: [LimitProvider(source: "antigravity", label: "Antigravity · Gemini 7d", fraction: 0.276, resetsAt: nil)],
            limitsDisplayMode: .remaining
        )
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        let data = try encoder.encode(original)

        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601
        let decoded = try decoder.decode(WidgetSnapshot.self, from: data)

        XCTAssertEqual(decoded.limitsDisplayMode, .remaining)
        XCTAssertEqual(decoded.limits, original.limits)
    }

    func testLimitDisplayModeMapsToWidgetDisplayMode() {
        XCTAssertEqual(LimitDisplayMode.used.widgetDisplayMode, .used)
        XCTAssertEqual(LimitDisplayMode.remaining.widgetDisplayMode, .remaining)
    }

    func testLimitPresentationMatchesPopoverHalfPercentRounding() {
        // 89.5% used → 10.5% remaining → rounds half-away-from-zero to 11% (not 10%)
        // while bar fill keeps the unrounded 0.105 fraction.
        let eightyNineHalf = LimitProvider(source: "codex", label: "Codex · 5h", fraction: 0.895, resetsAt: nil)
        let rem895 = eightyNineHalf.presentation(for: .remaining)
        XCTAssertEqual(rem895.displayPercent, 11)
        XCTAssertEqual(rem895.percentText, "11%")
        XCTAssertEqual(rem895.displayFraction, 0.105, accuracy: 0.0001)
        XCTAssertFalse(rem895.isUrgent)

        let used895 = eightyNineHalf.presentation(for: .used)
        XCTAssertEqual(used895.displayPercent, 90)
        XCTAssertEqual(used895.percentText, "90%")
        XCTAssertEqual(used895.displayFraction, 0.895, accuracy: 0.0001)

        // Additional IEEE-754 half-percent cases where naive `fraction * 100`
        // drifts by 1 ULP (14.5%, 54.5%, 55.5%).
        let cases: [(rawPercent: Double, expectedUsed: Int, expectedRemaining: Int)] = [
            (14.5, 15, 86),
            (54.5, 55, 46),
            (55.5, 56, 45),
            (27.6, 28, 72),
        ]
        for c in cases {
            let item = LimitProvider(source: "antigravity", label: "Antigravity · Gemini 7d", fraction: c.rawPercent / 100.0, resetsAt: nil)
            XCTAssertEqual(item.presentation(for: .used).displayPercent, c.expectedUsed, "used mismatch for \(c.rawPercent)%")
            XCTAssertEqual(item.presentation(for: .remaining).displayPercent, c.expectedRemaining, "remaining mismatch for \(c.rawPercent)%")
        }
    }

    func testUpdateLimitsDisplayModePreservesNewerWidgetContainerDataOnSplitDestinations() throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("WidgetSnapshotSplitTest-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        let hostURL = dir.appendingPathComponent("host-snapshot.json")
        let widgetURL = dir.appendingPathComponent("widget-snapshot.json")

        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601

        let staleHost = WidgetSnapshot(
            generatedAt: date(year: 2026, month: 12, day: 1),
            serverOnline: true,
            today: PeriodTotals(tokens: 100),
            limits: [LimitProvider(source: "codex", label: "Codex · 5h", fraction: 0.10, resetsAt: nil)],
            limitsDisplayMode: .used
        )
        let newerWidget = WidgetSnapshot(
            generatedAt: date(year: 2026, month: 12, day: 4),
            serverOnline: true,
            today: PeriodTotals(tokens: 900),
            limits: [LimitProvider(source: "antigravity", label: "Antigravity · Gemini 5h", fraction: 0.45, resetsAt: nil)],
            limitsDisplayMode: .used
        )
        try encoder.encode(staleHost).write(to: hostURL, options: [.atomic])
        try encoder.encode(newerWidget).write(to: widgetURL, options: [.atomic])

        let updated = WidgetSnapshotStore.updateLimitsDisplayMode(.remaining, at: [hostURL, widgetURL])
        XCTAssertTrue(updated)

        let decodedHost = try decoder.decode(WidgetSnapshot.self, from: Data(contentsOf: hostURL))
        let decodedWidget = try decoder.decode(WidgetSnapshot.self, from: Data(contentsOf: widgetURL))

        XCTAssertEqual(decodedHost.limitsDisplayMode, .remaining)
        XCTAssertEqual(decodedHost.today.tokens, 100)
        XCTAssertEqual(decodedWidget.limitsDisplayMode, .remaining)
        XCTAssertEqual(decodedWidget.today.tokens, 900)
        XCTAssertEqual(decodedWidget.limits, newerWidget.limits)
    }

    func testUpdateLimitsDisplayModeReconcilesWidgetOnlyLegacySnapshotAndIsIdempotent() throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("WidgetSnapshotLegacyTest-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        let missingHostURL = dir.appendingPathComponent("missing-host.json")
        let widgetURL = dir.appendingPathComponent("widget-only.json")

        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601

        let snapshot = WidgetSnapshot(
            generatedAt: fixedNow,
            serverOnline: true,
            limits: [LimitProvider(source: "antigravity", label: "Antigravity · Gemini 7d", fraction: 0.28, resetsAt: nil)],
            limitsDisplayMode: .used
        )
        var json = try XCTUnwrap(JSONSerialization.jsonObject(with: encoder.encode(snapshot)) as? [String: Any])
        json.removeValue(forKey: "limitsDisplayMode")
        try JSONSerialization.data(withJSONObject: json).write(to: widgetURL, options: [.atomic])

        XCTAssertTrue(WidgetSnapshotStore.updateLimitsDisplayMode(.remaining, at: [missingHostURL, widgetURL]))
        XCTAssertFalse(FileManager.default.fileExists(atPath: missingHostURL.path))

        let decoded = try decoder.decode(WidgetSnapshot.self, from: Data(contentsOf: widgetURL))
        XCTAssertEqual(decoded.limitsDisplayMode, .remaining)
        XCTAssertEqual(decoded.limits, snapshot.limits)

        // Second reconciliation with the same mode is a no-op.
        XCTAssertFalse(WidgetSnapshotStore.updateLimitsDisplayMode(.remaining, at: [missingHostURL, widgetURL]))
    }

    private var fixedNow: Date {
        parseISO("2026-11-27T16:30:00Z")!
    }

    private func parseISO(_ raw: String?) -> Date? {
        guard let raw else { return nil }
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime]
        return formatter.date(from: raw)
    }

    /// `quotaScope` defaults to nil, i.e. upstream's unmarked layout; pass
    /// "gemini" for a row published by the personal server.
    private func makeAntigravityLimits(
        configured: Bool = true,
        quotaScope: String? = nil,
        error: String? = nil,
        primary: GenericLimitWindow? = nil,
        secondary: GenericLimitWindow? = nil,
        tertiary: GenericLimitWindow? = nil,
        quaternary: GenericLimitWindow? = nil
    ) -> AntigravityLimits {
        AntigravityLimits(
            configured: configured,
            error: error,
            planLabel: "Google AI Pro",
            accountEmail: nil,
            accountPlan: "Google AI Pro",
            primaryWindow: primary,
            secondaryWindow: secondary,
            tertiaryWindow: tertiary,
            quaternaryWindow: quaternary,
            quotaScope: quotaScope
        )
    }

    private func date(year: Int, month: Int, day: Int) -> Date {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(secondsFromGMT: 0)!
        return calendar.date(from: DateComponents(year: year, month: month, day: day, hour: 12))!
    }
}
