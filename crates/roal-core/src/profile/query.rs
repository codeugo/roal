//! The announce query template (`info_hash={infohash}&peer_id={peerid}&...`).
//!
//! The template is parsed once into parameters made of literal and placeholder segments, so
//! rendering is a single pass into a reusable buffer. Semantics follow JOAL:
//! - runs of `&` collapse and leading/trailing `&` disappear;
//! - a parameter whose whole value is `{event}` is dropped for regular announces (no event);
//! - a parameter whose whole value is `{ip}` / `{ipv6}` is dropped when that address is unknown;
//! - `{infohash}`, `{key}`, `{ipv6}` and (if the profile says so) `{peerid}` are URL-encoded with
//!   the profile encoder, numbers and `{ip}` are written as-is;
//! - any other `{placeholder}` is a load-time error (JOAL failed at announce time).

use std::fmt::Write as _;
use std::net::{Ipv4Addr, Ipv6Addr};

use super::ProfileError;
use super::encoder::UrlEncoder;
use super::generator::Key;
use crate::model::AnnounceEvent;
use crate::types::{InfoHash, PeerId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Placeholder {
    InfoHash,
    PeerId,
    Port,
    Uploaded,
    Downloaded,
    Left,
    Numwant,
    Event,
    Key,
    Ip,
    Ipv6,
}

impl Placeholder {
    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "infohash" => Self::InfoHash,
            "peerid" => Self::PeerId,
            "port" => Self::Port,
            "uploaded" => Self::Uploaded,
            "downloaded" => Self::Downloaded,
            "left" => Self::Left,
            "numwant" => Self::Numwant,
            "event" => Self::Event,
            "key" => Self::Key,
            "ip" => Self::Ip,
            "ipv6" => Self::Ipv6,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    Literal(String),
    Placeholder(Placeholder),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Param {
    segments: Vec<Segment>,
    /// Set when the parameter is `name={event}` / `name={ip}` / `name={ipv6}`.
    optional: Option<Placeholder>,
}

/// A parsed query template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QueryTemplate {
    source: String,
    params: Vec<Param>,
}

/// Everything a query can refer to.
#[derive(Debug, Clone, Copy)]
pub(crate) struct QueryValues<'a> {
    pub(crate) info_hash: &'a InfoHash,
    pub(crate) peer_id: &'a PeerId,
    pub(crate) encode_peer_id: bool,
    pub(crate) key: Option<&'a Key>,
    pub(crate) uploaded: u64,
    pub(crate) downloaded: u64,
    pub(crate) left: u64,
    pub(crate) port: u16,
    pub(crate) numwant: u32,
    pub(crate) event: AnnounceEvent,
    pub(crate) ipv4: Option<Ipv4Addr>,
    pub(crate) ipv6: Option<Ipv6Addr>,
}

impl QueryTemplate {
    pub(crate) fn parse(template: &str) -> Result<Self, ProfileError> {
        if template.trim().is_empty() {
            return Err(ProfileError::Invalid("query cannot be empty".into()));
        }
        if let Some(c) = template
            .chars()
            .find(|c| !c.is_ascii_graphic() || *c == '#')
        {
            return Err(ProfileError::Invalid(format!(
                "query contains the forbidden character {c:?}"
            )));
        }
        let params = template
            .split('&')
            .filter(|p| !p.is_empty())
            .map(parse_param)
            .collect::<Result<Vec<_>, _>>()?;
        let source = params_source(template);
        Ok(Self { source, params })
    }

    /// The template with `&` runs collapsed, as JOAL exposes it.
    pub(crate) fn source(&self) -> &str {
        &self.source
    }

    pub(crate) fn uses(&self, placeholder: Placeholder) -> bool {
        self.params
            .iter()
            .flat_map(|p| &p.segments)
            .any(|s| *s == Segment::Placeholder(placeholder))
    }

