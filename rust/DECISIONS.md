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

## ADR-006: Replaced Java is kept as a reference, not shipped
Status: accepted (2026-12-26)
Context: rust-anything needs the original to record from, and the public
classes now call Rust.
Decision: the replaced methods live in `rust/reference/`, outside of all Gradle
modules, and are recorded on Android. They only differ from the shipped
versions where a type cannot cross the bridge: `Optional` for null, and mode
bits for a set of permissions. There is no Java fallback, so these methods need
`libtermux.so`.

## ADR-007: What stays in Java after phase 2
Status: accepted (2026-12-26)
- `getSpaceIndentedString()` and `getTabIndentedString()`: with a huge count the
  original throws an `OutOfMemoryError` that quotes the free memory, which a port
  cannot reproduce. Accepting that difference is up to the owner.
- `getTruncatedCommandOutput()` and `replaceSubStringsInStringArrayItems()`: they
  can split a surrogate pair, which a Rust string cannot hold.
- `clamp()`, `rangedOrDefault()` and the null checks: one comparison each, less
  than the cost of a JNI call.
- Methods that take a `Bundle`, a `URL`, a generic type or the logger.
- `WcWidth`: called for every character, so a JNI call costs more than its work.
  Since ADR-021 its tables come from Rust.

## ADR-008: Settings are interpreted in Rust, stored by Android
Status: accepted (2026-12-26)
Context: `termux.properties` has its own format, defaults and error messages.
`SharedPreferences` belongs to Android and is shared with the plugin apps.
Decision: Rust reads the properties and decides on values and messages. Java
passes in the text and logs. `SharedPreferences` stays in Java.
- Letter case depends on the locale of the user (Turkish `I`), so Java passes
  the lower case text along.
- The format follows Android 16, whose `Properties` treats all of
  `Character.isWhitespace()` as blank, unlike a desktop JVM. Older versions of
  Android may differ in malformed or unusual files.
- Defaults and ranges exist in Rust and as public Java constants.
  `TermuxPropertiesTest` fails if they drift apart.
- Unit tests on a computer load a `libtermux` that Gradle builds for it.

## ADR-009: Texts of errors and the log come from Rust, the log itself stays in Java
Status: accepted (2026-12-26)
Context: `Error`, `Logger` and `MarkdownUtils` mix text formats with Android's
log, toasts and `Throwable`. Most log calls are filtered or a single line.
Decision: Rust writes the texts and splits messages that are too long.
- `Log`, toasts, the log level, printing a `Throwable`, the `Errno` registry and
  `String.format()` with Java arguments stay in Java. The tables of `Errno` move
  with the code that raises them.
- One line entries (`label: value`) stay in Java, since a call into Rust costs
  more than joining them.
- Text crosses as UTF-16, so output that was cut inside a character stays as it is.
- `CrashHandler` passes a crash on to Android even if `libtermux` is missing.
  The report is not written then.
- For a log tag of exactly 4056 characters the original filled the memory. The
  port throws an `IllegalArgumentException`.

## ADR-010: Rust works on files, Java keeps text, objects and the API
Status: accepted (2026-12-26)
Context: `FileUtils` used `java.nio`, Guava and Commons IO. rust-anything compares
only what a function returns, not what it does to files.
Decision: `termux_app::files` does the work and returns the same errors, and the
Java class turns them into `Error`. The original is kept as a device test and
compared on real files.
- Character sets and serialized objects stay in Java. So does the case
  change of file names, which depends on the locale of the user.
- The throwable of an error shows the class and message of the original
  exception, but is a subclass of `IOException` with a stack trace of its own.
- Messages go through a Java method, so the log level applies to them.
- An operation that would wait for the other end of a pipe still does.
- Android 5 to 7: regular files are copied as before (with the time, without the
  mode). The text of an error while deleting is the one of Android 8 and later.
  Neither was tested on such a version.
- Deleting works relative to open directories and never follows a link, like
  Guava's `SecureDirectoryStream`. The first port used full paths, so a directory
  that another program replaced with a link meanwhile could lead it outside. Every
  level of directories needs a file descriptor, as before.

## ADR-011: Rust runs commands, Java keeps their description
Status: accepted (2026-12-26)
Context: `AppShell` used `Runtime.exec()` and two threads that read its output.
Decision: `termux_core::process` starts the command, writes its input and reads
its output with a single loop. `NativeProcess` gives it to Java as a `Process`.
- `ExecutionCommand`, `ResultConfig` and `ResultData` stay in Java: their public
  fields are the API of the plugin apps, and their texts are one line entries
  (ADR-009). So do pending intents, formats of the caller (`String.format()`),
  and what the environment takes from Android packages and preferences.
