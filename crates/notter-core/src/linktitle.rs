//! Titles for web links pasted into a note, so the note can show "Hotel
//! Lisboa – Rooms" instead of a long address.
//!
//! - Only public http(s) pages are read: `localhost`, private networks and
//!   other local addresses are refused, also when a name only resolves to one
//!   or a redirect leads there.
//! - At most 5 redirects, 5 seconds and the first 512 KB of the page (the
//!   title is in its `<head>`). The request looks like a normal browser's and
//!   says nothing about the user.
//! - The title is the page's `og:title`, else its `<title>`: entities decoded,
//!   spaces tidied, cut to about 120 characters.
//! - Google Maps links need no page: the place's name is in the address
//!   ("📍 Oludeniz Beach"). Short links (maps.app.goo.gl/…) are followed to
//!   the full address first.
//! - YouTube videos: the title comes from YouTube's small oEmbed answer, as
//!   their pages put it after more than 512 KB of scripts.
//!
//! Uses the sync feature's HTTP stack (reqwest + rustls with `ring`).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::OnceLock;
use std::time::Duration;

use reqwest::Url;

/// Longest title kept, in characters (longer ones end in "…").
const MAX_TITLE: usize = 120;
/// Most of a page that is read.
const MAX_BYTES: usize = 512 * 1024;
const MAX_REDIRECTS: usize = 5;
/// Longer addresses aren't read for a place name (real ones are far shorter).
const MAX_URL_BYTES: usize = 8 * 1024;
/// How many of Google's cookie notices in a row are followed to the address
/// they pass on.
const MAX_CONSENT_DEPTH: usize = 3;
/// The longest name of a character reference decoded (between "&" and ";").
const MAX_ENTITY: usize = 32;
const TIMEOUT: Duration = Duration::from_secs(5);
/// A common desktop browser: some sites turn other programs away.
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                          (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36";

/// The title to show for a link to `url`, or None (not a public web page, no
/// title, offline, too slow, …).
pub async fn link_title(url: &str) -> Option<String> {
    let url = Url::parse(url.trim()).ok()?;
    if !allowed(&url) {
        return None;
    }
    if let Some(place) = maps_place_name(&url) {
        return Some(pin(&place));
    }
    if is_youtube_video(&url) {
        return youtube_title(&url).await;
    }
    let response = get(url).await?;
    // A short link to a place: the name is in the address it led to.
    let final_url = response.url().clone();
    if let Some(place) = maps_place_name(&final_url) {
        return Some(pin(&place));
    }
    let (content_type, body) = read_start(response).await?;
    if !content_type.is_empty() && !content_type.contains("html") {
        return None; // a PDF, a picture, …
    }
    let title = html_title(&decode_body(&body, &content_type))?;
    // A Maps page without a place in its address is just called "Google Maps".
    if is_google_maps(&final_url) && title.eq_ignore_ascii_case("google maps") {
        return None;
    }
    Some(title)
}

fn pin(place: &str) -> String {
    format!("📍 {}", cut(place))
}

/// youtube.com/watch?v=…, /shorts/…, /live/…, youtu.be/….
fn is_youtube_video(url: &Url) -> bool {
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    let path = url.path();
    match host
        .strip_prefix("www.")
        .or_else(|| host.strip_prefix("m."))
        .unwrap_or(&host)
    {
        "youtu.be" => path.len() > 1,
        "youtube.com" => {
            path == "/watch" || path.starts_with("/shorts/") || path.starts_with("/live/")
        }
        _ => false,
    }
}

/// YouTube puts a video's title after about 850 KB of scripts; its oEmbed
/// answer (a little JSON) has it straight away.
async fn youtube_title(video: &Url) -> Option<String> {
    let api = Url::parse_with_params(
        "https://www.youtube.com/oembed",
        &[("format", "json"), ("url", video.as_str())],
    )
    .ok()?;
    let (_, body) = read_start(get(api).await?).await?;
    let json: serde_json::Value = serde_json::from_slice(&body).ok()?;
    tidy(json.get("title")?.as_str()?)
}

// ------------------------------------------------------------------- network

async fn get(url: Url) -> Option<reqwest::Response> {
    client()?.get(url).send().await.ok()
}

/// A successful response's content type (lowercase) and the start of its
/// body: up to the end of the page's `<head>`, at most MAX_BYTES.
async fn read_start(mut response: reqwest::Response) -> Option<(String, Vec<u8>)> {
    if !response.status().is_success() {
        return None;
    }
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut body: Vec<u8> = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        let seen = body.len().saturating_sub(6);
        body.extend_from_slice(&chunk);
        if body.len() >= MAX_BYTES || contains_ignore_case(&body[seen..], b"</head") {
            break;
        }
    }
    body.truncate(MAX_BYTES);
    Some((content_type, body))
}

