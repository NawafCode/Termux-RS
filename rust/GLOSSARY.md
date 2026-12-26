# Glossary

| Term | Meaning | Rust |
|---|---|---|
| Bootstrap | ZIP with the base packages, unpacked into `$PREFIX` on first start | `termux-bootstrap` |
| Local socket | AF_UNIX server, used by the `am` command | `termux_core::local_socket` |
| Property | A setting in `termux.properties`, edited by the user | `termux_app::properties` |
| Preference | A setting kept by Android, changed in the app | `termux_app::preferences` |
| Transcript | Scrollback plus screen as text | `termux_core::screen` |
| URL search | URLs offered by "Select URL" and opened by a tap | `termux_core::urls` |
| Key code | The bytes a terminal sends for a key, by modifiers and terminal mode | `termux_core::key_codes` |
