//! The text of the announce log dialog's rows, in the UI language and the local time. Kept apart
//! from the widgets so that it is unit-tested.

use std::cmp::Ordering;

use roal_core::Timestamp;
use roal_core::model::{AnnounceEvent, AnnounceOutcome, AnnounceRecord};

use crate::format;
use crate::i18n::{Lang, Strings, strings};

/// The dialog's columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Column {
    /// When the announce was sent (local time).
    Time,
    /// `started`, regular, `stopped`.
    Event,
    /// Scheme, host and port of the tracker.
    Tracker,
    /// The tracker's answer or the error, with the round trip.
    Result,
    /// The upload reported.
    Uploaded,
}

impl Column {
    /// Every column, in display order.
    pub(crate) const ALL: [Self; 5] = [
        Self::Time,
        Self::Event,
        Self::Tracker,
        Self::Result,
        Self::Uploaded,
    ];

    /// The column's title.
    pub(crate) const fn title(self, s: &Strings) -> &'static str {
        match self {
            Self::Time => s.log_col_time,
            Self::Event => s.log_col_event,
            Self::Tracker => s.log_col_tracker,
            Self::Result => s.log_col_result,
            Self::Uploaded => s.col_uploaded,
        }
    }
}

/// The cells of a record, in [`Column::ALL`] order. `utc_offset` is the local time's offset
/// from UTC, in seconds (see [`utc_offset`]).
pub(crate) fn cells(record: &AnnounceRecord, lang: Lang, utc_offset: i64) -> [String; 5] {
    let s = strings(lang);
    let event = match record.event {
        AnnounceEvent::Started => s.event_started,
        AnnounceEvent::None => s.event_regular,
        AnnounceEvent::Stopped => s.event_stopped,
        AnnounceEvent::Completed => s.event_completed,
    };
    let duration = format::milliseconds(record.duration_ms, lang);
    let result = match &record.outcome {
        AnnounceOutcome::Success {
            interval,
            seeders,
            leechers,
        } => s.announce_success(
            *seeders,
            *leechers,
            &format::interval(*interval, lang),
            &duration,
        ),
        AnnounceOutcome::Failure { error } => s.announce_failure(error, &duration),
    };
    [
        local_time(record.at, utc_offset),
        event.to_owned(),
        record.tracker.clone(),
        result,
        format::size(record.uploaded, lang),
    ]
}

/// `2026-12-12 15:04:05`: `at` shifted by `utc_offset` seconds.
fn local_time(at: Timestamp, utc_offset: i64) -> String {
    // `YYYY-MM-DDTHH:MM:SSZ`.
    let text = Timestamp::from_unix_seconds(at.unix_seconds() + utc_offset).to_string();
    format!("{} {}", &text[..10], &text[11..19])
}

