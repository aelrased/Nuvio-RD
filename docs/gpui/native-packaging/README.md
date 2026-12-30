# Local native Nuvio RD packaging

`apps/desktop-gpui/tools/package-native/package.py` assembles an explicitly selected,
already-built binary. It does not invoke Cargo, fetch dependencies, upload packages, touch
running app settings, or register itself on the packaging host. Its default output contains
no URL association. The installed name is **Nuvio RD**. The app ID is `io.github.haaihond.NuvioRs`.
Cargo still builds the `nuvio-gpui` target. Packaging installs `nuvio-rd` on Linux,
`Nuvio RD.exe` on Windows and `Nuvio RD.app` on macOS. Existing profile data and
the optional `nuvio-gpui:` link scheme are unchanged. Earlier GPUI development
packages have different install identifiers. Remove those separately to avoid
duplicate launchers.

Run with Python 3.11+ from the repository root. Supply a **new output directory** on each run.
The package version comes from the GPUI Cargo manifest; use a corresponding known build.
The tool records the binary input hash and, for single-file outputs, the package hash.
Application assets, configuration, downloads, credentials, signing identities and test data
are not collected from the host. Branded icons and the project's GPL license are copied from
the source checkout. When including an external runtime, supply its own applicable notices
and comply with its redistribution terms before distributing the resulting package.

## Linux packages

The same formats as Nuvio Desktop, from the same files:

| `--format` | For | Libraries it relies on | Player |
| --- | --- | --- | --- |
| `deb` | Debian 13, Ubuntu 24.04 and newer | Declared by package name | The system's libmpv |
| `rpm` | Fedora, openSUSE and others | Declared by library and symbol version | The system's libmpv |
| `appimage` | Any distribution with glibc 2.39 or newer | Expects a desktop with its graphics driver | Included, as the building Ubuntu has it |
| `tree`, then `flatpak/build.sh` | Any distribution with Flatpak | The GNOME 50 runtime | Included, built as in the official Flatpak |

```bash
TOOLS=apps/desktop-gpui/tools/package-native
python3 "$TOOLS/stage_linux_runtime.py" --output /build/runtime
FILES=(--binary /path/to/nuvio-gpui --licenses /build/runtime/licenses
  --engine /build/runtime/binaries/libnuvio_engine.so --engine /build/runtime/binaries/nuvio-usenet
  --speech-runtime /build/runtime/audiosync-runtime/libonnxruntime.so
  --speech-runtime /build/runtime/audiosync-runtime/libsherpa-onnx-c-api.so)
python3 "$TOOLS/package.py" linux "${FILES[@]}" --output /build/deb
bash "$TOOLS/smoke-linux.sh" /build/deb/nuvio-rd_0.1.0-beta.1_amd64.deb /path/to/nuvio-gpui
python3 "$TOOLS/package.py" linux --format rpm "${FILES[@]}" --output /build/rpm
python3 "$TOOLS/package.py" linux --format appimage "${FILES[@]}" --output /build/appimage \
  --libmpv /usr/lib/x86_64-linux-gnu/libmpv.so.2 \
  --appimagetool /build/runtime/tools/appimagetool --appimage-runtime /build/runtime/tools/appimage-runtime
python3 "$TOOLS/package.py" linux --format tree "${FILES[@]}" --output /build/tree
bash "$TOOLS/flatpak/build.sh" /build/tree/nuvio-rd /build/Nuvio RD-0.1.0-beta.1-x86_64.flatpak
# In disposable containers, with Docker and Flatpak:
bash "$TOOLS/smoke-linux-formats.sh" /build/rpm/*.rpm /build/appimage/*.AppImage /build/*.flatpak
```

`desktop-file-validate` is needed for all of them, `dpkg-deb` for the first, `rpmbuild` for the second, `patchelf`
and Ubuntu's or Debian's own packages for the third, and `flatpak-builder` for the last. The Debian package, the RPM
and the tree can be made for amd64 and arm64 programs, the AppImage for amd64 only. The pinned engines are for amd64.

- `stage_linux_runtime.py` fetches the torrent engine, the Usenet engine, the libraries for speech and the AppImage
  tools, each by a pin (`tools/*-pin.json`, `linux-runtime.json`), and refuses any other file. The engines and the
  libraries for speech can be left out. The app says so in its settings.
- The app is in `/usr/lib/nuvio-rd` with its engines, and `/usr/bin/nuvio-rd` is a link to it. The file `package` in
  that folder says how it was installed, for [the check for updates](../../updater.md).
- The packager reads which libraries and which symbol versions the program and the engines are linked with. It refuses
  a library that it does not know, and never takes one from the computer that builds, except for the AppImage.
