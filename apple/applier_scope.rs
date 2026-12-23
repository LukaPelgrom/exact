// Launch, scheduling, observation and measurement count toward the Swift host.
const NON_APPLIER: &[&str] = &[
    "App.swift",
    "AppliedTree.swift",
    "Observation.swift",
    "LaunchMark.swift",
    "OriginStartup.swift",
    "Reference.swift",
    "ImageView.swift",
    "ImageLoader.swift",
    // ImageLoad schedules events against the applied snapshot. ImageHost applies the image revision.
    "ImageLoad.swift",
    "Accessibility.swift",
    // Automation reads the accessibility order of the displayed scroll views.
    "AutomationScroll.swift",
    "TestIdentifiers.swift",
    "Reports.swift",
    "Wake.swift",
    "WallClock.swift",
    "GestureBridge.swift",
    // Scroll arbitration and dismissal handle touches against the displayed snapshot.
    "GestureScroll.swift",
    "ScrollTouch.swift",
    "ScrollButton.swift",
    "DeleteDismissal.swift",
    // Input callbacks read the current scene. TextArea.swift applies the field revision.
    "TextAreaSelection.swift",
    // Layout sizes private labels. Typography and InlineParagraph update mounted labels.
    "TextMeasureTypography.swift",
    "LinkOffer.swift",
    // Selection commands post edits through UITextView. They never apply scene revisions.
    "MarkdownMenu.swift",
    // A pending menu selection waits for Back before sending input to the returning visit.
    "BarSelection.swift",
    "WindowHost.swift",
    "SplitHost.swift",
    "ArrangementHost.swift",
    "SessionChain.swift",
    "NativeChain.swift",
    "ViewGeometry.swift",
    "ScrollGeometry.swift",
    "FoldHost.swift",
    "FoldHinge.swift",
    "FoldContinuous.swift",
    "KeyboardHost.swift",
    "FieldKeys.swift",
    "Shortcuts.swift",
    "GlyphTextView.swift",
    "IbexCarrier.swift",
];
