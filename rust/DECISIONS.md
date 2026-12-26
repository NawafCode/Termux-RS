# Decisions

## ADR-001: The whole app moves to Rust
Status: accepted (2026-12-26)
Decision: logic, state and UI move to Rust. Android components, the input
connection and library facades stay in Java and hold no logic.

## ADR-002: Public Java API stays
Status: accepted (2026-12-26)
Context: the modules are published through JitPack.
Decision: units are ported with the end state `bindings`.

## ADR-003: The UI uses a Rust toolkit, after a prototype
Status: accepted (2026-12-26), toolkit open
Context: Slint documents API 26 as its minimum and this app supports 21.
TalkBack, right-to-left text and input methods are unproven there.
Decision: prototype Slint first, egui only if it fails. The owner decides on
minSdk and the toolkit from the results, before any screen is ported.

## ADR-004: The partial read overflow is fixed, not ported
Status: accepted (2026-12-26)
Context: `readNative()` could write past the array after a partial read.
Decision: read only the missing bytes. Fixed in its own commit, with tests.

## ADR-005: Android defines the behavior, not the desktop JVM
Status: accepted (2026-12-26)
Context: rust-anything records on a desktop JVM, whose regex engine treats
`\s`, `\d` and letter case as ASCII. Android's engine follows Unicode.
Decision: the recorded original spells out Android's rules, and a device test
compares the port with Android's engine.
