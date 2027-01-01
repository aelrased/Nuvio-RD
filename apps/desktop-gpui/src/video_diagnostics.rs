//! Read only decoder-reported properties. No source/title/track labels, I/O, or logging.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VideoDiagnostics {
    pub codec: Option<String>,
    pub decoded_size: Option<[u32; 2]>,
    pub pixel_format: Option<String>,
    pub hardware_pixel_format: Option<String>,
    pub transfer: Option<String>,
    pub primaries: Option<String>,
    pub matrix: Option<String>,
    pub range: Option<String>,
    pub decoder: Decoder,
    pub audio_codec: Option<String>,
    pub audio_channels: Option<u32>,
    /// Active libmpv audio output driver (`current-ao`).
    pub audio_output: Option<String>,
    pub audio_params_format: Option<String>,
    pub audio_out_params_format: Option<String>,
    pub audio_out_params_channels: Option<u32>,
    /// Requested `audio-spdif` codec list, limited to the known compressed formats.
    pub audio_spdif: Option<String>,
    /// Display refresh matching chosen for the current source (from our policy, not mpv text).
    pub refresh_pacing: bool,
    pub refresh_match: Option<String>,
    /// Nearest standard refresh rate in centihertz (5994 = 59.94 Hz).
    pub refresh_target_c_hz: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Decoder {
    #[default]
    Unknown,
    Software,
    Hardware(String),
}