- The AppImage includes libmpv with everything it needs that a desktop does not have. The C library, the display and
  the graphics driver are always those of the system. Libraries that talk to the system's drivers and services, such
  as VA-API and PipeWire, come along as a spare only: `AppRun` uses one where the system has none.
  `usr/share/doc/nuvio-rd/libraries` has the package, version and license of each.
- The Flatpak is built from the tree, so it has the same program as the others. The recipe builds the player and its
  libraries from their sources, each by its hash. It can read Downloads. Other files are opened through the portal.

The desktop entry advertises common local media types and uses one local path (`%f`).
`--enable-protocol` adds a separate `nuvio-gpui:` desktop handler using
`nuvio-rd --open-uri %u`; it does not change user's default association. Enable it only
after verifying the particular binary implements this entry point. The package never
claims the original scheme from the fallback.

Tried on 2026-12-28 without the account:

- **Build Linux** installed the RPM on Fedora and openSUSE, found all libraries of the AppImage on Fedora, Arch and
  Debian 13, and started the app and played a video on a virtual X11 display from the Debian package and with the
  libraries of the AppImage.
- On Ubuntu 24.04 with an integrated Intel card, in sessions without a screen on that card, the Debian package, the
  AppImage and the Flatpak opened, decoded a video with VA-API on X11 and Wayland, and ended with code 0. The engines
  answered in each of them.
- The AppImage has 157 MB, the Debian package 51 MB, the Flatpak 47 MB and the RPM 46 MB.

Not tried: a real screen, sound, AMD and NVIDIA cards, opening a file in the Flatpak through the portal.

### Verified locally, with the first Debian package

- Debian 13 build host; package assembled from existing **debug** Linux amd64 executable
  (no release build attempted). Binary SHA-256:
  `ca3e1d4613936340668497628ee249c5c54b0e8b1484c9e8e0d7456acabd2e5f`.
- `nuvio-gpui_0.1.0_amd64.deb` (22,544,876 bytes; recorded smoke package SHA-256
  `581ce60461f58d610b9a339e852fb40721182d739688b8dc4b0b30dde6a236ef`).
  Package hashes can change with staging timestamps. Runtime metadata requires glibc 2.39+,
  libmpv2 and Vulkan. It does not include a libmpv binary.
- `dpkg-deb --extract` and control inspection passed. Packaged executable matched the input
  byte-for-byte; executable/icon/desktop entry/license were the only files. No maintainer
  scripts or symlinks. `desktop-file-validate` passed. The extracted binary answered
  `--help` and returned exit code 1 with the expected message without a display and without
  writing isolated config/data. This did not install dependencies system-wide or test a
  real display, desktop icon lookup, installed playback, or a cold/warm URL association.
  The available host does not provide usable native X11/Wayland IPC for this launch test.
  The optional `smoke-linux.sh … --dpkg-unpack` exercises real unpack/removal in a
  disposable dpkg root when run with an ownership-capable local setup. The unprivileged
  cloud test could not set uid/gid ownership on unpack; it did not alter the host or proceed
  to configuration. Use standard privilege/ownership tooling on a suitable local test host.

## Windows installer

Select `installer` or `both` in [Build Windows](../../../.github/workflows/windows-installer.yml)
on `main` and select **Run workflow**. It collects the
libraries, builds the program, packages both, installs, updates and removes the result on the runner, and keeps the
installer and its hash as an artifact for a week. It publishes nothing. `profile` is `dist` for what others get, or
`release` to try something sooner. `account` chooses whether the program can sign in, with the operator's published
public client settings. The workflow keeps repository secrets out of the executable. Optional services
that need additional credentials stay unavailable in this build. For local configuration see
[the client settings template](../../../.env.example). Values compiled into a binary are readable by anyone who receives it.

Its first run, on 2026-12-23 at `f74dea8a` without the account, passed in 37 minutes, 34 of which built the program.
The profile `release` took 20 to 24 minutes on the same kind of runner. Fetching the crates takes one minute, so a cache
of the downloads saves next to nothing. `build-times-*` of each run shows what each crate took.

The same by hand, after `cargo build --profile dist --locked`:

```powershell
$tools = 'apps/desktop-gpui/tools/package-native'
python "$tools/stage_windows_runtime.py" --output C:/build/runtime
python "$tools/package.py" windows --binary C:/build/nuvio-gpui.exe `
  --runtime C:/build/runtime/libmpv-2.dll --runtime-license "$tools/windows-runtime-notices.txt" `
  --engine C:/build/runtime/binaries/nuvio_engine.dll --engine C:/build/runtime/binaries/nuvio-usenet.exe `
  --speech-runtime C:/build/runtime/audiosync-runtime/sherpa-onnx-c-api.dll `
  --speech-runtime C:/build/runtime/audiosync-runtime/onnxruntime.dll `
  --speech-runtime C:/build/runtime/audiosync-runtime/onnxruntime_providers_shared.dll `
  --licenses C:/build/runtime/licenses --makensis C:/build/runtime/nsis/makensis.exe --output C:/build/package
& "$tools/smoke-installer.ps1" -Installer C:/build/package/Nuvio RD-0.1.0-beta.1-x64-Setup.exe -Folder 'C:\build\try it'
```