    /// Renders the query (without the leading `?`) into `out`.
    pub(crate) fn render_into(
        &self,
        values: &QueryValues<'_>,
        encoder: &UrlEncoder,
        out: &mut String,
    ) {
        let mut first = true;
        for param in &self.params {
            let present = match param.optional {
                Some(Placeholder::Event) => values.event != AnnounceEvent::None,
                Some(Placeholder::Ip) => values.ipv4.is_some(),
                Some(Placeholder::Ipv6) => values.ipv6.is_some(),
                _ => true,
            };
            if !present {
                continue;
            }
            if !first {
                out.push('&');
            }
            first = false;
            for segment in &param.segments {
                match segment {
                    Segment::Literal(text) => out.push_str(text),
                    Segment::Placeholder(p) => render_placeholder(*p, values, encoder, out),
                }
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn render(&self, values: &QueryValues<'_>, encoder: &UrlEncoder) -> String {
        let mut out = String::new();
        self.render_into(values, encoder, &mut out);
        out
    }
}

fn render_placeholder(
    placeholder: Placeholder,
    v: &QueryValues<'_>,
    encoder: &UrlEncoder,
    out: &mut String,
) {
    // Writing into a String cannot fail.
    match placeholder {
        Placeholder::InfoHash => encoder.encode_into(v.info_hash.as_bytes(), out),
        Placeholder::PeerId if v.encode_peer_id => encoder.encode_into(v.peer_id.as_bytes(), out),
        Placeholder::PeerId => out.extend(v.peer_id.as_bytes().iter().map(|&b| char::from(b))),
        Placeholder::Port => {
            let _ = write!(out, "{}", v.port);
        }
        Placeholder::Uploaded => {
            let _ = write!(out, "{}", v.uploaded);
        }
        Placeholder::Downloaded => {
            let _ = write!(out, "{}", v.downloaded);
        }
        Placeholder::Left => {
            let _ = write!(out, "{}", v.left);
        }
        Placeholder::Numwant => {
            let _ = write!(out, "{}", v.numwant);
        }
        Placeholder::Event => out.push_str(v.event.wire_name()),
        Placeholder::Key => {
            if let Some(key) = v.key {
                encoder.encode_into(key.as_bytes(), out);
            }
        }
        Placeholder::Ip => {
            if let Some(ip) = v.ipv4 {
                let _ = write!(out, "{ip}");
            }
        }
        Placeholder::Ipv6 => {
            if let Some(ip) = v.ipv6 {
                encoder.encode_into(ip.to_string().as_bytes(), out);
            }
        }
    }
}

fn parse_param(text: &str) -> Result<Param, ProfileError> {
    let mut segments = Vec::new();
    let mut literal = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}').map(|c| open + c) else {
            break;
        };
        let name = &rest[open + 1..close];
        let placeholder = Placeholder::from_name(name)
            .ok_or_else(|| ProfileError::UnknownPlaceholder(format!("{{{name}}}")))?;
        literal.push_str(&rest[..open]);
        if !literal.is_empty() {
            segments.push(Segment::Literal(std::mem::take(&mut literal)));
        }
        segments.push(Segment::Placeholder(placeholder));
        rest = &rest[close + 1..];
    }
    literal.push_str(rest);
    if !literal.is_empty() {
        segments.push(Segment::Literal(literal));
    }
    let optional = match segments.as_slice() {
        [
            Segment::Literal(name),
            Segment::Placeholder(p @ (Placeholder::Event | Placeholder::Ip | Placeholder::Ipv6)),
        ] if is_word_assignment(name) => Some(*p),
        _ => None,
    };
    Ok(Param { segments, optional })
}

/// `\w+=`
fn is_word_assignment(text: &str) -> bool {
    text.strip_suffix('=').is_some_and(|name| {
        !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    })
}

fn params_source(template: &str) -> String {
    template
        .split('&')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("&")
}

#[cfg(test)]
mod tests {
    use super::super::encoder::Casing;
    use super::*;