fn client() -> Option<&'static reqwest::Client> {
    static CLIENT: OnceLock<Option<reqwest::Client>> = OnceLock::new();
    CLIENT.get_or_init(|| build_client().ok()).as_ref()
}

fn build_client() -> reqwest::Result<reqwest::Client> {
    // Same TLS setup as sync (no-op if a provider is already installed).
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::ACCEPT,
        reqwest::header::HeaderValue::from_static(
            "text/html,application/xhtml+xml;q=0.9,*/*;q=0.5",
        ),
    );
    #[allow(unused_mut)]
    let mut builder = reqwest::Client::builder()
        // Never through a proxy: the proxy would look the name up, past the
        // check that it's a public address (PublicOnly).
        .no_proxy()
        .timeout(TIMEOUT)
        .user_agent(USER_AGENT)
        .default_headers(headers)
        .dns_resolver(PublicOnly)
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() > MAX_REDIRECTS {
                attempt.error("too many redirects")
            } else if !allowed(attempt.url()) {
                attempt.error("not a public web address")
            } else {
                attempt.follow()
            }
        }));
    // Android: Mozilla's root certificates, like sync.
    #[cfg(target_os = "android")]
    {
        let certs = webpki_root_certs::TLS_SERVER_ROOT_CERTS
            .iter()
            .map(|der| reqwest::tls::Certificate::from_der(der.as_ref()))
            .collect::<reqwest::Result<Vec<_>>>()?;
        builder = builder.tls_certs_only(certs);
    }
    builder.build()
}

/// Looks names up as usual but keeps only public addresses, so a name that
/// points into the local network can't be used to reach it.
struct PublicOnly;

impl reqwest::dns::Resolve for PublicOnly {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await?
                .filter(|a| public_ip(a.ip()))
                .collect();
            if addrs.is_empty() {
                return Err("not a public web address".into());
            }
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// An http(s) address on the public internet (as far as the address shows).
fn allowed(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https") && url.host_str().is_some_and(public_host)
}

fn public_host(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = bare.parse::<IpAddr>() {
        return public_ip(ip);
    }
    const LOCAL: [&str; 6] = [
        "localhost",
        "local",
        "localdomain",
        "internal",
        "lan",
        "home.arpa",
    ];
    host.contains('.')
        && !LOCAL
            .iter()
            .any(|s| host == *s || host.strip_suffix(s).is_some_and(|h| h.ends_with('.')))
}

fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return public_v4(v4);
            }
            let s = v6.segments();
            // NAT64 (IPv6-only mobile networks): the IPv4 address is inside.
            if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
                return public_v4(Ipv4Addr::new(
                    (s[6] >> 8) as u8,
                    s[6] as u8,
                    (s[7] >> 8) as u8,
                    s[7] as u8,
                ));
            }
            !(s[..6] == [0; 6] // ::, ::1, old IPv4-compatible
                || v6.is_multicast()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || (s[0] == 0x2001 && s[1] == 0x0db8)) // documentation
        }
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_multicast()
        || a == 0
        || a >= 240
        || (a == 100 && (64..128).contains(&b)) // carrier-grade NAT
        || (a == 198 && (b == 18 || b == 19)) // benchmarking
        || (a == 192 && b == 0 && c == 0))
}

fn contains_ignore_case(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle))
}

// ---------------------------------------------------------------- page text

/// The page as text: UTF-8, or Windows-1252 (Latin-1) when the page says so.
fn decode_body(body: &[u8], content_type: &str) -> String {
    let declared = charset(content_type).or_else(|| {
        let start = String::from_utf8_lossy(&body[..body.len().min(4096)]).to_ascii_lowercase();
        charset(&start)
    });
    let western = declared.is_some_and(|c| {
        [
            "iso-8859-1",
            "iso8859-1",
            "latin1",
            "windows-1252",
            "cp1252",
            "us-ascii",
            "iso-8859-15",
        ]
        .contains(&c.as_str())
    });
    if western {
        body.iter().map(|&b| cp1252(b)).collect()
    } else {
        String::from_utf8_lossy(body).into_owned()
    }
}