/// The offset of the local time from UTC, in seconds, from the local clock (its date as
/// `YYYY-MM-DD` and the seconds since local midnight) and the UTC clock read at the same moment;
/// rounded to the quarter hour, as time zones are. The offset of now is applied to the whole
/// log: an entry older than a daylight saving change is shown one hour off.
pub(crate) fn utc_offset(local_date: &str, local_seconds_of_day: i64, utc: Timestamp) -> i64 {
    let utc_date = utc.to_string();
    let day = match local_date.cmp(&utc_date[..10]) {
        Ordering::Less => -86_400,
        Ordering::Equal => 0,
        Ordering::Greater => 86_400,
    };
    let offset = day + local_seconds_of_day - utc.unix_seconds().rem_euclid(86_400);
    (offset + 450).div_euclid(900) * 900
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-12T14:05:09Z.
    const AT: Timestamp = Timestamp::from_unix_seconds(1_797_084_309);

    fn record(event: AnnounceEvent, outcome: AnnounceOutcome) -> AnnounceRecord {
        AnnounceRecord {
            at: AT,
            event,
            tracker: "https://tracker.example:8443".into(),
            uploaded: 1_572_864,
            duration_ms: 84,
            outcome,
        }
    }

    #[test]
    fn rows_in_every_language() {
        let success = record(
            AnnounceEvent::None,
            AnnounceOutcome::Success {
                interval: 1800,
                seeders: 12,
                leechers: 3,
            },
        );
        assert_eq!(
            cells(&success, Lang::En, 3600),
            [
                "2026-12-12 15:05:09",
                "Regular",
                "https://tracker.example:8443",
                "12 seeders, 3 leechers, every 30 min (84 ms)",
                "1.6 MB",
            ]
        );
        assert_eq!(
            cells(&success, Lang::Fr, 0)[1..],
            [
                "Régulière",
                "https://tracker.example:8443",
                "12 seeders, 3 leechers, toutes les 30 min (84 ms)",
                "1,6 Mo",
            ]
        );
        assert_eq!(
            cells(&success, Lang::Es, 0)[1..],
            [
                "Periódico",
                "https://tracker.example:8443",
                "Semillas: 12, leechers: 3, cada 30 min (84 ms)",
                "1,6 MB",
            ]
        );
        assert_eq!(
            cells(&success, Lang::Ru, 0)[1..],
            [
                "Обычный",
                "https://tracker.example:8443",
                "Сиды: 12, личи: 3, интервал 30 мин (84 мс)",
                "1,6 МБ",
            ]
        );
        assert_eq!(
            cells(&success, Lang::Zh, 0)[1..],
            [
                "常规",
                "https://tracker.example:8443",
                "12 个做种者，3 个下载者，每 30 分钟一次（84 ms）",
                "1.6 MB",
            ]
        );
        let mut failure = record(
            AnnounceEvent::Stopped,
            AnnounceOutcome::Failure {
                error: "tracker error: unregistered torrent".into(),
            },
        );
        failure.duration_ms = 30_000;
        let en = cells(&failure, Lang::En, -5 * 3600);
        assert_eq!(en[0], "2026-12-12 09:05:09");
        assert_eq!(en[1], "Stopped");
        assert_eq!(en[3], "tracker error: unregistered torrent (30,000 ms)");
        let fr = cells(&failure, Lang::Fr, 0);
        assert_eq!(fr[1], "Arrêt");
        assert_eq!(
            fr[3],
            "tracker error: unregistered torrent (30\u{202f}000 ms)"
        );
        assert_eq!(
            cells(&failure, Lang::Es, 0)[3],
            "tracker error: unregistered torrent (30.000 ms)"
        );
        assert_eq!(
            cells(&failure, Lang::Ru, 0)[3],
            "tracker error: unregistered torrent (30\u{a0}000 мс)"
        );
        assert_eq!(
            cells(&failure, Lang::Zh, 0)[3],
            "tracker error: unregistered torrent（30,000 ms）"
        );
    }

    #[test]
    fn every_event_has_a_name() {
        let outcome = AnnounceOutcome::Failure {
            error: String::new(),
        };
        for lang in Lang::ALL {
            let names: Vec<String> = [
                AnnounceEvent::Started,
                AnnounceEvent::None,
                AnnounceEvent::Stopped,
                AnnounceEvent::Completed,
            ]
            .into_iter()
            .map(|event| cells(&record(event, outcome.clone()), lang, 0)[1].clone())
            .collect();
            assert!(names.iter().all(|name| !name.is_empty()), "{names:?}");
            assert!(names.windows(2).all(|w| w[0] != w[1]), "{names:?}");
        }
    }

    #[test]
    fn offsets_from_the_two_clocks() {
        // Paris in winter: 15:05:09 local when it is 14:05:09 UTC.
        assert_eq!(utc_offset("2026-12-12", 15 * 3600 + 5 * 60 + 9, AT), 3600);
        // New York: 09:05:09 the same day.
        assert_eq!(
            utc_offset("2026-12-12", 9 * 3600 + 5 * 60 + 9, AT),
            -5 * 3600
        );
        // Kiritimati (+14): already the next day; Niue (−11): 03:05:09 the same day.
        assert_eq!(
            utc_offset("2026-12-13", 4 * 3600 + 5 * 60 + 9, AT),
            14 * 3600
        );
        assert_eq!(
            utc_offset("2026-12-12", 3 * 3600 + 5 * 60 + 9, AT),
            -11 * 3600
        );
        // Kathmandu (+5:45), the local clock read a second later.
        assert_eq!(
            utc_offset("2026-12-12", 19 * 3600 + 50 * 60 + 10, AT),
            20_700
        );
        // Just before midnight UTC, the UTC clock read across midnight: still UTC.
        let midnight = Timestamp::from_unix_seconds(1_797_120_000);
        assert_eq!(utc_offset("2026-12-12", 86_399, midnight), 0);
    }
}
