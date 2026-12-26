# Slint prototype

A trial of [Slint](https://slint.dev) 1.19.1 as the user interface of the app: a
live terminal with `termux-core` and `termux-render`, extra keys, and a page of
settings in Arabic. The app does not use it, and Gradle does not build it.

```sh
./build-apk.sh          # build/prototype.apk for x86_64; needs NDK r30
adb install -r build/prototype.apk
```

## Results (2026-12-26, emulator with Android 16)

| Condition | Result |
|---|---|
| Terminal in the OpenGL context of Slint | Works, see below |
| Speed | As fast as the app: 60 frames per second with constant output on a desktop GPU, with 310 ms of CPU time per second against 400 |
| Arabic text | Letters, mixed lines and wrapping are right |
| Arabic input | Right in text fields, also while a word is composed |
| Input in the terminal | Works through a hidden text field. A letter got lost once after the keyboard deleted text; Slint has no way to provide an own `InputConnection` |
| Right-to-left layout | **Missing.** Rows are mirrored by hand, and the switch, slider, combo box and text field of Slint stay left-to-right |
| TalkBack | **Missing.** Android sees no element, against 14 in the app. [Pull request 14976](https://github.com/slint-ui/slint/pull/14976) adds it, was open on this day and is not tested here |
| Android versions | **Android 7 or later.** The library needs `AChoreographer`, so it cannot be loaded before. The guide of Slint asks for Android 8 |
| ABIs | Skia is only prebuilt for arm64-v8a and x86_64. The other two would have to build it from source, which was not tried |
| Size | 8.7 MB compressed per ABI, against 2.2 MB for `libtermux.so` |

Not tested: real devices, older versions of Android, TalkBack itself, hardware
keyboards, text selection.

On a software GPU, a frame took 23 ms, of which the terminal needed 3.

## Notes

- Skia is not told that the notifier changes the state of OpenGL.
  `SavedState` in `src/surface.rs` restores it.
- `virtual-keyboard-position` is zero while the keyboard is hidden, so use
  `virtual-keyboard-size`.
- egui 0.38.1 was ruled out from its source: it does not order text of mixed
  direction (`epaint/src/text/unicode.rs`), and has no TalkBack support either.
