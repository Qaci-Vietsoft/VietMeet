# Change: Publish portable zip packages for V-Launcher

## Process metadata

- **App:** VietMeet (VietSoft / V-Eco).
- **VS-FEAT-01:** `01-doi-chieu-menu-microsoft-google.xlsx`, sheet `VietMeet`, tab Quản trị & Bảo mật, F-Launcher packaging row (`Đợt` MVP). Behaviour of an existing row; no new row.
- **WBS:** packaging and release (DevOps). Code: WBS group to be filled in by the PIC.
- **Branch:** `ci-publish-vlauncher-zip-packages`.

## Why

V-Launcher downloads a zip, extracts it and runs the `entry` file of `f-app.toml`; it never runs an installer. The release only had an installer, a `.dmg` and a `.deb`, so the app could not be installed from the V-Eco store. The manifest in the repo also used guessed keys and did not pass `v-dev validate`.

## What Changes

- The release workflow builds and uploads one zip per platform next to the installers: `VietMeet-windows-x64-feco.zip`, `VietMeet-macos-arm64-feco.zip`, `VietMeet-linux-x64-feco.zip`.
- `f-app.toml` follows the V-Eco schema, lists windows-x64, macos-arm64 and linux-x64 with the `entry` that is inside each zip.
- CI checks each zip against the manifest.
- Short doc `docs/v-launcher-packages.md`.

## Out of Scope

- Code signing (Authenticode, Developer ID, notarization): no certificates yet. V-Eco rejects unsigned packages, so publishing still needs this.
- Publishing to V-Eco (`v-dev publish`), tagging, releasing.
- A real privacy policy page (`privacy_policy` is a placeholder).