impl VideoDiagnostics {
    pub(super) fn read_mpv(read: impl Fn(&str) -> String) -> Self {
        // Decoder properties are enums/identifiers, not free-text metadata. Keep
        // unsupported or malformed values unavailable rather than echoing them.
        let token = |name| {
            let value = read(name);
            let value = value.trim();
            (!value.is_empty()
                && value.len() <= 32
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
                && ![
                    "unknown",
                    "none",
                    "auto",
                    "auto-copy",
                    "undefined",
                    "unspecified",
                    "n-a",
                ]
                .iter()
                .any(|unknown| value.eq_ignore_ascii_case(unknown)))
            .then(|| value.to_ascii_lowercase())
        };
        let dimension = |name| {
            read(name)
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|n| *n > 0 && *n <= 65_536)
        };
        let width = dimension("video-dec-params/w");
        let height = dimension("video-dec-params/h");
        let decoded_size = width.zip(height).map(|(width, height)| [width, height]);
        let decoder = if decoded_size.is_none() {
            Decoder::Unknown
        } else {
            match token("hwdec-current").as_deref() {
                Some("no") => Decoder::Software,
                Some(name)
                    if [
                        "videotoolbox",
                        "d3d11va",
                        "dxva2",
                        "vaapi",
                        "vdpau",
                        "nvdec",
                        "cuda",
                        "vulkan",
                        "drm",
                        "mediacodec",
                        "rkmpp",
                        "d3d12va",
                        "mmal",
                    ]
                    .contains(&name.strip_suffix("-copy").unwrap_or(name)) =>
                {
                    Decoder::Hardware(name.into())
                }
                _ => Decoder::Unknown,
            }
        };
        let spdif = read("audio-spdif");
        let mut codecs: Vec<&'static str> = Vec::new();
        for codec in spdif.split(',').map(str::trim) {
            let known = match codec.to_ascii_lowercase().as_str() {
                "ac3" => Some("ac3"),
                "eac3" => Some("eac3"),
                "dts" => Some("dts"),
                "dts-hd" => Some("dts-hd"),
                "truehd" => Some("truehd"),
                _ => None,
            };
            if let Some(known) = known
                && !codecs.contains(&known)
            {
                codecs.push(known);
            }
        }
        let video = decoded_size.is_some();
        Self {
            codec: video.then(|| token("video-format")).flatten(),
            decoded_size,
            pixel_format: video.then(|| token("video-dec-params/pixelformat")).flatten(),
            hardware_pixel_format: video
                .then(|| token("video-dec-params/hw-pixelformat"))
                .flatten(),
            transfer: video.then(|| token("video-params/gamma")).flatten(),
            primaries: video.then(|| token("video-params/primaries")).flatten(),
            matrix: video.then(|| token("video-params/colormatrix")).flatten(),
            range: video.then(|| token("video-params/colorlevels")).flatten(),
            decoder,
            audio_codec: token("audio-codec-name"),
            audio_channels: dimension("audio-params/channel-count").filter(|n| *n <= 64),
            audio_output: token("current-ao"),
            audio_params_format: token("audio-params/format"),
            audio_out_params_format: token("audio-out-params/format"),
            audio_out_params_channels: dimension("audio-out-params/channel-count")
                .filter(|n| *n <= 64),
            audio_spdif: (!codecs.is_empty()).then(|| codecs.join(",")),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_unknown_software_and_reported_hardware_from_preferences() {
        let properties = |backend: &str, width: &str, format: &str| {
            VideoDiagnostics::read_mpv(|name| {
                match name {
                    "video-dec-params/w" => width,
                    "video-dec-params/h" => "2160",
                    "video-dec-params/pixelformat" => format,
                    "video-params/gamma" => "unknown",
                    "video-params/primaries" => "bt.709",
                    "hwdec-current" => backend,
                    _ => "",
                }
                .into()
            })
        };
        assert_eq!(properties("no", "", "yuv420p"), VideoDiagnostics::default());
        let sw = properties("no", "3840", "yuv420p");
        assert_eq!(sw.decoded_size, Some([3840, 2160]));
        assert_eq!(sw.decoder, Decoder::Software);
        assert!(sw.transfer.is_none());
        assert_eq!(sw.primaries.as_deref(), Some("bt.709"));
        assert_eq!(
            properties("auto-copy", "3840", "yuv420p").decoder,
            Decoder::Unknown
        );
        assert_eq!(properties("", "3840", "yuv420p").decoder, Decoder::Unknown);
        let hw = properties("d3d11va-copy", "3840", "https://fixture.invalid/token");
        assert_eq!(hw.decoder, Decoder::Hardware("d3d11va-copy".into()));
        assert!(hw.pixel_format.is_none());
    }

    #[test]
    fn audio_output_and_passthrough_state_are_reported_without_free_text() {
        let diagnostics = VideoDiagnostics::read_mpv(|name| {
            match name {
                "audio-codec-name" => "truehd",
                "audio-params/channel-count" => "8",
                "current-ao" => "wasapi",
                "audio-params/format" => "fltp",
                "audio-out-params/format" => "spdif-truehd",
                "audio-out-params/channel-count" => "8",
                "audio-spdif" => "ac3,eac3,dts,dts-hd,truehd,../bad",
                _ => "",
            }
            .into()
        });
        assert_eq!(diagnostics.audio_codec.as_deref(), Some("truehd"));
        assert_eq!(diagnostics.audio_channels, Some(8));
        assert_eq!(diagnostics.audio_output.as_deref(), Some("wasapi"));
        assert_eq!(diagnostics.audio_params_format.as_deref(), Some("fltp"));
        assert_eq!(
            diagnostics.audio_out_params_format.as_deref(),
            Some("spdif-truehd")
        );
        assert_eq!(diagnostics.audio_out_params_channels, Some(8));
        assert_eq!(
            diagnostics.audio_spdif.as_deref(),
            Some("ac3,eac3,dts,dts-hd,truehd")
        );
        let no_passthrough = VideoDiagnostics::read_mpv(|name| {
            match name {
                "current-ao" => "https://fixture.invalid/token",
                "audio-spdif" => "secret-value",
                _ => "",
            }
            .into()
        });
        assert!(no_passthrough.audio_output.is_none());
        assert!(no_passthrough.audio_spdif.is_none());
    }
}