    fn values<'a>(
        info_hash: &'a InfoHash,
        peer_id: &'a PeerId,
        key: Option<&'a Key>,
    ) -> QueryValues<'a> {
        QueryValues {
            info_hash,
            peer_id,
            encode_peer_id: false,
            key,
            uploaded: 0,
            downloaded: 0,
            left: 0,
            port: 12345,
            numwant: 200,
            event: AnnounceEvent::Started,
            ipv4: None,
            ipv6: None,
        }
    }

    fn fixtures() -> (InfoHash, PeerId, Key, UrlEncoder) {
        let mut hash = [0_u8; 20];
        hash[0] = b'a';
        (
            InfoHash::new(hash),
            PeerId::new(*b"-AA-aaaaaaaaaaaaaaaa"),
            Key::from_slice(b"ABCD1234"),
            UrlEncoder::new(".*", Casing::Lower).unwrap(),
        )
    }

    // Ported from JOAL's BitTorrentClientTest.
    #[test]
    fn collapses_ampersands() {
        let (h, p, _, enc) = fixtures();
        let t = QueryTemplate::parse("&&uploaded={uploaded}&&&port={port}&&&&left={left}&&&&&")
            .unwrap();
        assert_eq!(t.source(), "uploaded={uploaded}&port={port}&left={left}");
        assert_eq!(
            t.render(&values(&h, &p, None), &enc),
            "uploaded=0&port=12345&left=0"
        );
    }

    #[test]
    fn replaces_repeated_placeholders_and_stats() {
        let (h, p, _, enc) = fixtures();
        let t = QueryTemplate::parse("uploaded={uploaded}&event={event}&uploaded={uploaded}&downloaded={downloaded}&left={left}").unwrap();
        let mut v = values(&h, &p, None);
        v.uploaded = 5468;
        v.downloaded = 1478;
        v.left = 369;
        assert_eq!(
            t.render(&v, &enc),
            "uploaded=5468&event=started&uploaded=5468&downloaded=1478&left=369"
        );
    }

    #[test]
    fn event_parameter_is_dropped_for_regular_announces() {
        let (h, p, _, enc) = fixtures();
        let t = QueryTemplate::parse("a=1&event={event}&b=2").unwrap();
        let mut v = values(&h, &p, None);
        assert_eq!(t.render(&v, &enc), "a=1&event=started&b=2");
        v.event = AnnounceEvent::Stopped;
        assert_eq!(t.render(&v, &enc), "a=1&event=stopped&b=2");
        v.event = AnnounceEvent::None;
        assert_eq!(t.render(&v, &enc), "a=1&b=2");
        let only = QueryTemplate::parse("event={event}").unwrap();
        assert_eq!(only.render(&v, &enc), "");
    }

    #[test]
    fn numwant_comes_from_values() {
        let (h, p, _, enc) = fixtures();
        let t = QueryTemplate::parse("numwant={numwant}").unwrap();
        let mut v = values(&h, &p, None);
        v.numwant = 50;
        assert_eq!(t.render(&v, &enc), "numwant=50");
    }

    #[test]
    fn ip_parameters_are_filled_or_dropped() {
        let (h, p, _, _) = fixtures();
        let enc = UrlEncoder::new("[A-Za-z0-9-]", Casing::Lower).unwrap();
        let t = QueryTemplate::parse("ipv4={ip}&ipv6={ipv6}&port={port}").unwrap();
        let mut v = values(&h, &p, None);
        assert_eq!(t.render(&v, &enc), "port=12345");
        v.ipv4 = Some(Ipv4Addr::new(1, 2, 3, 4));
        assert_eq!(t.render(&v, &enc), "ipv4=1.2.3.4&port=12345");
        v.ipv4 = None;
        v.ipv6 = Some("2001:db8::1".parse().unwrap());
        assert_eq!(t.render(&v, &enc), "ipv6=2001%3adb8%3a%3a1&port=12345");
    }

    #[test]
    fn encodes_info_hash_peer_id_and_key() {
        let (hash, peer_id, key, _) = fixtures();
        let enc = UrlEncoder::new("", Casing::Upper).unwrap();
        let t = QueryTemplate::parse("infohash={infohash}&peerid={peerid}&key={key}").unwrap();
        let mut v = values(&hash, &peer_id, Some(&key));
        let rendered = t.render(&v, &enc);
        assert!(rendered.starts_with("infohash=%61%00%00"), "{rendered}");
        assert!(
            rendered.contains("&peerid=-AA-aaaaaaaaaaaaaaaa&"),
            "{rendered}"
        );
        assert!(
            rendered.ends_with("&key=%41%42%43%44%31%32%33%34"),
            "{rendered}"
        );
        v.encode_peer_id = true;
        assert!(
            t.render(&v, &enc)
                .contains("peerid=%2D%41%41%2D%61%61%61%61%61%61%61%61%61%61%61%61%61%61%61%61&")
        );
    }

    #[test]
    fn rejects_unknown_placeholders_and_bad_characters() {
        assert_eq!(
            QueryTemplate::parse("nop={wtfIsThisPlaceHolder}").unwrap_err(),
            ProfileError::UnknownPlaceholder("{wtfIsThisPlaceHolder}".into())
        );
        assert!(QueryTemplate::parse("   ").is_err());
        assert!(QueryTemplate::parse("a=b c").is_err());
        // An unclosed brace is a literal, as in JOAL.
        assert!(QueryTemplate::parse("a={b").is_ok());
    }

    #[test]
    fn reports_used_placeholders() {
        let t = QueryTemplate::parse("info_hash={infohash}&ipv6={ipv6}").unwrap();
        assert!(t.uses(Placeholder::Ipv6));
        assert!(!t.uses(Placeholder::Ip));
        assert!(!t.uses(Placeholder::Key));
    }
}