- A program keeps the signal mask of the thread that starts it, as before.
- `AppShell.getProcess()` has no output streams any more, only the input. The
  output was always read by `AppShell` itself.
- Interrupting a thread that runs a command does not end the wait. Before, the
  command went on without anyone waiting for it.
- `killIfExecuting()` was ported as it was: it marked the command as failed first,
  so it never found one to kill. Fixed afterwards in its own commit. Like
  `kill()`, it ends the command itself and not the programs that it started.
- The id of a command is only freed after Java knows that the command ended, so a
  signal never goes to another process that got the same id. What a command leaves
  behind can keep it in the state "executing" for long after its end.

## ADR-012: Rust unpacks the packages and moves the text of the am socket
Status: accepted (2026-12-26)
Context: `TermuxInstaller` copied the archive of 30 MB to the Java heap. The
socket streams made one native call for every byte.
Decision: `libtermux-bootstrap.so` lends its archive as a direct buffer and
`termux_app::bootstrap` unpacks it. `local_socket::read_text` reads and decodes
the whole text, `sendDataToOutputStream()` sends it with one call.
- Broken archives fail as before, but the zip crate words the reason.
- Rust reads the index at the end of the archive, Java read the entries in order.
- The `closeStreamOnFinish` parameters never closed the socket. They stay unused.
- Java keeps the dialogs and notifications of the installer, the links in
  `~/storage` (paths from Android, one system call each), the loop that accepts
  clients (callbacks of the public API) and the `am` command, a Java library.
- A failed `am` command got a second result with the exit code 0 after the first
  one. Fixed afterwards in its own commit.

## ADR-013: Services and receivers keep their calls to Android
Status: accepted (2026-12-26)
Context: the services mostly copy the extras of intents, hold wake locks and
sessions that are Java objects, and start other components.
Decision: Rust takes the decisions with several outcomes (`service_logic`) and
the work on files of the documents provider (`documents`). What stays in Java:
- `RunCommandService`: reads extras and passes them on. Its checks of paths
  already run in Rust.
- `TermuxService`: the lists of sessions and tasks, wake locks and results.
- `TermuxOpenReceiver`, `SystemEventReceiver`: intents, types from
  `MimeTypeMap`, and conditions of one line that cost less than a native call.
Notes on `documents`:
- `/` has no parent directory. It gets a row, where Java threw a
  `NullPointerException`.
- Java lowers the case of names that are not ASCII, and of all names in Turkish,
  Azerbaijani and Lithuanian, which have rules of their own.
- Ported as it is: a query with capital letters finds nothing, because only the
  names are converted, and a directory that cannot be read ends the search with
  an exception.

## ADR-014: User interface
Status: accepted (2026-12-26): Rust decides, the views of Android stay
Context: the plan asks for a user interface in Rust if it handles Arabic input,
right-to-left layout and TalkBack, and is as fast as the current one.
`prototype/slint/README.md` has the results. Slint 1.19.1 is fast and shows and
edits Arabic text, but has no right-to-left layout and no TalkBack support, and
needs Android 7. egui does not order mixed text.
Decision: keep the views of Android and let Rust own their state and decisions.
Look at Slint again once it has TalkBack support and right-to-left layout.

## ADR-015: Rust decides what the terminal view does
Status: accepted (2026-12-26)
Context: `TerminalView` mixes decisions with calls to Android.
Decision: keys, size and scrolling are in `view_logic`, touches and text selection
in `termux_render::selection`, which reads the screen directly. Java calls both
through `TerminalViewLogic`.
- Java keeps what is a class of Android: `GestureDetector`, `Scroller`,
  `InputConnection`, dead keys (`KeyCharacterMap`), autofill, the popups of the
  selection handles and the toolbar. It also keeps upper case for the shift key,
  because Android has its own version of Unicode.
- The numbers of the selection stay in `TextSelectionCursorController`, whose
  methods are public.
- A scroll asks once whether the program handles the mouse, not for every row.
- Touches use the same layout of Arabic text as the GPU renderer. The comparison
  with Java found two errors in it, now fixed: spaces at the end of a row after an
  explicit direction mark were moved, and marks without any effect made a layout.
- `Bidi.requiresBidi()` of Android misses scripts outside of the basic plane
  (Adlam) and U+2067, so the Canvas renderer shows a row with only those from left
  to right. The GPU renderer and the selection order them. If the Canvas renderer
  draws such a row, touches do not match it.

## ADR-016: Rust decides what extra keys, shortcuts and the session list do
Status: accepted (2026-12-26)
Context: these classes mix decisions with calls to views, dialogs and the service.
Decision: the decisions are in `interface_logic`, which Java calls through
`InterfaceJni`. Java does what the returned numbers say.
- The layout of the extra keys (`ExtraKeysInfo`, `ExtraKeyButton`) stays in Java. It
  is read with `org.json` of Android, whose error messages the user sees, and
  the names and aliases of keys are public maps that callers can pass.