/// The value of the first `charset=` in `text` (already lowercase).
fn charset(text: &str) -> Option<String> {
    let at = text.find("charset=")? + "charset=".len();
    let value: String = text[at..]
        .trim_start_matches(['"', '\''])
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
        .collect();
    (!value.is_empty()).then_some(value)
}

/// A Windows-1252 byte as a character (what browsers do for Latin-1 pages too).
fn cp1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    if (0x80..0xa0).contains(&b) {
        HIGH[(b - 0x80) as usize]
    } else {
        b as char
    }
}

/// The title of an HTML page: its `og:title`, else its `<title>`.
pub fn html_title(html: &str) -> Option<String> {
    // ASCII lowercase keeps every byte where it was, so positions match `html`.
    let lower = html.to_ascii_lowercase();
    let end = lower.find("</head").unwrap_or(lower.len());
    let (html, lower) = (&html[..end], &lower[..end]);
    og_title(html, lower).or_else(|| title_tag(html, lower))
}

fn og_title(html: &str, lower: &str) -> Option<String> {
    let mut at = 0;
    while let Some(i) = lower[at..].find("<meta") {
        let (attrs, end) = attributes(html, at + i + "<meta".len());
        at = end;
        let is_og = attrs.iter().any(|(k, v)| {
            (k == "property" || k == "name") && v.trim().eq_ignore_ascii_case("og:title")
        });
        if let Some(title) = attrs
            .iter()
            .find(|(k, _)| is_og && k == "content")
            .and_then(|(_, v)| clean(v))
        {
            return Some(title);
        }
    }
    None
}

fn title_tag(html: &str, lower: &str) -> Option<String> {
    let mut at = 0;
    while let Some(i) = lower[at..].find("<title") {
        let after = at + i + "<title".len();
        at = after;
        // "<title>" or "<title lang=…>", not "<titlebar>".
        if lower[after..].starts_with(|c: char| c == '>' || c.is_ascii_whitespace()) {
            let (_, end) = attributes(html, after);
            let start = (end + 1).min(html.len());
            let close = lower[start..].find("</title")? + start;
            return clean(&html[start..close]);
        }
    }
    None
}

/// The attributes of a tag, read from just after its name up to its `>`
/// (names lowercased, values as written), and where that `>` is.
fn attributes(s: &str, from: usize) -> (Vec<(String, String)>, usize) {
    let b = s.as_bytes();
    let mut i = from;
    let mut out = Vec::new();
    loop {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/' || b[i] == b'=') {
            i += 1;
        }
        if i >= b.len() || b[i] == b'>' {
            return (out, i.min(b.len()));
        }
        let name_start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'>' | b'/') {
            i += 1;
        }
        let name = s[name_start..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let start = i + 1;
                let end = s[start..].find(b[i] as char).map_or(b.len(), |e| start + e);
                value = s[start..end].to_string();
                i = (end + 1).min(b.len());
            } else {
                let start = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                    i += 1;
                }
                value = s[start..i].to_string();
            }
        }
        out.push((name, value));
    }
}

/// Entities decoded, runs of spaces and line breaks made one space, cut to
/// MAX_TITLE characters; None if nothing is left.
fn clean(raw: &str) -> Option<String> {
    tidy(&decode_entities(raw))
}

/// Runs of spaces and line breaks made one space, cut to MAX_TITLE characters.
fn tidy(text: &str) -> Option<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then(|| cut(&text))
}

