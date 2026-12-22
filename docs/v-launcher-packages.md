# Portable packages for the V-Eco store (V-Launcher)

V-Launcher downloads a `.zip`, extracts it and, on **Open**, runs the file named by `entry` in
`f-app.toml`. It never runs an installer. So the release publishes one portable zip per platform
next to the installers (`.exe` installer, `.dmg`, `.deb`), which stay for direct download.

| Platform (`os`-`arch`) | Release asset | `entry` in `integrations/f-eco/f-app.toml` |
|---|---|---|
| windows-x64 | `VietMeet-windows-x64-feco.zip` | `VietMeet.exe` |
| macos-arm64 | `VietMeet-macos-arm64-feco.zip` | `VietMeet.app/Contents/MacOS/vietmeet` |
| linux-x64 | `VietMeet-linux-x64-feco.zip` | `bin/vietmeet` |

Each zip has the executable (the app is one static binary with its fonts built in, so no DLLs),
and `LICENSES/` with the font licence. Windows also has `vietmeet.ico`.

## Submitting to V-Eco

1. Take the three `*-feco.zip` assets from the GitHub release.
2. Put each in a folder named `<os>-<arch>` (unzipped), then
   `v-dev validate --manifest integrations/f-eco/f-app.toml` and
   `v-dev pack --manifest integrations/f-eco/f-app.toml --package <dir> --out dist/`,
   or upload the zips on the app page of the Developer Portal.
3. `version` in `f-app.toml` must equal the desktop crate version and be greater than the version
   already released on V-Eco. Bump both in the release PR; CI fails when they differ.

## Still needed before the store accepts the package

- **Code signing.** V-Eco rejects unsigned Windows (Authenticode) and macOS (Developer ID,
  notarized) packages. The release workflow does not have the certificates: the Windows exe is
  unsigned and the macOS app is ad-hoc signed. Linux needs no signature.
- `privacy_policy` in `f-app.toml` is a placeholder URL; replace it with the real page.
- `license` is `Proprietary`; change it if the app is published under another licence.

## What CI checks

`scripts/feco_zip.py check` runs in the *Desktop release* workflow on every platform: it lists
the zip and fails unless the `entry` for that platform is a file in the zip (exact spelling,
safe path, correct executable type, executable bit on Linux and macOS), names do not collide on
case-insensitive disks, `LICENSES/` is present, and the `f-app.toml` version equals the crate
version. `v-dev validate` is not run in CI, because `v-dev` is not published outside the V-Eco
stack; it was run by hand on the manifest and on a packed Linux package.
