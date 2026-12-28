import XCTest

final class MenuBarDisplayPreferencesTests: XCTestCase {

    func testNoneCanOccupyEitherOrBothSlots() {
        XCTAssertEqual(
            MenuBarDisplayPreferences.normalize([
                MenuBarDisplayPreferences.noneID,
                MenuBarDisplayMetric.codex5h.rawValue,
            ]),
            [MenuBarDisplayPreferences.noneID, MenuBarDisplayMetric.codex5h.rawValue]
        )
        XCTAssertEqual(
            MenuBarDisplayPreferences.normalize([
                MenuBarDisplayPreferences.noneID,
                MenuBarDisplayPreferences.noneID,
            ]),
            [MenuBarDisplayPreferences.noneID, MenuBarDisplayPreferences.noneID]
        )
    }

    func testSingleNoneSlotIsPaddedWithARealDefault() {
        XCTAssertEqual(
            MenuBarDisplayPreferences.normalize([MenuBarDisplayPreferences.noneID]),
            [MenuBarDisplayPreferences.noneID, MenuBarDisplayMetric.todayTokens.rawValue]
        )
    }

    func testAvailablePayloadAlwaysStartsWithLocalizedNoneEntry() {
        let payload = MenuBarDisplayPreferences.availableItemsPayload()

        XCTAssertEqual(payload.first?["id"], MenuBarDisplayPreferences.noneID)
        XCTAssertEqual(payload.first?["category"], "none")
        XCTAssertFalse(payload.first?["label"]?.isEmpty ?? true)
    }

    func testSurfacePolicyNeverHidesIconWithoutIsland() {
        XCTAssertTrue(
            MenuBarSurfacePolicy.isIconVisible(hideRequested: true, islandEnabled: false)
        )
        XCTAssertFalse(
            MenuBarSurfacePolicy.isIconVisible(hideRequested: true, islandEnabled: true)
        )
        XCTAssertTrue(
            MenuBarSurfacePolicy.isIconVisible(hideRequested: false, islandEnabled: true)
        )
    }

    func testHideIconPromptOnlyAppearsForAVisibleIconAfterIslandEnable() {
        XCTAssertTrue(
            MenuBarSurfacePolicy.shouldOfferHidePrompt(
                promptShown: false,
                hideRequested: false,
                islandEnabled: true
            )
        )
        XCTAssertFalse(
            MenuBarSurfacePolicy.shouldOfferHidePrompt(
                promptShown: true,
                hideRequested: false,
                islandEnabled: true
            )
        )
        XCTAssertFalse(
            MenuBarSurfacePolicy.shouldOfferHidePrompt(
                promptShown: false,
                hideRequested: true,
                islandEnabled: true
            )
        )
        XCTAssertFalse(
            MenuBarSurfacePolicy.shouldOfferHidePrompt(
                promptShown: false,
                hideRequested: false,
                islandEnabled: false
            )
        )
    }

    func testHiddenProviderExcludedEvenWhenSelected() {
        let ids = MenuBarDisplayPreferences.availableItemIDs(
            keepingSelected: [MenuBarDisplayMetric.claude5h.rawValue],
            hiddenProviders: ["claude"]
        )

        XCTAssertFalse(ids.contains(MenuBarDisplayMetric.claude5h.rawValue))
        XCTAssertFalse(ids.contains(MenuBarDisplayMetric.claude7d.rawValue))
    }

    func testHiddenProviderDoesNotAffectTokenCostMetrics() {
        let ids = MenuBarDisplayPreferences.availableItemIDs(
            hiddenProviders: Set(LimitsSettingsStore.allProviders)
        )

        XCTAssertEqual(ids, [
            MenuBarDisplayMetric.todayTokens.rawValue,
            MenuBarDisplayMetric.todayCost.rawValue,
            MenuBarDisplayMetric.last7dTokens.rawValue,
            MenuBarDisplayMetric.totalTokens.rawValue,
            MenuBarDisplayMetric.totalCost.rawValue,
        ])
    }

    func testHiddenProviderOnlyRemovesItsOwnMetrics() {
        let withoutHidden = MenuBarDisplayPreferences.availableItemIDs(
            keepingSelected: [
                MenuBarDisplayMetric.claude5h.rawValue,
                MenuBarDisplayMetric.codex5h.rawValue,
            ]
        )
        let withHidden = MenuBarDisplayPreferences.availableItemIDs(
            keepingSelected: [
                MenuBarDisplayMetric.claude5h.rawValue,
                MenuBarDisplayMetric.codex5h.rawValue,
            ],
            hiddenProviders: ["claude"]
        )

        XCTAssertTrue(withoutHidden.contains(MenuBarDisplayMetric.claude5h.rawValue))
        XCTAssertEqual(
            withHidden,
            withoutHidden.filter { MenuBarDisplayMetric(rawValue: $0)?.providerKey != "claude" }
        )
        XCTAssertTrue(withHidden.contains(MenuBarDisplayMetric.codex5h.rawValue))
    }