- The shortcuts of `termux.properties` stay in Java. They compare characters in
  lower case, for which Android has its own version of Unicode.
- The context menu stays in Java: it only connects texts with calls to Android.
- `setLongPressRepeatDelay()` still checks the old value instead of the new one.
  This error is from the original.

## ADR-017: Settings, help, reports and received files stay in Java
Status: accepted (2026-12-26)
Context: these screens connect views, intents and preferences of Android. Their
texts, file operations and commands already run in Rust since phase 3.
Decision: port only the reader of `getprop`, whose output reports use.
- The settings only connect keys of `PreferenceDataStore` with `SharedPreferences`.
- The help is a `WebView` with one comparison of addresses.
- A report is a Java `Serializable` with public fields. Cutting its text would
  copy up to 1 MB through JNI to save one `substring()`.
- `FileReceiverActivity` reads streams of a `ContentResolver`, and recognizes
  addresses with `Patterns.WEB_URL` of Android, which changes with its version.
- `FileReceiverActivity` suggests only the last part of a name that another app
  gives, and does not save under a name with `/`. The original saved such a file
  outside of `~/downloads`.

## ADR-018: Rust decides on the space for the keyboard, themes stay in resources
Status: accepted (2026-12-26)
Context: translations and night themes are resources of Android, which picks them
by itself. DeX only needs settings in the manifest.
Decision: port the decisions of `TermuxActivityRootView` (margin above the
keyboard) and `FullScreenWorkAround` (height in full screen) as `layout_logic`.
- Java keeps the views, the times and the last margin. Verbose logs of the root
  view show the numbers of a decision instead of a sentence for each step.
- Reading the night mode stays in Java: it is one comparison, and `NightMode` is a
  public class with constants of `AppCompatDelegate`.
- Messages that were written in the code are now in `strings.xml`, with Arabic
  translations. Log messages and the text of reports stay in English.
- `MessageDialogUtils` still uses a light theme at night, as in the original.
- With `use-fullscreen-workaround` on Android 16 the room for the keyboard is still
  reserved twice, as in the original.

## ADR-019: Unused Java is removed, Canvas and what the plugins use stay
Status: accepted by the owner (2026-12-26)
Context: the release build does not reach some classes of the libraries. The
source of six plugin apps (API, Boot, Float, Styling, Tasker, Widget) was searched
for them.
Decision: remove from the public API what neither the app nor a plugin uses:
`FileAttributes`, `FileKey`, `FileTime`, `FilePermission`, `FilePermissions`,
`NativeDispatcher`, `UnixConstants`, `FileTypes.getFileType(FileAttributes)`,
`UrlUtils`, `StreamGobbler`, `TermuxBootAppSharedPreferences`,
`TermuxStylingAppSharedPreferences` and unused resources. This is an exception to
ADR-002 and breaks other apps that use them.
- What the Java originals in the device tests need moved to
  `app/src/androidTest/java/com/termux/app/original`, with `FileUtilsTests`.
- `TextIOActivity` and `TextIOInfo` stay: Termux:Tasker uses them. So do the
  resources that plugins use.
- The Canvas renderer stays. It draws the terminal when the GPU renderer cannot
  start, for example without OpenGL ES 3.0, and gives the view its text size.
- Unused methods of classes that are still used stay, as part of the public API.
- Classes such as `Logger` and `FileUtils` need `libtermux.so`, which three
  plugins leave out of their package. See "Plugin apps" in the README.

## ADR-020: A file is only replaced once the new one is there
Status: accepted by the owner (2026-12-26)
Context: `copyOrMoveFile()` deleted the destination first, as the original did. The
files were lost if the destination contained the source, if both paths led to the
same file (`/data/data` and `/data/user/0`, or names that differ in the case of
letters on shared storage), or if the copy failed afterwards.
Decision: prepare the new file under a temporary name (`.termux-<pid>-<n>.tmp`) next
to the destination, then replace the destination. This differs from the original on
purpose:
- A directory is not replaced by something in it. This is the new error 254.
- Two paths of one file are the error 251, except for a move that changes the
  case of letters, which renames the file.
- Moving a directory into itself (253) is noticed before anything is deleted.
- If neither the source can be copied nor the destination deleted, the error is
  the one of the source.
- Overwriting by a copy needs space for the old and the new file together.
- If the app is killed in between, the temporary file can stay behind.
- A directory of which only some files can be deleted still loses those.
`FileUtilsParityTest` accepts a difference only if the original lost files and the
port completed the operation or left all files alone, if both failed without a
change, or if only the time of the directory changed.

Known and left as in the original: moving a directory to another file system copies
the targets of its links, and `createSymlinkFile()` deletes the destination first.

