# Porting the TV-player features from NuvioTV 1.2.0 to libmpv

Target: desktop GPUI + libmpv. These items are the parts of NuvioTV 1.2.0 that are tied to
Android's ExoPlayer/Media3 or to Android display APIs. Each one needs a desktop design instead of
a line-by-line Kotlin port. The work is split into independently shippable phases; every phase
has a settings/behaviour switch where the platform can fail.

## Order of work

1. 720p / small-window player UI and subtitle scale.
2. DTS-HD / TrueHD passthrough settings and diagnostics.
3. Frame-rate matching, first through mpv (`display-resample`), then OS refresh-rate switching.
4. Blu-ray BDAV/BDMV source resolution and disc-title picker.
5. Optional fallbacks only if a bundled runtime is missing a decoder/demuxer.

The first two are configuration/UI work around existing libmpv paths. Frame-rate switching and
Blu-ray need new pure-Rust parsing/policy modules and platform-specific code, so they come later.

---

## 1. Player UI at 720p (controls, overlays, subtitles, list picker)

Upstream: Android density/resolution scaling (`PlayerScreen.kt`, player controls, subtitle
styling, list picker Save button).

Current desktop state:

- `apps/desktop-gpui/src/ui_scale.rs` scales the app shell from 1.0 at 1280×820 logical to 1.18.
  The player and HUD deliberately keep the display's own scale (`ui_scale.rs` module comment).
- Player/HUD sizes are hard-coded pixel values: `hud.rs`, `hud/rails.rs`, `hud/panels.rs`,
  `hud/caption_style.rs`, `desktop/player_drawers.rs`, `desktop/next_episode.rs`.
- `apps/desktop-gpui/src/presentation.rs` already converts logical viewports to physical pixels
  and tests Fit/Cover/Zoom; it is the right place to derive a player metric scale.

Plan:

- Add a pure `player_metrics(viewport, scale_factor)` in `presentation.rs` (or a new
  `hud/metrics.rs`), returning a clamped scale for HUD and subtitle sizing. Base it on the
  smaller of logical width/height against the 1280×720 reference, not on DPI alone.
- Keep the video surface at native size; only player chrome, skip prompt, next-episode card,
  chapter title, overlays, and subtitles use the metric scale. Keep a minimum readable size and
  never upscale above the current desktop sizes.
- Apply the scale to:
  - bottom control bar and progress/seek rails,
  - side panels (`hud/panels.rs`, `hud/rails.rs`),
  - caption styling defaults (`hud/caption_style.rs`): font size, outline, shadow, background,
    margins; user custom values still win and are not rewritten.
  - modal/list-picker footers so Save stays on screen: ensure the picker body scrolls and the
    footer is fixed at the bottom at 1280×720 and at 1024×600.
- Add geometry/offscreen tests at 1280×720, 1920×1080 (100% and 150%), 2560×1440: all HUD
  controls remain inside the viewport, minimum focus target stays reachable, subtitles stay in
  the safe area without overlapping controls, and Save is visible without scrolling.
- Verify existing large-window rendering is unchanged (same dimensions at ≥1280×820).

Acceptance: a recorded/automated 1280×720 session shows no clipped controls, oversized captions,
or off-screen list-picker Save button; existing desktop layout tests stay green.

---

## 2. DTS-HD / TrueHD on desktop (libmpv, not custom Android parsers)

Upstream: ExoPlayer passthrough fixes (`mkv-dts-hd-lacing`, `dts-hd/truehd` regression,
`BdavTrueHdReader`, 32-bit ARM TrueHD crash).

Desktop note: libmpv/FFmpeg already decode/parse Matroska and MPEG-TS; the Android readers and
32-bit ARM fixes are not applicable. What is missing in RD is an explicit audio-passthrough
path and diagnostics.

Current state: `crates/nuvio-player/src/mpv_session.rs` builds mpv options without
`audio-spdif`/`audio-exclusive`; `tracks.rs` already formats DTS-HD/TrueHD labels.

Plan:

