//! Ordering of the client profiles offered in the settings: grouped by client family
//! (alphabetically), newest version first within each family.
//!
//! Profile names look like `qbittorrent-5.0.0.client`, `bittorrent-7.10.1_43917.client` or
//! `vuze-5.7.5.0.client`: the family is the part before the first `-`, the version the rest.

use std::cmp::Ordering;

/// `names` ordered for display (see the module documentation).
pub(crate) fn display_order(names: &[String]) -> Vec<String> {
    let mut sorted = names.to_vec();
    sorted.sort_by(|a, b| compare(a, b));
    sorted
}

/// The label shown for a profile: its file name without the `.client` extension.
pub(crate) fn label(name: &str) -> &str {
    name.strip_suffix(".client").unwrap_or(name)
}

fn compare(a: &str, b: &str) -> Ordering {
    let (family_a, version_a) = split(a);
    let (family_b, version_b) = split(b);
    family_a
        .to_ascii_lowercase()
        .cmp(&family_b.to_ascii_lowercase())
        .then_with(|| version_b.cmp(&version_a))
        .then_with(|| a.cmp(b))
}

/// Family and numeric version components (`qbittorrent-4.3.0.1` → `("qbittorrent", [4, 3, 0, 1])`).
fn split(name: &str) -> (&str, Vec<u64>) {
    let stem = label(name);
    let (family, version) = stem.split_once('-').unwrap_or((stem, ""));
    let numbers = version
        .split(['.', '_', '-'])
        .map(|part| {
            part.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse()
                .unwrap_or(0)
        })
        .collect();
    (family, numbers)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(names: &[&str]) -> Vec<String> {
        display_order(&names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn newest_first_within_each_family() {
        let sorted = order(&[
            "qbittorrent-4.3.0.client",
            "bittorrent-7.10.1_43917.client",
            "qbittorrent-4.3.0.1.client",
            "qbittorrent-5.0.0.client",
            "qbittorrent-4.10.0.client",
            "bittorrent-7.10.3_44429.client",
            "bittorrent-7.10.3_44359.client",
            "Custom.client",
        ]);
        assert_eq!(
            sorted,
            [
                "bittorrent-7.10.3_44429.client",
                "bittorrent-7.10.3_44359.client",
                "bittorrent-7.10.1_43917.client",
                "Custom.client",
                "qbittorrent-5.0.0.client",
                "qbittorrent-4.10.0.client",
                "qbittorrent-4.3.0.1.client",
                "qbittorrent-4.3.0.client",
            ]
        );
    }

    #[test]
    fn labels() {
        assert_eq!(label("qbittorrent-5.0.0.client"), "qbittorrent-5.0.0");
        assert_eq!(label("odd-name"), "odd-name");
    }
}
