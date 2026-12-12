//! Display formatting of speeds, sizes, peer counts and durations, as in the web UI: SI units
//! (1 kB = 1000 B), three significant digits, the language's decimal separator and unit names
//! (`kB/s` in English and Spanish, `ko/s` in French, `КБ/с` in Russian, `KB/s` in Chinese).

use crate::i18n::Lang;

/// The byte units of a language, from bytes to terabytes.
const fn byte_units(lang: Lang) -> &'static [&'static str; 5] {
    match lang {
        Lang::En | Lang::Es => &["B", "kB", "MB", "GB", "TB"],
        Lang::Fr => &["o", "ko", "Mo", "Go", "To"],
        Lang::Ru => &["Б", "КБ", "МБ", "ГБ", "ТБ"],
        Lang::Zh => &["B", "KB", "MB", "GB", "TB"],
    }
}

/// The symbols of a language for hours, minutes, seconds and milliseconds.
const fn time_units(lang: Lang) -> [&'static str; 4] {
    match lang {
        Lang::En | Lang::Es | Lang::Fr => ["h", "min", "s", "ms"],
        Lang::Ru => ["ч", "мин", "с", "мс"],
        Lang::Zh => ["小时", "分钟", "秒", "ms"],
    }
}

/// A byte count: `850 B`, `51.2 kB`, `153 kB`, `1.2 MB` (`1,2 Mo` in French).
pub(crate) fn size(bytes: u64, lang: Lang) -> String {
    let units = byte_units(lang);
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

/// A speed: [`size`] per second (`51.2 kB/s`, `51,2 ko/s`, `51,2 КБ/с`).
pub(crate) fn speed(bytes_per_second: u64, lang: Lang) -> String {
    let per_second = match lang {
        Lang::En | Lang::Es | Lang::Fr | Lang::Zh => "/s",
        Lang::Ru => "/с",
    };
    format!("{}{per_second}", size(bytes_per_second, lang))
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

/// A tracker's announce interval: `30 min`, `1 h 30 min`, `45 s` (`1 ч 30 мин`,
/// `1 小时 30 分钟`).
pub(crate) fn interval(seconds: u32, lang: Lang) -> String {
    let [hour, minute, second, _] = time_units(lang);
    let (h, min, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    let mut parts = Vec::new();
    if h > 0 {
        parts.push(format!("{h} {hour}"));
    }
    if min > 0 {
        parts.push(format!("{min} {minute}"));
    }
    if s > 0 || parts.is_empty() {
        parts.push(format!("{s} {second}"));
    }
    parts.join(" ")
}

/// A round trip: `84 ms`, `30,000 ms` (`30 000 ms` in French, with a narrow no-break space;
/// `1000 ms` and `30.000 ms` in Spanish).
pub(crate) fn milliseconds(ms: u64, lang: Lang) -> String {
    let (separator, min_digits) = lang.digit_grouping();
    let digits = ms.to_string();
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && digits.len() >= min_digits && (digits.len() - index).is_multiple_of(3) {
            grouped.push(separator);
        }
        grouped.push(digit);
    }
    format!("{grouped} {}", time_units(lang)[3])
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
    fn sizes_in_spanish_russian_and_chinese() {
        assert_eq!(size(850, Lang::Es), "850 B");
        assert_eq!(size(1_234_567, Lang::Es), "1,2 MB");
        assert_eq!(size(850, Lang::Ru), "850 Б");
        assert_eq!(size(51_200, Lang::Ru), "51,2 КБ");
        assert_eq!(size(6_114_656_256, Lang::Ru), "6,1 ГБ");
        assert_eq!(size(51_200, Lang::Zh), "51.2 KB");
        assert_eq!(size(1_234_567, Lang::Zh), "1.2 MB");
    }

    #[test]
    fn speeds() {
        assert_eq!(speed(0, Lang::En), "0 B/s");
        assert_eq!(speed(2_500_000, Lang::En), "2.5 MB/s");
        assert_eq!(speed(51_200, Lang::Es), "51,2 kB/s");
        assert_eq!(speed(51_200, Lang::Fr), "51,2 ko/s");
        assert_eq!(speed(51_200, Lang::Ru), "51,2 КБ/с");
        assert_eq!(speed(0, Lang::Ru), "0 Б/с");
        assert_eq!(speed(51_200, Lang::Zh), "51.2 KB/s");
    }

    #[test]
    fn peer_counts() {
        assert_eq!(peers(Some(12), Some(3)), "12 / 3");
        assert_eq!(peers(Some(0), None), "0 / –");
        assert_eq!(peers(None, None), "");
    }

    #[test]
    fn intervals() {
        let en = Lang::En;
        assert_eq!(interval(0, en), "0 s");
        assert_eq!(interval(45, en), "45 s");
        assert_eq!(interval(1800, en), "30 min");
        assert_eq!(interval(5400, en), "1 h 30 min");
        assert_eq!(interval(3605, en), "1 h 5 s");
        assert_eq!(interval(5400, Lang::Es), "1 h 30 min");
        assert_eq!(interval(5400, Lang::Fr), "1 h 30 min");
        assert_eq!(interval(5400, Lang::Ru), "1 ч 30 мин");
        assert_eq!(interval(45, Lang::Ru), "45 с");
        assert_eq!(interval(5400, Lang::Zh), "1 小时 30 分钟");
        assert_eq!(interval(45, Lang::Zh), "45 秒");
    }

    #[test]
    fn round_trips() {
        assert_eq!(milliseconds(0, Lang::En), "0 ms");
        assert_eq!(milliseconds(84, Lang::En), "84 ms");
        assert_eq!(milliseconds(1000, Lang::En), "1,000 ms");
        assert_eq!(milliseconds(30_000, Lang::Fr), "30\u{202f}000 ms");
        assert_eq!(milliseconds(1_234_567, Lang::En), "1,234,567 ms");
        assert_eq!(milliseconds(1000, Lang::Es), "1000 ms");
        assert_eq!(milliseconds(30_000, Lang::Es), "30.000 ms");
        assert_eq!(milliseconds(1_234_567, Lang::Es), "1.234.567 ms");
        assert_eq!(milliseconds(1000, Lang::Ru), "1\u{a0}000 мс");
        assert_eq!(milliseconds(30_000, Lang::Zh), "30,000 ms");
    }
}