- Add an `AudioPassthrough` setting to `PlayerInitConfig` / `PlayerSettings` / playback settings
  UI (Off default; Auto; HDMI/SPDIF where the OS/device allows it). Persist per profile and add
  to the settings sync blob with a safe migration for existing profiles.
- Map the setting to libmpv options in `build_mpv_options`:
  - `audio-spdif=ac3,eac3,dts,dts-hd,truehd` when enabled (only codecs the runtime supports),
  - platform-safe output options (`ao=wasapi`/`audio-exclusive` on Windows, `coreaudio` on
    macOS, `pipewire`/`alsa` on Linux) behind a capability check; never force exclusive mode
    unless the user chose it.
  - keep decoded audio fallback working when the receiver refuses a bitstream.
- Improve `mpv_session.rs`/`mpv_errors.rs` diagnostics: expose current `ao`,
  `audio-codec-name`, `audio-params`, `audio-out-params` and passthrough state in the existing
  player diagnostics; map “audio output init / device busy / format rejected” to an actionable
  error instead of a generic playback error.
- Confirm track labels in `tracks.rs` distinguish DTS-HD MA, DTS:X, TrueHD and Atmos.
- Validate with generated/owned samples: MKV with DTS-HD MA (including laced frames) and TrueHD
  + Atmos, plus an AC-3/E-AC-3 fallback. Record whether the runtime can bitstream or only
  decode; if the bundled libmpv lacks a decoder, add a clear unsupported message rather than a
  crash/retry loop.
- Tests: option-building unit tests for each setting/platform, error-mapping tests, manual
  receiver/bitstream checklist on Windows (WASAPI) and macOS (CoreAudio). Linux is best-effort
  per available AO.

Acceptance: playback never crashes or becomes silent when passthrough is rejected; the player
falls back to decoded audio with a readable message; enabled passthrough reaches the receiver
for supported formats.

---

## 3. Frame-rate matching (libmpv policy, then OS display mode)

Upstream: Android `FrameRateUtils.kt` and Media3 frame-rate switching for HLS/MKV/interlaced
video (field rate).

Desktop note: libmpv can pace to the display with `video-sync=display-resample`, but changing
the monitor's refresh rate requires platform APIs. Do mpv pacing first; add OS switching only
as an opt-in later.

Phase 3A — mpv pacing and detection:

- Add a `DisplayRefreshMatch` setting (Off / On when fullscreen / Always) with a sync key.
- Add a pure policy module in `crates/nuvio-player` that reads `container-fps`,
  `video-params/interlaced`, estimated field rate, VFR hints, and the active display refresh
  rate from GPUI (`PlatformDisplay`/window display) and decides: exact match, half/double match,
  or switch candidate. Interlaced 29.97 becomes 59.94 (field rate), matching the TV fix.
- Apply mpv options without fighting Motion Smoothing: when `video-sync=display-resample` is
  chosen, combine with the existing Motion settings deliberately (explicit precedence table)
  and never enable motion interpolation implicitly. Set `video-sync-max-video-change`,
  `display-fps` override when a display rate is known, and reset to `audio` on stop.
- Handle HLS/master playlists and MKV (declared frame rate) and report the chosen target in
  player diagnostics.
- Tests for policy cases (23.976/24/25/29.97/30/50/59.94/60, interlaced field rate, VFR,
  unknown container, HLS without declared fps).

Phase 3B — OS refresh-rate switch (opt-in, platform-gated):

- New platform abstraction (`nuvio-platform` or desktop host):
  - Windows: `EnumDisplaySettingsEx` / `ChangeDisplaySettingsEx` (or `SetDisplayConfig`) on the
    monitor hosting the window; restore previous mode on stop, error, minimize, or display
    change.
  - macOS: `CGDisplayCopyAllDisplayModes` + `CGConfigureDisplayWithDisplayMode`; restore on
    exit/failure.
  - Linux: X11 RandR where available; Wayland only if the compositor exposes a mode switch —
    otherwise keep mpv pacing and hide the setting as unsupported.