- `stage_windows_runtime.py` fetches libmpv, the torrent engine, the Usenet engine, the libraries for speech and NSIS,
  each by a pin (`tools/*-pin.json`, `windows-runtime.json`), and refuses any other file.
- `package.py` takes only files that are named, checks that they are for the same architecture, and reads their import
  tables: whatever is not part of Windows 10 has to be in the package. libmpv's `vsscript.dll` is the one exception; it
  is only loaded for VapourSynth scripts.
- The program has the C++ runtime inside when it is built for others (`static_vcruntime`), as the Tauri app has. A new
  Windows has no `vcruntime140.dll`, and the program did not start without it.
- `smoke-installer.ps1` installs into a new folder, starts the program with nothing but Windows on the path, updates it,
  and removes it. An update while the app is open, and a folder with something else in it, have to be refused.

The installer is for the current user and needs no administrator. It installs over the version before, which first takes
its own files away. Removing it deletes the files it installed by their names, never a folder with something else in it,
and leaves the settings alone. `--enable-protocol` offers a component for `nuvio-gpui:` links, which is not selected by
default.

Tried on 2026-12-23 on Windows 11 with a build that has a data folder of its own: 68 MB for 247 MB installed; the
steps of `smoke-installer.ps1`; the windows of the installer; and from the installed folder a local video with the
libmpv of the package, and Home with an account. Not tried: a Windows without any other program, arm64, links.

Before it is given to others:

- It is not signed, so Windows warns about it (SmartScreen).
- It uses the data folder of the Tauri app, `%APPDATA%\Nuvio RD`, unless `NUVIO_APP_NAME` says otherwise at build time.
- Provide the corresponding source for the distributed build and check the [third-party notices](../../third-party.md).

## macOS app and disk image

Run on macOS with Apple toolchain utilities (`otool`, `lipo`, `codesign` and `hdiutil`).
Select an x86_64, arm64, or universal Mach-O artifact. **Build macOS** makes
one for Apple Silicon and one for Intel, each on a Mac of that kind.

```bash
python3 "$TOOLS/stage_macos_runtime.py" --arch arm64 --output /build/runtime
bash "$TOOLS/package-macos.sh" /path/to/nuvio-gpui /build/runtime /build/dmg
# Use --bundle-only to stage an .app for an operator's local signing process.
bash "$TOOLS/package-macos.sh" /path/to/nuvio-gpui /build/runtime /build/app --bundle-only
python3 "$TOOLS/check_macos_bundle.py" /build/app/Nuvio RD.app
```

- `stage_macos_runtime.py` fetches libmpv with its libraries, the torrent engine, the Usenet engine and the libraries
  for speech, each by a pin (`tools/*-pin.json`, `macos-runtime.json`), and refuses any other file. libmpv and the
  torrent engine are the ones Nuvio Desktop ships. They need macOS 12.
- libmpv is beside the program in `Contents/MacOS`, the libraries for speech are in `audiosync-runtime` there, and the
  engines are in `Contents/Resources/binaries`. That is where the app looks for them.
- `package.py` takes only files that are named, checks that they cover the architecture of the app, and that each
  library they are linked with is part of macOS or in the bundle. A Homebrew build with fixed paths is refused.
- `check_macos_bundle.py` loads each of them from the bundle and asks for its version. It opens no window.
- The bundle gets a signature without an identity (`codesign --sign -`), which seals the app and its libraries as one.
  It says nothing about the publisher, and Gatekeeper still warns.

An optional `--enable-protocol` declares only `nuvio-gpui:` for this bundle.
Use only when the selected app handles both launch and subsequent Open URL events.
Downloaded builds without a Developer ID are subject to Gatekeeper. The script never requests, stores, or transmits signing secrets. For distribution,
an operator with a Developer ID may sign explicitly (dylibs and other owned nested code
first, then the bundle) using identities already in their Keychain, verify with
`codesign --verify --deep --strict`, and create a local DMG from the signed app with
`hdiutil create -volname 'Nuvio RD' -srcfolder '/path/to/Nuvio RD.app' -format UDZO Nuvio RD.dmg`.
Notarization and stapling require a separate operator-approved process and are not run
by these tools. Signing with an identity, an install by hand and URL events were **not** tested here.

