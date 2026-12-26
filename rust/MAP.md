# Port map

Goal: a Rust app in which Java only holds what Android instantiates by name, the
input connection, and the public API of the published libraries. Decisions are
in [DECISIONS.md](DECISIONS.md), port rules in [RULES.md](RULES.md), terms in
[GLOSSARY.md](GLOSSARY.md).

| Phase | Content | State |
|---|---|---|
| 0 | Baseline and contracts | done 2026-12-26 |
| 1 | Local sockets and bootstrap: no C or C++ left | done 2026-12-26 |
| 2 | Pure logic with rust-anything | `findUrls` done; open: `KeyHandler`, `ArgumentTokenizer`, `DataUtils`, `FilePermissions`, `net/url` |
| 3 | App logic and services (`termux-app` crate) | open |
| 4 | UI prototype with Slint, then a go/no-go decision | open |
| 5 | UI port behind a switch | open |
| 6 | Cut-over and removal of unused Java | open |

`KeyHandler` trap: `termux-core/src/emulator/key_handler.rs` numbers the keys
1 to 50 internally. They are not `KeyEvent` codes and must be corrected before
Java calls it.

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

The recording runs on a desktop JVM. `UrlUtilsNativeTest` repeats the comparison
with Android's own regex engine. `workload/UrlWorkload.java` is the workload
used with `rust-anything go`.