## ADR-021: No second copy of logic in Java, no hidden API for what the kernel tells
Status: accepted (2026-12-28)
Context: the owner asked for everything except the user interface in Rust. A review
of the remaining Java found the tables of `WcWidth`, the color scheme and the URL
search written in both languages, the latter as a fallback against ADR-006. SELinux
contexts and user names were read through reflection on hidden classes of Android.
Decision: Java asks Rust for all of these.
- `WcWidth` copies the widths of all code points once (272 KB) and looks them up.
  The Rust tables are now the source, so the scripts that generated them are gone.
- `TerminalColorScheme.updateWith()` throws an `IllegalArgumentException` for a
  color with an index that does not exist (`color300`), no longer an
  `ArrayIndexOutOfBoundsException`.
- `identity` reads `/proc/<pid>/attr/current` and the attribute `security.selinux`,
  and calls `getpwuid_r()`, like Android itself. `SystemIdentityParityTest` compares
  them with the hidden API. It was not run on a device yet.
- `termux_paths` has the rules for `$PREFIX` and `~/`, which were regular expressions.
- `TerminalColors::parse` panicked for `rgb:x`, which any program can send with OSC 4,
  10 or 11, and so ended the app. Java returned "no color", as Rust does now.
- `find-urls-rs` was recorded from `TermuxUrlUtils.findUrls()`, now
  `FindUrlsReference` in `reference/`. Its `rust-anything.json` still names the old
  place and has to be changed before it is recorded again.

What stays in Java besides the user interface: components that Android starts by
name, calls to its API (packages, permissions, intents, preferences, notifications),
the objects of the public API with their one line texts (ADR-009, ADR-011), and the
exceptions of ADR-007. Moving these would only add JNI calls back into Java.

## ADR-022: The reader thread shares the emulator while it parses
Status: accepted (2026-12-28)
Context: the reader thread locked the emulator for up to 256 KB of output. Drawing
and touches waited for all of it, several milliseconds with much output. Unlocking
in between is not enough, since the reader locks again before a waiting thread is
awake.
Decision: it parses 8 KB at a time, and `FairMutex` lets a waiting thread go first.
- Synchronized output (mode 2026) is still parsed without a break, up to the end of
  what was read.
- A frame can show output of a program that does not use this mode up to the end of
  any part. Before, it could end after any read, so programs see no new behaviour.
- The render thread leaves out a frame that looks like the one it shows. It relies on
  the generation of a row, which every write to the row has to change.

## ADR-023: Reading the PTY and parsing run on two threads
Status: accepted (2026-12-29)
Context: a program had to wait for the parser whenever the buffer of the PTY was
full, because one thread did both. That halved the speed of colored text.
Decision: the reader only fills the queue of 64 KB that already existed for sessions
without an emulator, and a parser thread empties it.
- The order of the output needs two locks, `read_lock` and `feed_lock`. Whoever wants
  to read the PTY itself (`flush_attached`) takes both, in this order.
- The parser thread alone keeps the time limit of synchronized output.
- A key press takes one more change of threads until its echo is drawn, less than
  0.1 ms on a computer.

## ADR-024: Shaped rows are cached, finished frames are not
Status: accepted (2026-12-29)
Context: a frame of Arabic took five to seven times as long as one of English, although
all its rows were in the cache: every cell looked at every glyph of its run.
Decision: `ShapedRun` knows which glyphs reach into which cells, and the cache has room
for the runs of a whole screen of mixed text. Plans of HarfBuzz are kept for each font.
Rejected: keeping the draw instances of unchanged rows. A cached frame of Arabic now
costs about as much as one of English, less than 0.1 ms on a computer, and the cursor,
the selection and the colors would all have to be part of the key.

## ADR-025: The parser takes whole characters and sequences, frames stay as they are
Status: accepted (2027-01-01)
Context: `kitten __benchmark__` showed that text which is not ASCII, control sequences
and long strings took two to four times as long as in kitty 0.51.1. Each byte went
through the state machine.
Decision: complete characters and sequences are read from the buffer at once. All
others, like those split between two reads, go through the state machine as before.
- `fast_path_test` compares random output at once and byte by byte. Code that is
  added to one path has to give the same result on the other one.
- `cargo run --release -p termux-core --example pty_speed` measures it.

Rejected after measuring, on a computer and an emulator with 60 Hz:
- Copying only the rows that changed: the copy of the screen takes 1 µs.
- Timing frames with `Choreographer`: no frames wait in a queue. They are shown 6 to
  10 ms after they are drawn, and output 16 to 20 ms after it is written.
- Other priorities of threads: the render thread already has -10 from the thread of
  the interface, and a busy processor made no difference.
A phone, above all one with 120 Hz, can give other results.