fn cut(text: &str) -> String {
    if text.chars().count() <= MAX_TITLE {
        return text.to_string();
    }
    let mut out: String = text.chars().take(MAX_TITLE - 1).collect();
    // End at a word when one ends near the limit.
    if let Some(space) = out.rfind(' ')
        && space > out.len() * 2 / 3
    {
        out.truncate(space);
    }
    let out = out.trim_end_matches(|c: char| c.is_whitespace() || ",;:|-–—·".contains(c));
    format!("{out}…")
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        // The ";" ending a reference comes soon: look no further.
        let semi = rest.as_bytes()[1..]
            .iter()
            .take(MAX_ENTITY + 1)
            .position(|&c| c == b';')
            .map(|e| e + 1);
        match semi.and_then(|e| entity(&rest[1..e]).map(|c| (c, e))) {
            Some((c, e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Common named references, plus every Latin-1 letter (À…ÿ, in order).
const NAMED: [(&str, char); 36] = [
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
    ("nbsp", ' '),
    ("ensp", ' '),
    ("emsp", ' '),
    ("thinsp", ' '),
    ("ndash", '–'),
    ("mdash", '—'),
    ("hellip", '…'),
    ("lsquo", '‘'),
    ("rsquo", '’'),
    ("sbquo", '‚'),
    ("ldquo", '“'),
    ("rdquo", '”'),
    ("bdquo", '„'),
    ("laquo", '«'),
    ("raquo", '»'),
    ("lsaquo", '‹'),
    ("rsaquo", '›'),
    ("bull", '•'),
    ("middot", '·'),
    ("copy", '©'),
    ("reg", '®'),
    ("trade", '™'),
    ("deg", '°'),
    ("euro", '€'),
    ("pound", '£'),
    ("yen", '¥'),
    ("cent", '¢'),
    ("sect", '§'),
    ("iexcl", '¡'),
    ("iquest", '¿'),
    ("plusmn", '±'),
];
const LATIN1: [&str; 64] = [
    "Agrave", "Aacute", "Acirc", "Atilde", "Auml", "Aring", "AElig", "Ccedil", "Egrave", "Eacute",
    "Ecirc", "Euml", "Igrave", "Iacute", "Icirc", "Iuml", "ETH", "Ntilde", "Ograve", "Oacute",
    "Ocirc", "Otilde", "Ouml", "times", "Oslash", "Ugrave", "Uacute", "Ucirc", "Uuml", "Yacute",
    "THORN", "szlig", "agrave", "aacute", "acirc", "atilde", "auml", "aring", "aelig", "ccedil",
    "egrave", "eacute", "ecirc", "euml", "igrave", "iacute", "icirc", "iuml", "eth", "ntilde",
    "ograve", "oacute", "ocirc", "otilde", "ouml", "divide", "oslash", "ugrave", "uacute", "ucirc",
    "uuml", "yacute", "thorn", "yuml",
];

fn entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse().ok()?,
        };
        // Old pages write Windows-1252 quotes as &#146; and the like.
        return match code {
            0 => None,
            0x80..=0x9f => Some(cp1252(code as u8)),
            _ => char::from_u32(code),
        };
    }
    if let Some((_, c)) = NAMED.iter().find(|(n, _)| *n == name) {
        return Some(*c);
    }
    let i = LATIN1.iter().position(|n| *n == name)?;
    char::from_u32(0xc0 + i as u32)
}

// --------------------------------------------------------------- Google Maps

/// Whether `url` is a Google Maps page (google.com/maps…, maps.google.de/…).
pub fn is_google_maps(url: &Url) -> bool {
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    (google_domain(host) && url.path().starts_with("/maps"))
        || host.strip_prefix("maps.").is_some_and(google_domain)
}

/// google.com, google.de, google.co.uk, google.com.tr, …
fn google_domain(host: &str) -> bool {
    host.strip_prefix("google.").is_some_and(|tld| {
        let parts: Vec<&str> = tld.split('.').collect();
        parts.len() <= 2
            && parts
                .iter()
                .all(|p| (2..=3).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_lowercase()))
    })
}

/// The place a Google Maps link shows, from the address alone:
/// `/maps/place/<name>/…`, `/maps/search/<query>/…`, `?api=1&query=…` or
/// `?q=…`. None for other links and for bare coordinates.
pub fn maps_place_name(url: &Url) -> Option<String> {
    place_name(url, 0)
}

