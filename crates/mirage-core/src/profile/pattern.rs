//! Regex-driven byte-string generation (JOAL used Generex) and single-character matching.
//!
//! Patterns are parsed with `regex-syntax` (whose syntax is a superset of what the profiles use:
//! literals, escapes, classes, groups, alternations and counted repetitions) and compiled into a
//! tiny generator tree. Every character is mapped to one byte through ISO-8859-1, exactly as JOAL
//! did (`new String(bytes, ISO_8859_1)`): a profile class such as `[\u0001-ÿ]` yields bytes
//! `0x01..=0xFF`. Characters above U+00FF cannot be represented and are rejected at load time.

use rand::{Rng, RngExt};
use regex_syntax::hir::{Class, Hir, HirKind};

/// Extra repetitions allowed for unbounded quantifiers (`*`, `+`, `{n,}`).
const UNBOUNDED_EXTRA: u32 = 8;
/// Hard cap on a single quantifier, to bound generated sizes.
const MAX_REPEAT: u32 = 256;

/// Why a pattern cannot be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PatternError {
    /// The regular expression does not parse.
    #[error("invalid regular expression: {0}")]
    Syntax(String),
    /// A literal character outside ISO-8859-1.
    #[error("character {0:?} is outside ISO-8859-1 and cannot be sent as a single byte")]
    NonLatin1(char),
    /// A character class that contains no ISO-8859-1 character.
    #[error("a character class matches no ISO-8859-1 character")]
    EmptyClass,
    /// A quantifier larger than the supported maximum.
    #[error("repetition count larger than {MAX_REPEAT}")]
    RepetitionTooLarge,
}

/// Parses a pattern with JOAL-compatible settings.
pub(crate) fn parse(pattern: &str) -> Result<Hir, PatternError> {
    regex_syntax::ParserBuilder::new()
        .build()
        .parse(pattern)
        .map_err(|e| {
            PatternError::Syntax(
                e.to_string()
                    .lines()
                    .last()
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
            )
        })
}

