//! Display formatting of speeds, sizes, peer counts and durations, as in the web UI: SI units
//! (1 kB = 1000 B), three significant digits, the language's decimal separator and unit names
//! (`kB/s` in English, `ko/s` in French).

use crate::i18n::Lang;

const UNITS_EN: [&str; 5] = ["B", "kB", "MB", "GB", "TB"];
const UNITS_FR: [&str; 5] = ["o", "ko", "Mo", "Go", "To"];

/// A byte count: `850 B`, `51.2 kB`, `153 kB`, `1.2 MB` (`1,2 Mo` in French).
pub(crate) fn size(bytes: u64, lang: Lang) -> String {
    let units = match lang {
        Lang::En => &UNITS_EN,
        Lang::Fr => &UNITS_FR,
    };
    if bytes < 1000 {
        return format!("{bytes} {}", units[0]);
    }
    // Precision loss is irrelevant at display precision.
    #[allow(clippy::cast_precision_loss)]
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 1;
    while value >= 999.95 && unit + 1 < units.len() {
        value /= 1000.0;
        unit += 1;
    }
    let number = if value >= 99.95 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}").replace('.', &lang.decimal_separator().to_string())
    };
    format!("{number} {}", units[unit])
}

/// A speed: [`size`] per second (`51.2 kB/s`, `51,2 ko/s`).
pub(crate) fn speed(bytes_per_second: u64, lang: Lang) -> String {
    format!("{}/s", size(bytes_per_second, lang))
}

/// Seeders and leechers: `12 / 3`, with `–` for an unknown count (no successful announce yet).
pub(crate) fn peers(seeders: Option<u32>, leechers: Option<u32>) -> String {
    match (seeders, leechers) {
        (None, None) => String::new(),
        (s, l) => format!("{} / {}", count(s), count(l)),
    }
}

fn count(value: Option<u32>) -> String {
    value.map_or_else(|| "–".to_owned(), |n| n.to_string())
}

/// A tracker's announce interval: `30 min`, `1 h 30 min`, `45 s` (the same symbols in both
/// languages).
pub(crate) fn interval(seconds: u32) -> String {
    let (h, min, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    let mut parts = Vec::new();
    if h > 0 {
        parts.push(format!("{h} h"));
    }
    if min > 0 {
        parts.push(format!("{min} min"));
    }
    if s > 0 || parts.is_empty() {
        parts.push(format!("{s} s"));
    }
    parts.join(" ")
}

/// A round trip: `84 ms`, `30,000 ms` (`30 000 ms` in French, with a narrow no-break space).
pub(crate) fn milliseconds(ms: u64, lang: Lang) -> String {
    let separator = match lang {
        Lang::En => ',',
        Lang::Fr => '\u{202f}',
    };
    let digits = ms.to_string();
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(separator);
        }
        grouped.push(digit);
    }
    format!("{grouped} ms")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_in_english() {
        let en = Lang::En;
        assert_eq!(size(0, en), "0 B");
        assert_eq!(size(999, en), "999 B");
        assert_eq!(size(1000, en), "1.0 kB");
        assert_eq!(size(51_200, en), "51.2 kB");
        assert_eq!(size(153_600, en), "154 kB");
        assert_eq!(size(999_960, en), "1.0 MB");
        assert_eq!(size(1_234_567, en), "1.2 MB");
        assert_eq!(size(6_114_656_256, en), "6.1 GB");
        assert_eq!(size(5_000_000_000_000_000, en), "5000 TB");
    }

    #[test]
    fn sizes_in_french() {
        let fr = Lang::Fr;
        assert_eq!(size(850, fr), "850 o");
        assert_eq!(size(51_200, fr), "51,2 ko");
        assert_eq!(size(153_600, fr), "154 ko");
        assert_eq!(size(1_234_567, fr), "1,2 Mo");
    }

    #[test]
    fn speeds() {
        assert_eq!(speed(0, Lang::En), "0 B/s");
        assert_eq!(speed(2_500_000, Lang::En), "2.5 MB/s");
        assert_eq!(speed(51_200, Lang::Fr), "51,2 ko/s");
    }

    #[test]
    fn peer_counts() {
        assert_eq!(peers(Some(12), Some(3)), "12 / 3");
        assert_eq!(peers(Some(0), None), "0 / –");
        assert_eq!(peers(None, None), "");
    }

    #[test]
    fn intervals() {
        assert_eq!(interval(0), "0 s");
        assert_eq!(interval(45), "45 s");
        assert_eq!(interval(1800), "30 min");
        assert_eq!(interval(5400), "1 h 30 min");
        assert_eq!(interval(3605), "1 h 5 s");
    }

    #[test]
    fn round_trips() {
        assert_eq!(milliseconds(0, Lang::En), "0 ms");
        assert_eq!(milliseconds(84, Lang::En), "84 ms");
        assert_eq!(milliseconds(1000, Lang::En), "1,000 ms");
        assert_eq!(milliseconds(30_000, Lang::Fr), "30\u{202f}000 ms");
        assert_eq!(milliseconds(1_234_567, Lang::En), "1,234,567 ms");
    }
}