- Only switch while fullscreen/foreground; never while windowed/PiP; debounce and fall back to
  the current mode if the switch fails. Log the selected mode and restore result (no URLs).
- Settings toggle: “Switch display refresh rate” (Off default). Tests: policy unit tests plus
  manual hardware checklist per OS; do not claim support for virtual displays/remote desktop.

Acceptance: desktop playback starts smoothly with matching cadence on tested HDR/SDR HLS and
MKV; unsupported compositors show the setting disabled and keep normal playback.

---

## 4. Blu-ray BDAV/BDMV playback and disc title picker

Upstream: `BlurayPlaylistResolver.kt`, `DiscTitle*`, `BdavM2tsDataSource`,
`BdavPgsReader`, `BdavTrueHdReader`, `BlurayClipInfo.kt`.

Desktop design:

- Port the pure parsing part to `crates/nuvio-player/src/bluray.rs`:
  - detect local BDMV/AVCHD folders, `index.bdmv`, `.mpls`, `.m2ts`/`.mts` clips and BDAV
    192-byte transport streams;
  - parse `.mpls` (playlist clips, durations, play items) and `.clpi` metadata for title
    names/languages where available;
  - select the main feature (longest playlist, upstream tie rules), expose all titles sorted
    longest-first; parse HTTP directory listings only after a normal open fails (same
    “probe on failure” rule as TV).
  - This logic is host-independent and unit-testable with synthetic `.mpls`/`.clpi` fixtures;
    port the upstream resolver tests where they exist.
- Playback:
  - First check whether the bundled libmpv has libbluray enabled; if it can open the BDMV/
    `.mpls` directly, use it and keep the Rust parser for title metadata.
  - Otherwise build an ordered EDL/playlist from the resolved `.m2ts` segments (local paths or
    HTTP URLs with Range support) so libmpv presents one seekable timeline. Keep segment
    durations so resume/seek map to the feature timeline, and probe format compatibility
    before declaring failure.
  - BDAV 192-byte M2TS, PGS subtitles, TrueHD/DTS-HD/LPCM are handled by FFmpeg/libmpv; only
    add a custom demuxer/reader if the bundled runtime lacks it (do not port the Android
    readers pre-emptively).
- Disc title picker UI:
  - Player panel listing disc titles when more than one exists, marking the main feature;
    selecting a title replaces the load source. Extras do not update the title's watch
    progress/next-up or count as the feature; returning to the feature resumes its saved
    position. Show title languages if CLPI probing is available.
  - Keep the picker reachable at 720p (uses the metric scale from phase 1).
- Failure/fallback:
  - If playlist parsing fails for all playlists, try opening the `.m2ts` clip directly.
  - If an extra fails/ends, return to the feature at its last position with a toast, matching
    TV behaviour.
- Tests:
  - synthetic BDMV tree fixtures (local + HTTP loopback listing) for resolver, playlist
    duration/seek mapping, missing clips/partial streams;
  - playback smoke with a tiny generated M2TS clip and a generated folder playlist; verify
    seek, duration, audio/subtitle tracks; full feature verification needs an owned Blu-ray
    fixture and hardware check (no sample media in CI).

Acceptance: local BDMV folder and M2TS clips play with a title picker; failed extras do not
corrupt progress; unsupported/missing playlists fall back to direct clip playback.

---

## Implementation status

- **Phase 1 — done.** `presentation::player_scale` shrinks player chrome below 820 logical
  height (1280×720 ≈ 0.878, clamped at 0.75) and stays 1.0 at 1280×820 / 1080p / 1440p. The HUD,
  side rails, next-episode card, skip prompt, drawers and caption panels use the scaled
  `Metrics`/`Ink` sizes. Subtitles get the same per-viewport scale through a live mailbox on
  `Connection`; the saved user style is not rewritten. Tests: `presentation::tests`,
  `hud::tests` metrics and `caption_scale_shrinks`.