    func testDefaultKeepsSelectedMetricWhileLimitsUnknown() {
        let ids = MenuBarDisplayPreferences.availableItemIDs(
            keepingSelected: [MenuBarDisplayMetric.claude5h.rawValue]
        )

        XCTAssertTrue(ids.contains(MenuBarDisplayMetric.claude5h.rawValue))
    }

    func testCodexCreditMetricAppearsWhenCreditWindowExists() throws {
        let limits = try decodeResponse(overrides: [
            "codex": [
                "configured": true,
                "credit_window": [
                    "used_percent": 0.14,
                    "limit_credits": 37_500,
                    "used_credits": 51.03,
                    "remaining_credits": 37_448.97,
                    "reset_at": 1_785_542_400,
                ],
            ],
        ])

        let ids = MenuBarDisplayPreferences.availableItemIDs(for: limits)

        XCTAssertTrue(ids.contains(MenuBarDisplayMetric.codexCredits.rawValue))
        XCTAssertFalse(ids.contains(MenuBarDisplayMetric.codex5h.rawValue))
        XCTAssertFalse(ids.contains(MenuBarDisplayMetric.codex7d.rawValue))
    }

    func testDevinMetricsAppearOnlyForPresentWindows() throws {
        let limits = try decodeResponse(overrides: [
            "devin": [
                "configured": true,
                "primary_window": ["used_percent": 40, "reset_at": "2026-09-13T08:00:00Z", "limit_window_seconds": 86_400],
                "secondary_window": ["used_percent": 90, "reset_at": "2026-09-20T08:00:00Z", "limit_window_seconds": 604_800],
            ],
        ])

        let ids = MenuBarDisplayPreferences.availableItemIDs(for: limits)

        XCTAssertTrue(ids.contains(MenuBarDisplayMetric.devinDaily.rawValue))
        XCTAssertTrue(ids.contains(MenuBarDisplayMetric.devinWeekly.rawValue))
    }

    func testDevinDailyMetricHiddenWhenDailyWindowAbsent() throws {
        // A weekly-only plan reports primary_window: null — the menu-bar slot
        // for a missing window must not be selectable.
        let limits = try decodeResponse(overrides: [
            "devin": [
                "configured": true,
                "secondary_window": ["used_percent": 90, "reset_at": "2026-09-20T08:00:00Z"],
            ],
        ])

        let ids = MenuBarDisplayPreferences.availableItemIDs(for: limits)

        XCTAssertFalse(ids.contains(MenuBarDisplayMetric.devinDaily.rawValue))
        XCTAssertTrue(ids.contains(MenuBarDisplayMetric.devinWeekly.rawValue))
    }

    /// Every limit metric's providerKey must be a known LimitsSettingsStore
    /// provider id, or visibility filtering silently never matches it.
    func testProviderKeysMatchLimitsSettingsStoreProviders() {
        let known = Set(LimitsSettingsStore.allProviders)
        for metric in MenuBarDisplayMetric.allCases {
            guard let provider = metric.providerKey else { continue }
            XCTAssertTrue(
                known.contains(provider),
                "providerKey \(provider) for \(metric.rawValue) missing from LimitsSettingsStore.allProviders"
            )
        }
    }

    func testDefaultMetricsNeedOnlyTodaySummary() {
        XCTAssertEqual(
            MenuBarDisplayPreferences.summarySelection(for: MenuBarDisplayPreferences.defaultIDs),
            [.today]
        )
    }

    func testSummarySelectionCoalescesMetricsByEndpoint() {
        let selection = MenuBarDisplayPreferences.summarySelection(for: [
            MenuBarDisplayMetric.todayTokens.rawValue,
            MenuBarDisplayMetric.todayCost.rawValue,
            MenuBarDisplayMetric.last7dTokens.rawValue,
            MenuBarDisplayMetric.totalCost.rawValue,
        ])

        XCTAssertEqual(selection, [.today, .rolling, .total])
    }

    func testLimitOnlyMetricsNeedNoUsageSummary() {
        XCTAssertTrue(
            MenuBarDisplayPreferences.summarySelection(for: [
                MenuBarDisplayMetric.codex5h.rawValue,
                MenuBarDisplayMetric.codex7d.rawValue,
            ]).isEmpty
        )
    }

    func testNoneSlotsNeedNoUsageSummary() {
        XCTAssertTrue(
            MenuBarDisplayPreferences.summarySelection(for: [
                MenuBarDisplayPreferences.noneID,
                MenuBarDisplayPreferences.noneID,
            ]).isEmpty
        )
    }

