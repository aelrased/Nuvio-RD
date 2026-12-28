//! Live TV / IPTV: the shared channel model, M3U playlists, Xtream Codes portals, the EPG of
//! addon channels and ESPN live matches. Ported from NuvioAstra's `services/{livetv,m3u,epg,
//! matches}.rs` and `gtk_ui/xtream.rs` (UI-free).

pub mod adult;
pub mod channels;
pub mod epg;
pub mod m3u;
pub mod matches;
pub mod xmltv;
pub mod xtream;

pub use channels::{Channel, FALLBACK_CATEGORY};