- **Phase 2 — done.** `AudioPassthrough` (Off / Auto HDMI / SPDIF) and `AudioExclusive` are
  profile settings, synced in `player_settings` with safe defaults for older profiles, and map
  to `audio-spdif`, platform AO (`wasapi` / `coreaudio` / `pipewire,pulse,alsa`) and optional
  `audio-exclusive`. Decoded fallback stays libmpv's default. Playback diagnostics expose
  `current-ao`, audio params/out-params and the requested `audio-spdif` list; audio device /
  passthrough failures add an actionable hint. Track labels distinguish DTS-HD MA, DTS:X,
  TrueHD and Atmos. Tests: `mpv_session::tests::audio_passthrough_maps…`,
  `mpv_errors::tests::audio_output_failures…`, `tracks::tests`, `video_diagnostics` and
  `services::settings` / `settings_blob` round trips.
- **Phase 3A — done.** `DisplayRefreshMatch` (Off / Fullscreen / Always) is synced and mapped
  to libmpv pacing through `nuvio_player::refresh::decide` (23.976/24/25/29.97/30/50/59.94/60,
  interlaced field rate 29.97→59.94, VFR/unknown rates disabled, switch target reported).
  Motion Smoothing keeps precedence for interpolation; matching only adds display-resample
  while motion is off and sets `video-sync-max-video-change` / `display-fps`. GPUI sends the
  window's refresh rate and fullscreen state through a mailbox. Tests: `refresh::tests`,
  `visuals::tests::refresh_matching_paces…`.
- **Phase 3B — Windows implemented, other platforms gated as unsupported.** The opt-in
  `SwitchDisplayRefresh` toggle (Off default, synced and shown in Playback → Video → Display)
  makes the playback thread call `ChangeDisplaySettingsExW` on the primary display with a
  temporary mode (`CDS_FULLSCREEN`, never registry) when `RefreshMatch::SwitchCandidate`
  applies while fullscreen and visible. The original mode is restored on leaving
  fullscreen/minimising, playback stop/error, switch failure, or player thread drop. Mode
  selection is a pure, tested `pick_mode` (same resolution, closest rate within 0.5 Hz, higher
  bit depth preferred). macOS and X11/Wayland return `Unsupported` and the setting stays
  disabled; those need their platform APIs and hardware verification.
- **Phase 4 — local BDMV playback and title picker wired.** `crates/nuvio-player/src/bluray.rs`
  ports `.mpls` parsing, main-feature and title selection (loop/length/dedupe rules), local
  BDMV folder inspection/resolution (all titles, longest first), `.clpi` stream languages and
  EP-map key frames, BDAV packet detection, HTTP listing/name helpers and internal EDL
  timelines. Opening a local BDMV folder (or its `index.bdmv`/`.mpls`) resolves the feature and
  builds `edl://%seconds%encoded-path;…` for multi-clip titles; `PlayerInitConfig::
  allow_generated_edl` only accepts that internal form when every segment passes the existing
  source allow-list (user-supplied `edl://` stays refused). The player UI gets a Disc titles
  button/panel showing all titles with feature/extra and durations; switching titles saves and
  resumes the feature position, and a failed or ended extra returns to the feature with a
  notice. Remote HTTP probe/title picker, CLPI language display in the picker and title-aware
  watch progress are not wired yet; single `.m2ts`/`.mts` clips still play directly.
- **Phase 5 — not needed so far.** Bundled libmpv already demuxes/decodes BDAV, PGS and
  TrueHD/DTS-HD; no custom decoder fallback has been added.

## Cross-cutting

- Settings: add keys/defaults to `PlayerSettings`, sync allowlist in
  `crates/nuvio-sync/src/settings_blob.rs`, and profile persistence tests; default all new
  behaviours to safe/off values.
- Diagnostics: include refresh target, passthrough state, bluray title/segment count and
  fallback reason in `video_diagnostics.rs` without URLs or credentials.
- Docs/evidence: update `docs/gpui/CURRENT.md` and add a focused native test/checklist entry per
  phase; keep TV-only Android items excluded with a note.
- CI: run unit tests for parser/policy modules on Linux; platform mode-switch code compiles on
  all three targets with unsupported paths returning `Unsupported`; hardware verification stays
  manual.
