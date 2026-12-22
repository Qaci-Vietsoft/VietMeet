# Design: V-Launcher zip packages

- **Layout** (`entry` is relative to the zip root, `/` separators, no spaces or `& ^ % ( )`): Windows `VietMeet.exe`; macOS `VietMeet.app/Contents/MacOS/vietmeet`; Linux `bin/vietmeet`. Windows keeps the exe name `VietMeet.exe` of the installer. Every zip has `LICENSES/` (font licence); the binary is statically linked (`crt-static`) with fonts built in, so no DLLs.
- **Build** `scripts/feco_zip.py pack` zips a staged folder with Python `zipfile`, so names use `/` and the executable bit is kept on every runner (PowerShell `Compress-Archive` does neither reliably).
- **Check** `scripts/feco_zip.py check` lists the zip and compares it with `f-app.toml`: entry present with exact spelling, safe path, executable magic bytes for the OS, executable bit (Linux, macOS), no case-insensitive name collisions, `LICENSES/`, manifest version equal to the workspace crate version.
- **`v-dev validate`** is not run in CI (the tool is built from the private V-Eco repo); the manifest was validated by hand against `crates/feco-manifest`.
- The existing `[scopes]` header stays above `[scopes.profile]` etc., because a unit test looks for it.
