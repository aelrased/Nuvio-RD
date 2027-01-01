# Downloading Nuvio RD updates

In a build from this repository's platform workflows, go to **Settings → About → Check for updates**. Nuvio RD checks the ten most recent [GitHub releases](https://github.com/aelrased/Nuvio-RD/releases) of Nuvio RD when you click.

1. Choose **Download Nuvio RD** next to the newer version. The filename and download size appear below it. You can follow progress or cancel on the About page.
2. Choose **Show downloaded update** to find the verified installer in your Downloads folder. If a file with that name already exists, move it before retrying.
3. Check the publisher and platform signature, then install the package. The app leaves installation and restart to you.

**Open Nuvio RD releases** opens our GitHub releases page in your browser if you want to read the release notes or download another package.

## How the app selects and verifies a download

A candidate must be a published (not draft) GitHub release of `aelrased/Nuvio-RD` with a numbered version tag such as `v0.1.16` or `v0.1.16-beta.2`, and a matching uploaded installer for your platform and architecture. On Linux a file named `package` beside the program identifies the installed format as `deb`, `rpm`, `appimage` or `flatpak`. A copy without that file accepts any of them in that order. On macOS the app prefers a native disk image over a universal one. The app compares version components numerically, so beta 10 follows beta 9 and plain versions count as beta 0 of that version.

The checker ignores drafts, other prerelease channels and incomplete uploads. Downloads require a GitHub SHA-256 digest and are limited to 2 GiB. The app constructs the download URL from our project, validated tag and exact filename. It checks the byte count and hash before saving the installer under its final name. This verifies that the file matches the GitHub upload. It does not authenticate the publisher.

The AppImage also names the `.zsync` file of the newest beta, so tools such as AppImageUpdate can fetch only what changed. Nuvio RD does not start them.

For a local build, set `NUVIO_GPUI_RELEASE_PAGE` to `https://github.com/aelrased/Nuvio-RD/releases` in the build environment to enable these actions. An unset or different URL leaves them hidden.

- [Release discovery and controls](../apps/desktop-gpui/src/desktop/release_check.rs)
- [Downloads and verification](../apps/desktop-gpui/src/desktop/release_download.rs)
- [Staging files for a release](../apps/desktop-gpui/tools/package-native/RELEASE.md)