    // MARK: - Antigravity (personal fork: Gemini quota only)

    func testRetiredAntigravityClaudeLimitsAreGoneFromTheEnum() {
        XCTAssertNil(MenuBarDisplayMetric(rawValue: "antigravityClaudeWeekly"))
        XCTAssertNil(MenuBarDisplayMetric(rawValue: "antigravityClaude5h"))
        XCTAssertEqual(
            MenuBarDisplayMetric.allCases.filter { $0.providerKey == "antigravity" }.map(\.rawValue),
            ["antigravityGeminiWeekly", "antigravityGemini5h"]
        )
    }

    func testSlotsSavedForRetiredAntigravityClaudeLimitsMoveToTheGeminiLimitOfTheSamePeriod() {
        XCTAssertEqual(
            MenuBarDisplayPreferences.normalize(["antigravityClaudeWeekly", "antigravityClaude5h"]),
            ["antigravityGeminiWeekly", "antigravityGemini5h"]
        )
        XCTAssertEqual(
            MenuBarDisplayPreferences.normalize(["todayCost", "antigravityClaude5h"]),
            ["todayCost", "antigravityGemini5h"]
        )
        // The same period in both slots collapses; the freed slot takes a default.
        XCTAssertEqual(
            MenuBarDisplayPreferences.normalize(["antigravityClaudeWeekly", "antigravityGeminiWeekly"]),
            ["antigravityGeminiWeekly", "todayTokens"]
        )
    }

    func testAntigravityGeminiLimitsReadTheirWindowByQuotaMarker() throws {
        // The personal server's row: Gemini weekly/5h in primary/secondary.
        let personal = try decodeResponse(overrides: [
            "antigravity": [
                "configured": true,
                "quota_scope": "gemini",
                "primary_window": ["used_percent": 19, "reset_at": "2027-01-03T02:14:27.000Z"],
                "secondary_window": ["used_percent": 42, "reset_at": "2026-12-27T16:19:56.000Z"],
                "tertiary_window": ["used_percent": 90],
                "quaternary_window": ["used_percent": 95],
            ] as [String: Any],
        ])
        XCTAssertEqual(personal.utilizationPercent(for: .antigravityGeminiWeekly), 19)
        XCTAssertEqual(personal.utilizationPercent(for: .antigravityGemini5h), 42)
        XCTAssertEqual(
            MenuBarDisplayPreferences.availableItemIDs(for: personal).filter { $0.hasPrefix("antigravity") },
            ["antigravityGeminiWeekly", "antigravityGemini5h"]
        )

        // Upstream's unmarked layout: the Claude/GPT pool leads, the Gemini
        // windows sit in tertiary/quaternary.
        let upstreamLayout = try decodeResponse(overrides: [
            "antigravity": [
                "configured": true,
                "primary_window": ["used_percent": 42],
                "secondary_window": ["used_percent": 18],
                "tertiary_window": ["used_percent": 60],
                "quaternary_window": ["used_percent": 10],
            ] as [String: Any],
        ])
        XCTAssertEqual(upstreamLayout.utilizationPercent(for: .antigravityGeminiWeekly), 60)
        XCTAssertEqual(upstreamLayout.utilizationPercent(for: .antigravityGemini5h), 10)
    }

    func testAntigravityGeminiLimitsAreOfferedOnlyWhileAGeminiWindowIsReported() throws {
        // The row the server sends while the IDE is closed and no Gemini quota was reported.
        let unavailable = try decodeResponse(overrides: [
            "antigravity": [
                "configured": true,
                "quota_scope": "gemini",
                "error": "Antigravity did not report Gemini quota. If the IDE is closed, launch it and refresh.",
            ] as [String: Any],
        ])
        XCTAssertNil(unavailable.utilizationPercent(for: .antigravityGeminiWeekly))
        XCTAssertNil(unavailable.utilizationPercent(for: .antigravityGemini5h))
        XCTAssertEqual(
            MenuBarDisplayPreferences.availableItemIDs(for: unavailable).filter { $0.hasPrefix("antigravity") },
            []
        )
    }

    private func decodeResponse(overrides: [String: Any] = [:]) throws -> UsageLimitsResponse {
        var payload: [String: Any] = [
            "fetched_at": "2026-07-01T00:00:00Z",
            "claude": ["configured": false],
            "codex": ["configured": false],
            "cursor": ["configured": false],
            "gemini": ["configured": false],
            "kiro": ["configured": false],
            "antigravity": ["configured": false],
        ]
        for (key, value) in overrides {
            payload[key] = value
        }
        let data = try JSONSerialization.data(withJSONObject: payload)
        return try JSONDecoder().decode(UsageLimitsResponse.self, from: data)
    }
}