/// A compiled byte-string generator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pattern {
    source: String,
    root: Node,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Node {
    Bytes(Vec<u8>),
    Class(ByteClass),
    Repeat { node: Box<Node>, min: u32, max: u32 },
    Concat(Vec<Node>),
    Alternation(Vec<Node>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ByteClass {
    ranges: Vec<(u8, u8)>,
    size: u32,
}

impl ByteClass {
    fn pick(&self, rng: &mut impl Rng) -> u8 {
        let mut index = rng.random_range(0..self.size);
        for &(start, end) in &self.ranges {
            let width = u32::from(end - start) + 1;
            if index < width {
                // index < width <= 256 and start + index <= end: always a valid byte.
                return start + u8::try_from(index).unwrap_or_default();
            }
            index -= width;
        }
        self.ranges.last().map_or(0, |r| r.1)
    }
}

impl Pattern {
    /// Compiles `pattern` for generation.
    pub(crate) fn compile(pattern: &str) -> Result<Self, PatternError> {
        let hir = parse(pattern)?;
        Ok(Self {
            source: pattern.to_owned(),
            root: compile(&hir)?,
        })
    }

    /// The original pattern text.
    pub(crate) fn source(&self) -> &str {
        &self.source
    }

    /// Appends one random match to `out`.
    pub(crate) fn generate_into(&self, rng: &mut impl Rng, out: &mut Vec<u8>) {
        generate(&self.root, rng, out);
    }

    /// Minimum and maximum generated lengths, in bytes.
    pub(crate) fn length_bounds(&self) -> (u64, u64) {
        bounds(&self.root)
    }

    /// Every byte the generator can emit.
    pub(crate) fn possible_bytes(&self) -> [bool; 256] {
        let mut set = [false; 256];
        collect_bytes(&self.root, &mut set);
        set
    }
}

fn latin1(c: char) -> Result<u8, PatternError> {
    u8::try_from(u32::from(c)).map_err(|_| PatternError::NonLatin1(c))
}

fn compile(hir: &Hir) -> Result<Node, PatternError> {
    Ok(match hir.kind() {
        HirKind::Empty | HirKind::Look(_) => Node::Concat(Vec::new()),
        HirKind::Literal(literal) => {
            let text = String::from_utf8_lossy(&literal.0);
            Node::Bytes(text.chars().map(latin1).collect::<Result<_, _>>()?)
        }
        HirKind::Class(class) => {
            let ranges: Vec<(u8, u8)> = match class {
                Class::Unicode(unicode) => unicode
                    .ranges()
                    .iter()
                    .filter(|r| u32::from(r.start()) <= 0xFF)
                    .map(|r| {
                        (
                            latin1(r.start()).unwrap_or(0xFF),
                            latin1(r.end()).unwrap_or(0xFF),
                        )
                    })
                    .collect(),
                Class::Bytes(bytes) => bytes
                    .ranges()
                    .iter()
                    .map(|r| (r.start(), r.end()))
                    .collect(),
            };
            let size = ranges.iter().map(|&(s, e)| u32::from(e - s) + 1).sum();
            if size == 0 {
                return Err(PatternError::EmptyClass);
            }
            Node::Class(ByteClass { ranges, size })
        }
        HirKind::Repetition(rep) => {
            let max = rep
                .max
                .unwrap_or_else(|| rep.min.saturating_add(UNBOUNDED_EXTRA));
            if max > MAX_REPEAT {
                return Err(PatternError::RepetitionTooLarge);
            }
            Node::Repeat {
                node: Box::new(compile(&rep.sub)?),
                min: rep.min,
                max,
            }
        }
        HirKind::Capture(capture) => compile(&capture.sub)?,
        HirKind::Concat(parts) => {
            Node::Concat(parts.iter().map(compile).collect::<Result<_, _>>()?)
        }
        HirKind::Alternation(parts) => {
            Node::Alternation(parts.iter().map(compile).collect::<Result<_, _>>()?)
        }
    })
}

fn generate(node: &Node, rng: &mut impl Rng, out: &mut Vec<u8>) {
    match node {
        Node::Bytes(bytes) => out.extend_from_slice(bytes),
        Node::Class(class) => out.push(class.pick(rng)),
        Node::Repeat { node, min, max } => {
            for _ in 0..rng.random_range(*min..=*max) {
                generate(node, rng, out);
            }
        }
        Node::Concat(parts) => parts.iter().for_each(|part| generate(part, rng, out)),
        Node::Alternation(parts) => {
            if !parts.is_empty() {
                generate(&parts[rng.random_range(0..parts.len())], rng, out);
            }
        }
    }
}

fn bounds(node: &Node) -> (u64, u64) {
    match node {
        Node::Bytes(bytes) => (bytes.len() as u64, bytes.len() as u64),
        Node::Class(_) => (1, 1),
        Node::Repeat { node, min, max } => {
            let (lo, hi) = bounds(node);
            (
                lo.saturating_mul(u64::from(*min)),
                hi.saturating_mul(u64::from(*max)),
            )
        }
        Node::Concat(parts) => parts.iter().map(bounds).fold((0, 0), |(a, b), (lo, hi)| {
            (a.saturating_add(lo), b.saturating_add(hi))
        }),
        Node::Alternation(parts) => parts
            .iter()
            .map(bounds)
            .reduce(|(a, b), (lo, hi)| (a.min(lo), b.max(hi)))
            .unwrap_or((0, 0)),
    }
}

fn collect_bytes(node: &Node, set: &mut [bool; 256]) {
    match node {
        Node::Bytes(bytes) => bytes.iter().for_each(|&b| set[usize::from(b)] = true),
        Node::Class(class) => {
            for &(start, end) in &class.ranges {
                (start..=end).for_each(|b| set[usize::from(b)] = true);
            }
        }
        Node::Repeat { node, max, .. } => {
            if *max > 0 {
                collect_bytes(node, set);
            }
        }
        Node::Concat(parts) | Node::Alternation(parts) => {
            for part in parts {
                collect_bytes(part, set);
            }
        }
    }
}

/// Whether `hir` matches exactly the one-character string `c` (Java `Pattern.matches`).
pub(crate) fn matches_single_char(hir: &Hir, c: char) -> bool {
    can_match_char(hir, c)
}

fn can_match_empty(hir: &Hir) -> bool {
    match hir.kind() {
        HirKind::Empty | HirKind::Look(_) => true,
        HirKind::Literal(literal) => literal.0.is_empty(),
        HirKind::Class(_) => false,
        HirKind::Repetition(rep) => rep.min == 0 || can_match_empty(&rep.sub),
        HirKind::Capture(capture) => can_match_empty(&capture.sub),
        HirKind::Concat(parts) => parts.iter().all(can_match_empty),
        HirKind::Alternation(parts) => parts.iter().any(can_match_empty),
    }
}

fn can_match_char(hir: &Hir, c: char) -> bool {
    match hir.kind() {
        HirKind::Empty | HirKind::Look(_) => false,
        HirKind::Literal(literal) => {
            let mut buf = [0_u8; 4];
            *literal.0 == *c.encode_utf8(&mut buf).as_bytes()
        }
        HirKind::Class(Class::Unicode(class)) => class
            .ranges()
            .iter()
            .any(|r| r.start() <= c && c <= r.end()),
        HirKind::Class(Class::Bytes(class)) => u8::try_from(u32::from(c)).is_ok_and(|b| {
            class
                .ranges()
                .iter()
                .any(|r| r.start() <= b && b <= r.end())
        }),
        HirKind::Repetition(rep) => {
            rep.max.is_none_or(|max| max >= 1)
                && can_match_char(&rep.sub, c)
                && (rep.min <= 1 || can_match_empty(&rep.sub))
        }
        HirKind::Capture(capture) => can_match_char(&capture.sub, c),
        HirKind::Concat(parts) => (0..parts.len()).any(|i| {
            can_match_char(&parts[i], c)
                && parts
                    .iter()
                    .enumerate()
                    .all(|(j, p)| j == i || can_match_empty(p))
        }),
        HirKind::Alternation(parts) => parts.iter().any(|p| can_match_char(p, c)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    fn rng() -> StdRng {
        StdRng::seed_from_u64(42)
    }

    fn generate_one(pattern: &Pattern, rng: &mut StdRng) -> Vec<u8> {
        let mut out = Vec::new();
        pattern.generate_into(rng, &mut out);
        out
    }

    #[test]
    fn qbittorrent_peer_id_pattern() {
        let pattern = Pattern::compile(r"-qB5000-[A-Za-z0-9_~\(\)\!\.\*-]{12}").unwrap();
        assert_eq!(pattern.length_bounds(), (20, 20));
        let allowed = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_~()!.*-";
        let mut rng = rng();
        for _ in 0..500 {
            let id = generate_one(&pattern, &mut rng);
            assert_eq!(&id[..8], b"-qB5000-");
            assert!(
                id[8..].iter().all(|b| allowed.contains(b)),
                "{:?}",
                id.escape_ascii().to_string()
            );
        }
    }

    #[test]
    fn utorrent_pattern_maps_latin1_to_single_bytes() {
        // As decoded by the JSON parser from "-UT3500-(\u008c«)[\u0001-ÿ]{10}".
        let pattern = Pattern::compile("-UT3500-(\u{8c}\u{ab})[\u{1}-\u{ff}]{10}").unwrap();
        assert_eq!(pattern.length_bounds(), (20, 20));
        let mut rng = rng();
        let mut seen_high = false;
        for _ in 0..500 {
            let id = generate_one(&pattern, &mut rng);
            assert_eq!(id.len(), 20);
            assert_eq!(&id[..10], b"-UT3500-\x8c\xab");
            assert!(id[10..].iter().all(|&b| b >= 1));
            seen_high |= id[10..].iter().any(|&b| b >= 0x80);
        }
        assert!(seen_high, "bytes above 0x7F must be generated");
        let bytes = pattern.possible_bytes();
        assert!(!bytes[0]);
        assert!(bytes[1] && bytes[0xff]);
    }

    #[test]
    fn rejects_characters_outside_latin1() {
        assert_eq!(
            Pattern::compile("-AB-\u{263a}").unwrap_err(),
            PatternError::NonLatin1('\u{263a}')
        );
        assert!(matches!(
            Pattern::compile("[\u{100}-\u{200}]"),
            Err(PatternError::EmptyClass)
        ));
        assert!(matches!(
            Pattern::compile("(unclosed"),
            Err(PatternError::Syntax(_))
        ));
        assert!(matches!(
            Pattern::compile("a{1000}"),
            Err(PatternError::RepetitionTooLarge)
        ));
    }

    #[test]
    fn dot_and_unbounded_quantifiers_are_bounded_to_latin1() {
        let pattern = Pattern::compile("x.*").unwrap();
        assert_eq!(pattern.length_bounds(), (1, 1 + u64::from(UNBOUNDED_EXTRA)));
        let mut rng = rng();
        for _ in 0..100 {
            assert!(generate_one(&pattern, &mut rng).len() <= 9);
        }
    }

    #[test]
    fn alternations_and_optional_groups() {
        let pattern = Pattern::compile("(ab|cde)f?").unwrap();
        assert_eq!(pattern.length_bounds(), (2, 4));
        let mut rng = rng();
        let mut outputs = std::collections::HashSet::new();
        for _ in 0..200 {
            outputs.insert(generate_one(&pattern, &mut rng));
        }
        assert_eq!(outputs.len(), 4);
    }

    #[test]
    fn single_char_matching_follows_java_semantics() {
        let hir = parse(r"[A-Za-z0-9_~\(\)\!\.\*-]").unwrap();
        for c in ['a', 'Z', '0', '_', '~', '(', ')', '!', '.', '*', '-'] {
            assert!(matches_single_char(&hir, c), "{c}");
        }
        for c in ['%', ' ', '/', '\u{0}', '\u{ff}', '&'] {
            assert!(!matches_single_char(&hir, c), "{c:?}");
        }
        let dot_star = parse(".*").unwrap();
        assert!(matches_single_char(&dot_star, 'x'));
        assert!(!matches_single_char(&dot_star, '\n'));
        let empty = parse("").unwrap();
        assert!(!matches_single_char(&empty, 'a'));
        let concat = parse("a?b").unwrap();
        assert!(matches_single_char(&concat, 'b'));
        assert!(!matches_single_char(&concat, 'a'));
        let two = parse("aa").unwrap();
        assert!(!matches_single_char(&two, 'a'));
    }
}
