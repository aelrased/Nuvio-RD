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

## Debian Linux

Requires `dpkg-deb`, GNU `readelf`, and `desktop-file-validate`.
Supported assembly architectures: native GNU/Linux amd64 and arm64 binaries. The tool reads
the linked sonames and glibc ABI from the selected ELF instead of assuming they match the
host. Unmapped sonames are rejected. The package depends on the system libmpv 2 ABI, Vulkan
loader, and font stack instead of silently bundling a host runtime.

```bash
PY=apps/desktop-gpui/tools/package-native/package.py
python3 "$PY" linux --binary /path/to/nuvio-gpui \
  --engine /path/to/nuvio-usenet --output /path/to/new-deb-output
bash apps/desktop-gpui/tools/package-native/smoke-linux.sh \
  /path/to/new-deb-output/nuvio-rd_0.1.0-beta.1_amd64.deb /path/to/nuvio-gpui
# Optional, operator-run installation after reviewing the package:
# sudo apt install /path/to/new-deb-output/nuvio-rd_0.1.0-beta.1_amd64.deb

# AppImage from the same binary and Usenet sidecar:
VERSION=0.1.13 BINARY=/path/to/nuvio-gpui ENGINE=/path/to/nuvio-usenet \
  bash apps/desktop-gpui/tools/package-native/appimage-linux.sh
```

Passing `--engine /path/to/nuvio-usenet` (Linux only) installs the Linux Usenet
sidecar beside the app as `/usr/bin/nuvio-usenet`; omitting it keeps the earlier
DEB contents unchanged. The AppImage script bundles the sidecar the same way.

The desktop entry advertises common local media types and uses one local path (`%f`).
`--enable-protocol` adds a separate `nuvio-gpui:` desktop handler using
`nuvio-rd --open-uri %u`; it does not change user's default association. Enable it only
after verifying the particular binary implements this entry point. The package never
claims the original scheme from the fallback.

### Verified locally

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

Run on macOS with Apple toolchain utilities (`otool`, `lipo`, and `hdiutil`).
Select an x86_64, arm64, or universal Mach-O artifact. To bundle libmpv, select each
required relocatable dylib and its notices explicitly. Dylib architecture slices
must cover the app. A bundle with no selected runtime relies on operator-supplied
libmpv; it is **not** a standalone playback package. A Homebrew build with
hard-coded non-system paths is not suitable for bundling unchanged.

```bash
python3 "$PY" macos --binary /path/to/nuvio-gpui \
  --engine /path/to/nuvio-usenet \
  --runtime /trusted/relocatable/libmpv.2.dylib \
  --runtime-license /trusted/RuntimeNotices.txt --output /path/to/new-dmg-output
# Use --bundle-only to stage an .app for an operator's local signing process.

# On macOS, collect Homebrew/MacPorts libmpv and its non-system dylib closure
# into a flat relocatable directory:
bash apps/desktop-gpui/tools/package-native/stage-macos-runtime.sh \
  --libmpv /path/to/libmpv.2.dylib --output /tmp/macos-runtime \
  --search "/opt/homebrew/lib:/opt/local/lib"
```

Passing `--engine /path/to/nuvio-usenet` installs the pinned macOS Usenet sidecar
inside the bundle at `Contents/MacOS/nuvio-usenet`.

An optional `--enable-protocol` declares only `nuvio-gpui:` for this bundle.
Use only when the selected app handles both launch and subsequent Open URL events.
The script produces local unsigned output. Downloaded unsigned builds are subject to
Gatekeeper. It never requests, stores, or transmits signing secrets. For distribution,
an operator with a Developer ID may sign explicitly (dylibs and other owned nested code
first, then the bundle) using identities already in their Keychain, verify with
`codesign --verify --deep --strict`, and create a local DMG from the signed app with
`hdiutil create -volname 'Nuvio RD' -srcfolder '/path/to/Nuvio RD.app' -format UDZO Nuvio RD.dmg`.
Notarization and stapling require a separate operator-approved process and are not run
by these tools. macOS construction, signing, install, runtime linking, and URL events
were **not** tested here.

## Portable packaging tests

`PYTHONDONTWRITEBYTECODE=1 python3 apps/desktop-gpui/tools/package-native/test_package.py`
runs synthetic tests without installation or network access. No GitHub Actions,
publishing, signing, notarization, or external service calls are part of this milestone.

### Optional engine binaries

The Windows package has the torrent and Usenet engines; Linux and macOS accept the Usenet
sidecar through `--engine /path/to/nuvio-usenet`. The app probes for the vetted sidecar
`nuvio-usenet` (`nuvio-usenet.exe` on Windows) and optional torrent runtime
`libnuvio_engine.so`, `libnuvio_engine.dylib`, or `nuvio_engine.dll` next to the executable
or in a sibling `binaries/` directory. macOS additionally checks the bundle's
`Contents/Resources/binaries` and `Contents/Resources` for Usenet. Do not copy entire sets
of host binaries or credentials into the bundle. Debug-only `NUVIO_USENET_ENGINE` allows an
explicit absolute fixture path; it is not a shipping install or a runtime dependency.

Aligning subtitles by speech needs the libraries of sherpa-onnx 1.13.8 in a folder `audiosync-runtime` next to the
executable: `sherpa-onnx-c-api.dll`, `onnxruntime.dll` and `onnxruntime_providers_shared.dll` on Windows, the same
libraries as `.so` files on Linux. Without them the settings say so, and the other ways to align still work.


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
