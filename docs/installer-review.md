# Native installers

Use the [native packaging guide](gpui/native-packaging/README.md) for the commands,
required runtime files and platform checks. The packager takes an already built
executable and writes to a new output directory.

Use [Build Desktop Release](publishing.md) for all platforms or run one platform workflow manually. Automatic [pull request checks](testing.md#automatic-github-checks) build disposable local-profile binaries without uploading them. Sign-in builds on `main` use the provider’s published Nuvio client settings.

## Optional integrations

For a manual build with `account` enabled, set the following under **Settings → Secrets and variables → Actions**.
Use **Variables** for the public IDs and URLs. Use **Secrets** for the optional TMDB key to mask it in logs.
Every value compiled into the app can be recovered from it. Supply only values approved for public
distribution. Keep personal TMDB keys in the app’s settings and never supply server credentials or user tokens.

| Name | Where | Purpose |
| --- | --- | --- |
| `TRAKT_CLIENT_ID` | Variables | Trakt device sign-in, tracking and comments |
| `TRAKT_REDIRECT_URI` | Variables | Exact URI registered for token refresh. Defaults to `nuvio://auth/trakt` for development |
| `SIMKL_CLIENT_ID` | Variables | Simkl sign-in |
| `MDBLIST_CLIENT_ID` | Variables | MDBList sign-in |
| `PREMIUMIZE_CLIENT_ID` | Variables | Premiumize device sign-in |
| `IMDB_RATINGS_API_BASE_URL` | Variables | HTTPS base URL for a compatible episode ratings service |
| `TMDB_API_KEY` | Secrets | Redistributable TMDB key for metadata enrichment |

Trakt uses [device authorization](https://developer.trakt.tv/docs/authentication-oauth) without a client
secret. For public releases, use the Production app’s client ID and its registered HTTPS redirect URI.
A Development app limits sign-in to its owner and invited testers.

The build log shows which settings are configured without printing their values.
Missing IDs leave those integrations disabled. Rebuild to pick up changes.
Pull request tests and manual builds with `account` disabled receive none of these values.

## Windows

Run [Build Windows](../.github/workflows/windows-installer.yml) on `main`.
Choose `installer`, `executable` or `both`. Both build profiles use optimizations.
Use `release` for a faster test build or `dist` for extra optimization across
crates when distributing the app. Turn off `account` to build a local profile only.

All builds check the compiled shaders, GUI subsystem and command-line output.
Installer builds also test installation, update and removal. With `both`, the
installer and standalone EXE use the same compiled program and service settings.
The [standalone EXE](gpui/windows-build-variants.md) needs a separate playback runtime.
The optional `verify` checks the window with outbound traffic blocked and tests
the decoder with MSYS2 mpv.

## Linux and macOS

Both workflows default to `dist` with sign-in enabled on `main`. Choose
`release` for a faster build. Turn off `account` to use a local profile only.
Selecting `all` or `both` packages the same executable in every format.

- [Build Linux](linux.md#verify-a-build) can produce [a Debian package, an RPM, an AppImage and a Flatpak](gpui/native-packaging/README.md#linux-packages).
  The first two declare system dependencies including libmpv. The other two include it.
- [Build macOS](../.github/workflows/build-macos.yml) creates an Apple Silicon or Intel
  [app ZIP or disk image](gpui/native-packaging/README.md#macos-app-and-disk-image)
  or one of each. Both include libmpv and the engines. Other branches support local builds only.
  The workflow skips distribution signing and notarization.

## Before distribution

Record the source commit, host, architecture, build options and package hash.
Verify the publisher and platform signature independently. Run the
[desktop checks](testing.md) on a clean host with the intended package.
Building a package leaves publication and [release discovery](updater.md) separate.
