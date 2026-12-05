#include "platform/windows/WindowHitTest.h"
#include "platform/windows/WindowsUiSettings.h"

#include <QTest>

class WindowHitTestTests final : public QObject
{
    Q_OBJECT

private slots:
    void classifiesResizeEdges();
    void classifiesCaptionControlsAndClient();
    void disablesResizeAreasWhenMaximized();
    void immersiveStripPreservesDragResizeAndTerminalInput();
    void constrainsMaximizedClientToWorkArea();
    void restoringToAdjacentMonitorKeepsTheClientWidth();
    void scalesMinimumTrackSizeForDpi();
    void tracksClientAreaAnimationPreference();
    void tracksHighContrastPreference();
    void decodesWindowsColorizationArgb();
};

void WindowHitTestTests::classifiesResizeEdges()
{
    using enum ztermy::windowing::HitArea;

    const ztermy::windowing::HitTestMetrics metrics{
        .resizeBorder = 8,
        .caption = {.x = 0, .y = 0, .width = 862, .height = 38},
        .maximizeButton = {.x = 908, .y = 0, .width = 46, .height = 38},
    };
    constexpr ztermy::windowing::Size size{.width = 1000, .height = 700};

    QCOMPARE(classifyHitTest({0, 0}, size, metrics, false), TopLeft);
    QCOMPARE(classifyHitTest({999, 0}, size, metrics, false), TopRight);
    QCOMPARE(classifyHitTest({0, 699}, size, metrics, false), BottomLeft);
    QCOMPARE(classifyHitTest({999, 699}, size, metrics, false), BottomRight);
    QCOMPARE(classifyHitTest({1, 200}, size, metrics, false), Left);
    QCOMPARE(classifyHitTest({500, 1}, size, metrics, false), Top);
    QCOMPARE(classifyHitTest({998, 200}, size, metrics, false), Right);
    QCOMPARE(classifyHitTest({500, 698}, size, metrics, false), Bottom);
}

void WindowHitTestTests::classifiesCaptionControlsAndClient()
{
    using enum ztermy::windowing::HitArea;

    const ztermy::windowing::HitTestMetrics metrics{
        .resizeBorder = 8,
        .caption = {.x = 320, .y = 0, .width = 542, .height = 38},
        .maximizeButton = {.x = 908, .y = 0, .width = 46, .height = 38},
    };
    constexpr ztermy::windowing::Size size{.width = 1000, .height = 700};

    QCOMPARE(classifyHitTest({180, 24}, size, metrics, false), Client);
    QCOMPARE(classifyHitTest({400, 24}, size, metrics, false), Caption);
    QCOMPARE(classifyHitTest({930, 24}, size, metrics, false), MaximizeButton);
    QCOMPARE(classifyHitTest({885, 24}, size, metrics, false), Client);
    QCOMPARE(classifyHitTest({500, 300}, size, metrics, false), Client);
}

void WindowHitTestTests::disablesResizeAreasWhenMaximized()
{
    using enum ztermy::windowing::HitArea;

    const ztermy::windowing::HitTestMetrics metrics{
        .resizeBorder = 8,
        .caption = {.x = 0, .y = 0, .width = 862, .height = 38},
        .maximizeButton = {.x = 908, .y = 0, .width = 46, .height = 38},
    };
    constexpr ztermy::windowing::Size size{.width = 1000, .height = 700};

    QCOMPARE(classifyHitTest({1, 200}, size, metrics, true), Client);
    QCOMPARE(classifyHitTest({400, 1}, size, metrics, true), Caption);
    QCOMPARE(classifyHitTest({930, 1}, size, metrics, true), MaximizeButton);
}

void WindowHitTestTests::immersiveStripPreservesDragResizeAndTerminalInput()
{
    using enum ztermy::windowing::HitArea;
    for (const int scale : {1, 2})
    {
        const ztermy::windowing::Size size{.width = 1000 * scale, .height = 700 * scale};
        const ztermy::windowing::HitTestMetrics metrics{
            .resizeBorder = 8 * scale,
            .caption = {.x = 0, .y = 0, .width = size.width, .height = 12 * scale},
            .maximizeButton = {},
            .topResizeBorder = 2 * scale,
            .dragStripHeight = 12 * scale,
        };
        QCOMPARE(classifyHitTest({500 * scale, scale}, size, metrics, false), Top);
        QCOMPARE(classifyHitTest({500 * scale, 5 * scale}, size, metrics, false), Caption);
        QCOMPARE(classifyHitTest({500 * scale, 11 * scale}, size, metrics, false), Caption);
        QCOMPARE(classifyHitTest({500 * scale, 13 * scale}, size, metrics, false), Client);
        QCOMPARE(classifyHitTest({scale, 5 * scale}, size, metrics, false), TopLeft);
        // Revealed chrome covers the trigger strip and is flush with the top.
        // Its visible controls must replace that strip's hidden Caption hit.
        auto revealed = metrics;
        revealed.dragStripHeight = 0;
        revealed.caption = {.x = 320 * scale, .y = 0, .width = 500 * scale, .height = 38 * scale};
        revealed.maximizeButton = {.x = 908 * scale, .y = 0, .width = 46 * scale, .height = 38 * scale};
        QCOMPARE(classifyHitTest({180 * scale, 5 * scale}, size, revealed, false), Client);
        // A revealed tab reaches the physical top edge when no resize frame is active.
        QCOMPARE(classifyHitTest({180 * scale, 0}, size, revealed, true), Client);
        QCOMPARE(classifyHitTest({180 * scale, scale}, size, revealed, false), Top);
        QCOMPARE(classifyHitTest({500 * scale, 5 * scale}, size, revealed, false), Caption);
        QCOMPARE(classifyHitTest({930 * scale, 5 * scale}, size, revealed, false), MaximizeButton);
        QCOMPARE(classifyHitTest({930 * scale, 24 * scale}, size, revealed, false), MaximizeButton);
        // Slide-out exposes only the upper fragment of a moving button.
        auto dismissing = revealed;
        dismissing.caption.height = 9 * scale;
        dismissing.maximizeButton.height = 9 * scale;
        QCOMPARE(classifyHitTest({930 * scale, 5 * scale}, size, dismissing, false), MaximizeButton);
        QCOMPARE(classifyHitTest({930 * scale, 24 * scale}, size, dismissing, false), Client);
        // The old caption's maximize location must not remain an invisible button.
        QCOMPARE(classifyHitTest({930 * scale, 24 * scale}, size, metrics, false), Client);
        QCOMPARE(classifyHitTest({500 * scale, scale}, size, metrics, true), Caption);
        QCOMPARE(classifyHitTest({scale, 300 * scale}, size, metrics, false), Left);
    }
}