/// [`maps_place_name`], `depth` cookie notices in.
fn place_name(url: &Url, depth: usize) -> Option<String> {
    if url.as_str().len() > MAX_URL_BYTES {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    // Google's cookie notice (in Europe) carries the real address along
    // (followed only a few times: a notice for a notice for … isn't real).
    if host.strip_prefix("consent.").is_some_and(google_domain) {
        if depth >= MAX_CONSENT_DEPTH {
            return None;
        }
        let next = url.query_pairs().find(|(k, _)| k == "continue")?.1;
        return place_name(&Url::parse(&next).ok()?, depth + 1);
    }
    if !is_google_maps(url) {
        return None;
    }
    let segments: Vec<&str> = url.path_segments().map(|s| s.collect()).unwrap_or_default();
    let from_path = segments
        .windows(3)
        .find(|w| w[0] == "maps" && (w[1] == "place" || w[1] == "search"))
        .map(|w| w[2])
        .filter(|s| !s.is_empty() && !s.starts_with('@') && !s.starts_with("data="))
        .map(decode_component);
    let name = from_path.or_else(|| {
        url.query_pairs()
            .find(|(k, _)| k == "query" || k == "q")
            .map(|(_, v)| v.into_owned())
    })?;
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    name.chars().any(char::is_alphabetic).then_some(name)
}

/// A path segment as text: "+" is a space, "%C3%96" is "Ö".
fn decode_component(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => match (hex(b[i + 1]), hex(b[i + 2])) {
                (Some(h), Some(l)) => {
                    out.push((h * 16 + l) as u8);
                    i += 2;
                }
                _ => out.push(b'%'),
            },
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn maps(url: &str) -> Option<String> {
        maps_place_name(&Url::parse(url).unwrap())
    }

    #[test]
    fn maps_place_names_come_from_the_address() {
        assert_eq!(
            maps("https://www.google.com/maps/search/?api=1&query=Oludeniz+Beach").as_deref(),
            Some("Oludeniz Beach")
        );
        assert_eq!(
            maps("https://www.google.com/maps/place/Oludeniz+Beach/@36.5498,29.1179,15z/data=!3m1!4b1").as_deref(),
            Some("Oludeniz Beach")
        );
        assert_eq!(
            maps("https://www.google.com/maps/place/%C3%96l%C3%BCdeniz/@36.55,29.11,15z")
                .as_deref(),
            Some("Ölüdeniz")
        );
        assert_eq!(
            maps("https://www.google.com/maps/search/pizza+near+Fethiye/@36.6,29.1,13z").as_deref(),
            Some("pizza near Fethiye")
        );
        assert_eq!(
            maps("https://maps.google.com/?q=Eiffel+Tower").as_deref(),
            Some("Eiffel Tower")
        );
        assert_eq!(
            maps("https://www.google.co.uk/maps?q=Big%20Ben").as_deref(),
            Some("Big Ben")
        );
        assert_eq!(
            maps("https://maps.google.com/maps?q=Caf%C3%A9+de+Flore").as_deref(),
            Some("Café de Flore")
        );
        // Google's cookie notice passes the address on.
        assert_eq!(
            maps("https://consent.google.com/m?continue=https://www.google.com/maps/place/Louvre/%4048.86,2.33,17z&gl=FR")
                .as_deref(),
            Some("Louvre")
        );
    }

    #[test]
    fn maps_links_without_a_place_have_no_name() {
        assert_eq!(maps("https://www.google.com/maps/@36.55,29.11,15z"), None);
        assert_eq!(maps("https://maps.google.com/?q=36.55,29.11"), None);
        assert_eq!(
            maps("https://www.google.com/maps/dir/Fethiye/Oludeniz"),
            None
        );
        assert_eq!(maps("https://maps.app.goo.gl/AbCdEf123"), None);
        assert_eq!(maps("https://example.com/maps/place/Somewhere"), None);
        assert_eq!(maps("https://notgoogle.com/maps/place/Somewhere"), None);
        assert_eq!(maps("https://www.google.com/search?q=hotels"), None);
    }

    #[test]
    fn titles_prefer_og_title_then_the_title_tag() {
        let page = r#"<!doctype html><html><head>
            <title>Fallback</title>
            <meta content="Hotel Lisboa &amp; Spa &#8211; Rooms" property="og:title">
            </head><body><title>not this</title></body></html>"#;
        assert_eq!(
            html_title(page).as_deref(),
            Some("Hotel Lisboa & Spa – Rooms")
        );

        let page = "<HTML><HEAD><TITLE data-rh='true'>\n  Caf&eacute; \t Central&nbsp;&rsquo;s\n menu </TITLE></HEAD>";
        assert_eq!(html_title(page).as_deref(), Some("Café Central ’s menu"));

        // An empty og:title doesn't count; "name" works like "property".
        let page = r#"<meta property="og:title" content="  "><meta name='og:title' content='Named'><title>T</title>"#;
        assert_eq!(html_title(page).as_deref(), Some("Named"));
        let page = r#"<meta property="og:title" content=""><title>Only title</title>"#;
        assert_eq!(html_title(page).as_deref(), Some("Only title"));

        // Quotes and ">" inside attribute values, numeric and hex references.
        let page = r#"<meta name="description" content="a > b"><meta property="og:title" content='It&#39;s &#x2014; "quoted"'>"#;
        assert_eq!(html_title(page).as_deref(), Some("It's — \"quoted\""));

        assert_eq!(
            html_title("<html><head><titlebar>x</titlebar></head></html>"),
            None
        );
        assert_eq!(html_title("<title>   </title>"), None);
        assert_eq!(html_title("<title>never closed"), None);
        assert_eq!(html_title("no html at all"), None);
    }

    #[test]
    fn long_titles_are_cut_at_a_word() {
        let long = "word ".repeat(60);
        let title = html_title(&format!("<title>{long}</title>")).unwrap();
        assert!(title.chars().count() <= MAX_TITLE, "{title}");
        assert!(title.ends_with("word…"), "{title}");
        let one = "x".repeat(300);
        let title = html_title(&format!("<title>{one}</title>")).unwrap();
        assert_eq!(title.chars().count(), MAX_TITLE);
    }

    #[test]
    fn pages_in_western_encodings_are_read() {
        let body = b"<title>Caf\xe9 \x93Central\x94</title>";
        assert_eq!(
            decode_body(
                body,
                "text/html; charset=ISO-8859-1"
                    .to_ascii_lowercase()
                    .as_str()
            ),
            "<title>Café “Central”</title>"
        );
        let body = b"<meta charset=\"windows-1252\"><title>Gr\xfc\xdfe</title>";
        assert_eq!(
            html_title(&decode_body(body, "text/html")).as_deref(),
            Some("Grüße")
        );
        let utf8 = "<title>Ölüdeniz 🏖️</title>";
        assert_eq!(
            decode_body(utf8.as_bytes(), "text/html; charset=utf-8"),
            utf8
        );
        assert_eq!(
            decode_entities("&#146;s &bogus; & &amp"),
            "’s &bogus; & &amp"
        );
    }

    #[test]
    fn only_public_web_addresses_are_read() {
        let ok = |u: &str| allowed(&Url::parse(u).unwrap());
        assert!(ok("https://example.com/page"));
        assert!(ok("http://8.8.8.8/"));
        assert!(ok("https://[2606:4700:4700::1111]/"));
        assert!(ok("https://www.google.com/maps"));
        for bad in [
            "ftp://example.com/file",
            "file:///etc/passwd",
            "http://localhost:8080/",
            "http://app.localhost/",
            "http://printer.local/",
            "http://intranet/",
            "http://router.lan/",
            "http://127.0.0.1/",
            "http://2130706433/", // 127.0.0.1 written as a number
            "http://10.1.2.3/",
            "http://172.16.0.1/",
            "http://192.168.1.1/",
            "http://169.254.169.254/latest/meta-data/",
            "http://100.64.0.1/",
            "http://0.0.0.0/",
            "http://[::1]/",
            "http://[fe80::1]/",
            "http://[fd00::1]/",
            "http://[::ffff:192.168.0.1]/",
            "http://[64:ff9b::a00:1]/",
        ] {
            assert!(!ok(bad), "{bad} should be refused");
        }
        assert!(public_ip("64:ff9b::808:808".parse().unwrap()));
    }

    #[test]
    fn youtube_videos_are_recognised() {
        let yt = |u: &str| is_youtube_video(&Url::parse(u).unwrap());
        assert!(yt("https://www.youtube.com/watch?v=dQw4w9WgXcQ"));
        assert!(yt("https://m.youtube.com/watch?v=dQw4w9WgXcQ&t=42"));
        assert!(yt("https://youtu.be/dQw4w9WgXcQ"));
        assert!(yt("https://www.youtube.com/shorts/abc123"));
        assert!(!yt("https://www.youtube.com/"));
        assert!(!yt("https://www.youtube.com/@SomeChannel"));
        assert!(!yt("https://notyoutube.com/watch?v=x"));
    }

    #[tokio::test]
    async fn refused_and_maps_links_need_no_network() {
        assert_eq!(link_title("file:///etc/passwd").await, None);
        assert_eq!(link_title("http://127.0.0.1:9/").await, None);
        assert_eq!(link_title("not a url").await, None);
        assert_eq!(
            link_title("https://www.google.com/maps/search/?api=1&query=Oludeniz+Beach")
                .await
                .as_deref(),
            Some("📍 Oludeniz Beach")
        );
    }

    /// Reads real pages: `cargo test -p notter-core linktitle -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn real_pages() {
        assert_eq!(
            link_title("https://example.com/").await.as_deref(),
            Some("Example Domain")
        );
        for url in [
            "http://github.com/tauri-apps/tauri",
            "https://en.wikipedia.org/wiki/%C3%96l%C3%BCdeniz",
            "https://youtu.be/dQw4w9WgXcQ",
        ] {
            println!("{url} -> {:?}", link_title(url).await);
        }
    }
}
