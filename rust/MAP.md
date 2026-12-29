# Port map

Goal: a Rust app in which Java only holds what Android instantiates by name, the
input connection, and the public API of the published libraries. Decisions are
in [DECISIONS.md](DECISIONS.md), port rules in [RULES.md](RULES.md), terms in
[GLOSSARY.md](GLOSSARY.md).

| Phase | Content | State |
|---|---|---|
| 0 | Baseline and contracts | done 2026-12-26 |
| 1 | Local sockets and bootstrap: no C or C++ left | done 2026-12-26 |
| 2 | Pure logic with rust-anything | done 2026-12-26, see [Phase 2](#phase-2) |
| 3 | App logic and services (`termux-app` crate) | done 2026-12-26, see [Phase 3](#phase-3) |
| 4 | UI prototype with Slint, then a go/no-go decision | done 2026-12-26: no, Android views stay, see ADR-014 |
| 5 | Decisions of the UI | done 2026-12-26, see [Phase 5](#phase-5) |
| 6 | Removal of unused Java | done 2026-12-26, see ADR-019 for what was kept |
| 7 | Logic that was left in Java or in both languages | done 2026-12-28, see [Phase 7](#phase-7) |

## Phase 2

The Java classes keep their API and call the port through JNI
(`termux-jni/src/text_utils.rs` and `urls.rs`).

| Java | Crate | Module in `termux_core` |
|---|---|---|
| `TermuxUrlUtils.extractUrls` | `find-urls-rs` | `urls` |
| `KeyHandler.getCode` | `key-handler-rs` | `key_codes` |
| `ArgumentTokenizer.tokenize` | `argument-tokenizer-rs` | `arguments` |
| `DataUtils.getIntFromString`, `getFloatFromString`, `bytesToHex` | `data-utils-rs` | `conversions` |

Still in Java, for the reasons in ADR-007: the rest of `DataUtils`.
`FilePermissions` and `UrlUtils` were ported too, and removed in phase 6 because
nothing used them, see ADR-019.

## Phase 3

| Step | Content | State |
|---|---|---|
| 1a | `termux.properties` and preferences | done 2026-12-26 |
| 1b | Errors and log | done 2026-12-26 |
| 2 | `FileUtils` and `file/filesystem` | done 2026-12-26 |
| 3 | Shell environment, `AppShell`, `ResultSender` | done 2026-12-26 |
| 4 | `am` sockets, `TermuxInstaller` | done 2026-12-26 |
| 5 | Services, receivers, `TermuxDocumentsProvider` | done 2026-12-26, see ADR-013 for what stays |

| Java | Crate | Module in `termux_app` |
|---|---|---|
| `SharedProperties.getPropertiesFromFile` (format), `TermuxSharedProperties` (values, defaults, error messages) | `properties-rs` | `properties`, `settings` |
| `getDefaultFontSizes`, `changeFontSize` | `preferences-rs` | `preferences` |
| `Error` (log, toast and report texts), `Logger` (stack traces, splitting long messages), `MarkdownUtils` (code, links) | `messages-rs` | `messages` |
| `FileUtils` and `FileTypes` (names, permission texts, file types) | `file-names-rs` | `file_names` |
| `FileUtils` (operations on files), `FileTypes.getFileType` | none, see ADR-010 | `files` |
| `ShellEnvironmentUtils` (names, `termux.env`), `TermuxShellUtils` (interpreter), result formats | `shell-text-rs` | `shell_text` |
| `AppShell` (starting a command, its input and output) | none, see ADR-011 | `process` in `termux_core` |
| `ResultSender` (result files), `FileUtils.writeTextToFile` for UTF-8 | none, see ADR-011 | `results`, `files` |
| `TermuxInstaller` (unpacking the packages) | none, see ADR-012 | `bootstrap` |
| `LocalClientSocket` (reading and sending text) | none, see ADR-012 | `local_socket` in `termux_core` |
| `TermuxService` (notification text, session actions, when to create a shell) | `service-logic-rs` | `service_logic` |
| `TermuxDocumentsProvider` (listing, searching and creating files) | none, see ADR-013 | `documents` |

Android keeps the preferences: the Java classes read and write
`SharedPreferences` directly. The generic `BiMap` helpers of `SharedProperties`
also stay, for apps that use the library.

## Phase 5

| Step | Content | State |
|---|---|---|
| 1 | `TerminalView`: input, scrolling, selection | done 2026-12-26 |
| 2 | `ExtraKeysView`, session drawer, menus | done 2026-12-26 |
| 3 | Settings, help, reports, receiving files | done 2026-12-26, see ADR-017 |
| 4 | Arabic translation, night themes, full screen, DeX | done 2026-12-26, see ADR-018 |

| Java | Crate | Module |
|---|---|---|
| `TerminalView` (keys, size, scrolling) | `view-logic-rs` | `view_logic` in `termux_app` |
| `TerminalView`, `TextSelectionCursorController` (touches, selection) | none, see ADR-015 | `selection` in `termux_render` |
| `ExtraKeysView`, `TerminalExtraKeys`, `TermuxTerminalViewClient`, `TermuxTerminalSessionActivityClient`, `TermuxSessionsListViewController` (decisions) | `interface-logic-rs` | `interface_logic` in `termux_app` |
| `AndroidUtils.getSystemProperties` (device info in reports) | `system-properties-rs` | `system_properties` in `termux_app` |
| `TermuxActivityRootView`, `FullScreenWorkAround` (margin and height for the keyboard) | `layout-logic-rs` | `layout_logic` in `termux_app` |

## Phase 7

See ADR-021. None of these has a rust-anything unit.

| Java | Module |
|---|---|
| `WcWidth` (tables) | `wcwidth` in `termux_core` |
| `TerminalColorScheme`, `TerminalColors` (defaults, parsing, cursor color) | `emulator::colors` in `termux_core` |
| `TermuxFileUtils` (`$PREFIX` and `~/`, parents of working directories) | `termux_paths` in `termux_app` |
| `SELinuxUtils`, `UserUtils.getNameForUidFromLibcore` | `identity` in `termux_app` |

## Contracts that must not change

- Component names, permissions and `sharedUserId` in `app/src/main/AndroidManifest.xml`.
- The `RUN_COMMAND` action and extras, and `TERMUX_SERVICE`, in `TermuxConstants`.
- Preference keys in `TermuxPreferenceConstants`, and `termux.properties` keys in
  `TermuxPropertyConstants`.
- `$PREFIX` and `$HOME` paths in `TermuxConstants`.
- The `am` socket protocol in `AmSocketServer` and `LocalClientSocket`.
- Public classes of `terminal-emulator`, `terminal-view` and `termux-shared`.

## Checking a unit

`record` compiles all sources of the module, so `CLASSPATH` must hold the debug
compile classpath of the Gradle modules, including `android.jar`.

```sh
rust-anything record rust/find-urls-rs --inputs rust/find-urls-rs/inputs.jsonl --messages
rust-anything build rust/find-urls-rs
rust-anything diff rust/find-urls-rs
rust-anything gate rust/find-urls-rs
```

`find-urls-rs` is recorded on a desktop JVM, and `UrlUtilsNativeTest` repeats the
comparison with Android's own regex engine. The other units are recorded on
Android from the Java code kept in `reference/`: add `--profile android --device
<serial>` to `record`. `RustPortCasesTest` replays those recordings on a device
through the public Java classes. `FileUtilsParityTest` runs the operations on
files and their Java original (`app/src/androidTest/java/com/termux/app/original`)
on equal directories, and compares errors and files.
`ShellParityTest` does the same for commands and their result files,
`BootstrapParityTest` for the packages, `SocketTextParityTest` for sockets and
`DocumentsParityTest` for the files that other apps see. `ViewLogicParityTest` in
`terminal-view` compares touches, selection and scrolling, and
`ExtraKeysParityTest` touches on the extra keys. `workload/UrlWorkload.java` is the workload
used with `rust-anything go`.
