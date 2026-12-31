//! Discord fetches artwork outside the app. A local poster cache may wrap a
//! public image in its path or query, but its own address must stay private.
use nuvio_net::target_guard::is_local_ip;
use percent_encoding::percent_decode_str;
use url::{Host, Url};

pub(super) fn public_poster(raw: &str) -> Option<String> {
    let mut candidate = raw.trim().to_owned();
    // Match Nuvio Desktop's limit of two nested image proxies.
    for depth in 0..=2 {
        let (scheme, rest) = candidate.split_once("://")?;
        if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
            || rest.starts_with('/')
            || candidate.contains('\\')
            || candidate.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return None;
        }
        let url = Url::parse(&candidate).ok()?;
        if public_host(url.host()?) {
            let decoded = percent_decode_str(&candidate).decode_utf8_lossy();
            if !url.username().is_empty()
                || url.password().is_some()
                || url.fragment().is_some()
                || nuvio_core::media_source::url_carries_credential(&decoded)
                || nuvio_core::streams::has_likely_expiring_playback_credentials(&decoded)
            {
                return None;
            }
            return Some(candidate);
        }
        if depth == 2 {
            break;
        }
        candidate = embedded_image(&url)?;
    }
    None
}

fn public_host(host: Host<&str>) -> bool {
    match host {
        Host::Domain(name) => {
            const PRIVATE_SUFFIXES: &[&str] = &[
                ".localhost",
                ".local",
                ".localdomain",
                ".lan",
                ".home",
                ".home.arpa",
                ".internal",
                ".ts.net",
            ];
            let name = name.trim_end_matches('.');
            name.contains('.') && !PRIVATE_SUFFIXES.iter().any(|suffix| name.ends_with(suffix))
        }
        Host::Ipv4(ip) => {
            !is_local_ip(ip.into())
                && !ip.is_documentation()
                && !matches!(ip.octets(), [192, 0, 0, _] | [198, 18..=19, ..] | [240..=255, ..])
        }
        Host::Ipv6(ip) => {
            !is_local_ip(ip.into()) && !matches!(ip.segments(), [0x2001, 0xdb8, ..] | [0x100, 0, 0, 0, ..])
        }
    }
}

fn embedded_image(url: &Url) -> Option<String> {
    let path = url.path();
    let lower = path.to_ascii_lowercase();
    for scheme in ["https://", "http://"] {
        if let Some(start) = lower.find(scheme) {
            let rest = &url[url::Position::BeforePath..url::Position::AfterQuery];
            return Some(rest[start..].to_owned());
        }
    }
    for segment in url.path_segments()? {
        let lower = segment.to_ascii_lowercase();
        if lower.starts_with("https%3a%2f%2f") || lower.starts_with("http%3a%2f%2f") {
            return Some(percent_decode_str(segment).decode_utf8().ok()?.into_owned());
        }
    }
    // Ignore unrelated URLs such as the referrer or a redirect target.
    url.query_pairs().find_map(|(key, value)| {
        matches!(
            key.to_ascii_lowercase().as_str(),
            "url" | "u" | "src" | "image" | "img" | "poster" | "target" | "uri" | "file" | "link"
        )
        .then(|| value.into_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_artwork_can_be_wrapped_in_a_local_poster_cache() {
        let image = "https://img.example/poster.jpg?w=500";
        for url in [
            image,
            "http://localhost/poster-cache/poster/https://img.example/poster.jpg?w=500",
            "http://127.0.0.1/poster/https%3A%2F%2Fimg.example%2Fposter.jpg%3Fw%3D500/resize",
            "http://cache.lan/?origin=https://other.example&url=https%3A%2F%2Fimg.example%2Fposter.jpg%3Fw%3D500",
            "http://localhost/poster/http://cache.lan/?poster=https%3A%2F%2Fimg.example%2Fposter.jpg%3Fw%3D500",
        ] {
            assert_eq!(public_poster(url).as_deref(), Some(image), "{url}");
        }
    }

    #[test]
    fn private_or_authenticated_posters_are_omitted() {
        for poster in [
            "file:///home/user/movie.jpg",
            "http://localhost:9000/private",
            "https://media.home.arpa/private",
            "http://192.168.1.1/art",
            "http://[::ffff:127.0.0.1]/art",
            "https://user:pass@img.example/poster.jpg",
            "https://img.example/poster.jpg?api_key=private",
            "https://img.example/poster.jpg?token=private",
            "https://img.example/poster.jpg?%74oken=private",
            "https://img.example/poster.jpg#nuvio-plex=private",
            "http://localhost/?referrer=https://private.example",
            "http://localhost/?url=http://192.168.1.1/art",
            "http://localhost/?url=https%3A%2F%2Fimg.example%2Fart%3Ftoken%3Dprivate",
        ] {
            assert!(public_poster(poster).is_none(), "{poster}");
        }
    }
}
