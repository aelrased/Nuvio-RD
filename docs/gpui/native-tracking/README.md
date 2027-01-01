# Tracking services

Trakt, Simkl and MDBList work here through the release's own code. `apps/desktop-gpui/tracking` compiles
the Tauri modules (`trakt*.rs`, `simkl*.rs`, `mdblist*.rs`, `watch_progress.rs`, `watched.rs`,
`library_membership.rs`, `library_status.rs`, `related.rs`, `tracking*.rs`) without changing them, against a small stand-in for the parts
of Tauri they use. A fix in one of those files reaches both apps.

The same crate compiles the calendar, the similar titles, shuffling, the external players, debrid
(`debrid.rs`), media servers (`servers*.rs` without the relay of their playback), plugins (`plugins.rs`)
and Usenet (`usenet*.rs`).

| File | Role |
| --- | --- |
| `tracking/src/lib.rs` | which files are compiled, and the parts of the Tauri app they expect |
| `tracking/src/host.rs` | state, events and the runtime; the account is never reached from here |
| `tracking/src/profile.rs` | `Profile`: what the native app asks of the services |
| `tracking/src/library.rs`, `title.rs` | the library, wherever it is kept, and what a title's page needs |
| `tracking/src/server.rs`, `plugin.rs`, `news.rs` | media servers, plugins and Usenet, as the native app uses them |
| `src/services/tracking.rs` | opens the services with the profile and turns their events into `Event` |
| `src/services/tracking/playback.rs` | tells the services what is being played |
| `src/services/tracking/library.rs` | saving, removing and the lists of a title |
| `src/desktop/settings/trackers.rs` | Settings → Services → Tracking |
| `src/desktop/library_lists.rs` | the list picker, and the question before a removal that clears more |
| `src/desktop/rating_sheet.rs` | the user's rating on a title's page |

## What it does

- Signs in with the code of each service, and shows who is connected. The keys of the app are those of
  the build (`TRAKT_CLIENT_ID`, `SIMKL_CLIENT_ID`, `MDBLIST_CLIENT_ID`); a build
  without them says so on the card. Trakt uses device authorization with the public client ID.
  Set `TRAKT_REDIRECT_URI` for token refresh if the registered URI differs from `nuvio://auth/trakt`.
  See [build settings](../../installer-review.md#optional-integrations).
- Home, Details, the calendar, resuming and the watched marks read the source chosen for progress.
  Without a connection they read Nuvio's own, as the release does.
- Continue Watching uses the release's rows for every source, next episodes included. Marking a card as
  watched and removing it reach the service.
- Playing a title sends a start, a pause and a stop to every connected service, and a stop with a new
  start after a seek to those that ask for it. Closing the window sends the stop too: closing waits for
  it for 3 seconds at most.
- Saving and removing a title act on the source chosen for the library, and the marks on posters come
  from it. Holding Save, or Manage Lists in a poster's menu, shows every list of Nuvio and of the
  connected services. Simkl asks before a removal that would clear the history and the rating too.
- Marks of a title, an episode, a season or the ones before go through the source in use. A series is
  marked itself once all its released episodes are, but not before the whole history was read.
- Nuvio's own lists follow what is watched (`LibraryStatusAutomation`), once the account's library was read.
- Only what was played counts: a stream that breaks, a source that gives nothing and a seek that never shows a
  picture end nothing.
- The title's page has the user's rating with its sheet, the similar titles of the chosen service and
  the ratings of a connected MDBList account.
- Rewatches are kept by Simkl for its Pro and VIP plans (`src/desktop/rewatch.rs`): the question before a title
  that was finished a while ago, the action and the mark of an episode, `Watch again`, and the card of a run in
  Continue Watching, whose removal ends it.
- Trakt keeps a copy of the account here, and reads it again every five minutes or with `Sync now`. For a profile of an account the
  services are read with the account's activity, every 15 minutes and when the window returns.
- The addons that ask to follow the user hear what the release tells them, by its own `addon_events.rs`: what is
  saved or taken out of the library, watched marks, and the start, the pause and the end of a playback, also in
  another player. The user agrees to it when such an addon is added, here or on another device of the account.
  Until 2026-12-23 only an addon that was added since the app was opened heard of saved titles, over checks of its
  own.
- The account sync stays the only part that talks to the Nuvio account, with the calendar's dates as the
  exception.

Sessions, choices and caches are stored where the release stores them, so both apps can read them.

## Not part of it yet

- Finding out that the network is back does not read the source again.

## Checks

`cargo test tracking` opens the services over a profile in memory: a series watched elsewhere gets its
next episode, a profile shows the history of the service it chose, and every message of the services
has its text. `library_lists` and `rating_sheet` cover the rules of the lists and of the stars.
`services::tracking::playback` covers starts, pauses, seeks, endings, short clips and a
minimised window.

On 2026-12-22 the Windows app was used with made-up servers in place of the three services: signing in
to each, progress and watched marks from Trakt and then from MDBList on Home, resuming at the percentage
of the service, start, pause, seek and stop while playing, closing the window while playing, marking a
card as watched, removing one, hiding an MDBList list, choosing lists of Nuvio, Simkl and MDBList for a
title, rating one, removing one that Simkl had watched and rated, and signing out of Trakt. No real
service was used.

On 2026-12-23 rewatches were tried the same way: turning them on with a plan that has none and with one that has,
an episode marked as watched again, and the question before a finished film.