## Portable packaging tests

`PYTHONDONTWRITEBYTECODE=1 python3 apps/desktop-gpui/tools/package-native/test_package.py`
runs synthetic tests without installation or network access. No GitHub Actions,
publishing, signing, notarization, or external service calls are part of this milestone.

### Optional engine binaries

All packages have the torrent and Usenet engines. The app probes for the
vetted sidecar `nuvio-usenet` (`nuvio-usenet.exe` on Windows) and optional torrent runtime
`libnuvio_engine.so`, `libnuvio_engine.dylib`, or `nuvio_engine.dll` next to the executable
or in a sibling `binaries/` directory. macOS additionally checks the bundle's
`Contents/Resources/binaries` and `Contents/Resources` for Usenet. Do not copy entire sets
of host binaries or credentials into the bundle. Debug-only `NUVIO_USENET_ENGINE` allows an
explicit absolute fixture path; it is not a shipping install or a runtime dependency.

Aligning subtitles by speech needs the libraries of sherpa-onnx 1.13.8 in a folder `audiosync-runtime` next to the
executable: `sherpa-onnx-c-api.dll`, `onnxruntime.dll` and `onnxruntime_providers_shared.dll` on Windows, the same
libraries as `.so` files on Linux and `.dylib` files on macOS. The packages have them. Without them the settings say so, and the other ways to align still work.


### Frozen Linux M4 audit

A local optimized build produced a 77,985,912-byte x86-64 executable, SHA-256 `a06efae978dd43189a728df75d872b7f5fb20ca8b997059dde545ba64ee6ec55`. The locally staged, protocol-enabled amd64 Debian package was 17,482,872 bytes, SHA-256 `6d026162cdc8ad04b4110963ab729bf431434c43a98cc1c5d5885497ede75377`, requiring glibc >= 2.39 and the listed runtime libraries including libmpv2. The package was extracted into a disposable tree and desktop entries validated; the installed-layout binary exactly matched the build, returned help including `--open-uri`, and exited 1 when no X11/Wayland display was present without creating app data. This is not a successful no-argument graphical startup on a real desktop.

Optional isolated `dpkg --unpack` could not apply file ownership inside the host’s temporary user namespace. Full package-manager install/remove, protocol registration/delivery, and a real compositor run remain unverified. No system package or user configuration was modified, no release was published, and no CI was used.

## M9 optimized Linux package

The M9 release-mode executable was 89,262,904 bytes; its locally built amd64 Debian package was 19,436,940 bytes and declares glibc ≥2.39. The local package smoke validated the exact extracted executable, desktop and dependency metadata, isolated help, and a clean, nonzero no-display startup without writing personal profile data. [Hashes, declared dependencies, exact scope](m9-linux-package.json). No real display launch, installed package, hardware playback, signing or external distribution was verified by this run.

## Local Windows and macOS startup acceptance

Use a fresh disposable local console user named `nuvio-smoke-<1–6 lowercase
letters or digits>`, on a disconnected VM or machine. Do not reconnect or
enter credentials during the run. Supply a trusted existing installed
artifact. The probes perform no installation, signing, upload or download,
and refuse existing Nuvio storage or redirected standard account paths.
Restore the disposable snapshot to repeat.

```powershell
.\apps\desktop-gpui\tools\package-native\smoke-windows.ps1 -Executable 'C:\absolute\Nuvio RD.exe' -TestAccount nuvio-smoke-win -DisposableOffline
```

```sh
sh apps/desktop-gpui/tools/package-native/smoke-macos.sh '/Applications/Nuvio RD.app' nuvio-smoke-mac --disposable-offline
```

Windows uses the actual local SID and OS known folders. macOS requires
a verified local home and a private login Keychain, as both the default
and only search entry. Neither platform accepts fake home paths.
Both check help, invalid-option exit, no-argument process survival, and
a fresh SQLite header. Evidence stays in the disposable home. Record
installer results, visual window state, advancing local decoded frame,
GPU/backend evidence, and uninstall behavior independently on each real OS.
No real Windows/macOS runtime was verified. The portable synthetic
supervisor tests can be run with `sh apps/desktop-gpui/tools/package-native/test-smoke-process.sh`.

The separate Linux native offscreen startup fixture starts from empty argument
parsing and the shipping window entrypoint, with a test-only disposable
profile database instead of OS storage. It checks the Starting and local Home
routes, selected local profile, no playback connection, and main-window
removal; it emits `default-argv-local-home-native.png`. A second test
forces window initialization to fail in the synthetic platform and exercises
the shipping nonzero exit-status/quit handler before the storage factory can
run. These tests are not evidence of installed-program startup on a real
desktop or successful decoding on an OS or physical GPU.