void WindowHitTestTests::constrainsMaximizedClientToWorkArea()
{
    using ztermy::windowing::Rect;

    constexpr Rect oversized{.x = -8, .y = -8, .width = 1936, .height = 1056};
    constexpr Rect workArea{.x = 0, .y = 0, .width = 1920, .height = 1040};
    const Rect constrained = constrainMaximizedClientRect(oversized, workArea);

    QCOMPARE(constrained.x, 0);
    QCOMPARE(constrained.y, 0);
    QCOMPARE(constrained.width, 1920);
    QCOMPARE(constrained.height, 1040);

    constexpr Rect secondaryMonitorWorkArea{.x = -1920, .y = 40, .width = 1920, .height = 1040};
    constexpr Rect secondaryOversized{.x = -1928, .y = 32, .width = 1936, .height = 1056};
    const Rect secondaryConstrained = constrainMaximizedClientRect(secondaryOversized, secondaryMonitorWorkArea);

    QCOMPARE(secondaryConstrained.x, -1920);
    QCOMPARE(secondaryConstrained.y, 40);
    QCOMPARE(secondaryConstrained.width, 1920);
    QCOMPARE(secondaryConstrained.height, 1040);

    QCOMPARE(constrainMaximizedClientRect(workArea, workArea).x, workArea.x);
    QCOMPARE(constrainMaximizedClientRect(workArea, workArea).y, workArea.y);
    QCOMPARE(constrainMaximizedClientRect(workArea, workArea).width, workArea.width);
    QCOMPARE(constrainMaximizedClientRect(workArea, workArea).height, workArea.height);
}

void WindowHitTestTests::restoringToAdjacentMonitorKeepsTheClientWidth()
{
    using ztermy::windowing::Rect;
    constexpr Rect previousWorkArea{.x = -2560, .y = 0, .width = 2560, .height = 1396};
    constexpr Rect targetWorkArea{.x = 0, .y = 0, .width = 2560, .height = 1392};
    constexpr Rect proposed{.x = -8, .y = -8, .width = 2576, .height = 1408};

    // The restore rectangle overlaps the previous screen only by its resize border.
    QCOMPARE(constrainMaximizedClientRect(proposed, previousWorkArea).width, 8);
    const auto restored = constrainMaximizedClientRect(proposed, targetWorkArea);
    QCOMPARE(restored.x, targetWorkArea.x);
    QCOMPARE(restored.y, targetWorkArea.y);
    QCOMPARE(restored.width, targetWorkArea.width);
    QCOMPARE(restored.height, targetWorkArea.height);
}

void WindowHitTestTests::scalesMinimumTrackSizeForDpi()
{
    constexpr ztermy::windowing::Size logical{.width = 500, .height = 360};

    const auto at100Percent = scaleLogicalSizeForDpi(logical, 96);
    QCOMPARE(at100Percent.width, 500);
    QCOMPARE(at100Percent.height, 360);

    const auto at150Percent = scaleLogicalSizeForDpi(logical, 144);
    QCOMPARE(at150Percent.width, 750);
    QCOMPARE(at150Percent.height, 540);
}

void WindowHitTestTests::tracksClientAreaAnimationPreference()
{
    ztermy::windowing::ClientAreaAnimationPreference preference(true);
    QVERIFY(preference.enabled());

    QVERIFY(!preference.update(std::nullopt));
    QVERIFY(preference.enabled());

    QVERIFY(preference.update(false));
    QVERIFY(!preference.enabled());
    QVERIFY(!preference.update(false));
    QVERIFY(!preference.update(std::nullopt));
    QVERIFY(!preference.enabled());

    QVERIFY(preference.update(true));
    QVERIFY(preference.enabled());
}

void WindowHitTestTests::tracksHighContrastPreference()
{
    ztermy::windowing::SystemBooleanPreference preference(false);
    QVERIFY(!preference.enabled());
    QVERIFY(preference.update(true));
    QVERIFY(preference.enabled());
    QVERIFY(!preference.update(true));
    QVERIFY(!preference.update(std::nullopt));
    QVERIFY(preference.update(false));
    QVERIFY(!preference.enabled());
}

void WindowHitTestTests::decodesWindowsColorizationArgb()
{
    constexpr auto color = ztermy::windowing::decodeColorizationArgb(0xCC1234ABU);

    QCOMPARE(color.red, 0x12U);
    QCOMPARE(color.green, 0x34U);
    QCOMPARE(color.blue, 0xABU);
}

QTEST_GUILESS_MAIN(WindowHitTestTests)

#include "window_hit_test_tests.moc"
