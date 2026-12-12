// Text of the announce log's rows. Pure: the locale is a parameter, so it can be unit-tested.

import type { AnnounceEvent, AnnounceRecord } from '../api/types';
import { formatBytes, formatInterval, formatMilliseconds, formatTime, type Locale } from '../format';
import { translate, type MessageKey } from '../i18n/dict';

const EVENT_KEYS: Record<AnnounceEvent, MessageKey> = {
  started: 'log.event.started',
  none: 'log.event.none',
  stopped: 'log.event.stopped',
  completed: 'log.event.completed',
};

export interface AnnounceRow {
  time: string;
  event: string;
  tracker: string;
  /** The tracker's answer or the error, with the round trip. */
  result: string;
  failed: boolean;
  uploaded: string;
}

export function announceRow(record: AnnounceRecord, locale: Locale): AnnounceRow {
  const duration = formatMilliseconds(record.durationMs, locale);
  const outcome = record.outcome;
  const result =
    outcome.status === 'success'
      ? translate(locale, 'log.success', {
          seeders: outcome.seeders,
          leechers: outcome.leechers,
          interval: formatInterval(outcome.interval, locale),
          duration,
        })
      : translate(locale, 'log.failure', { error: outcome.error, duration });
  return {
    time: formatTime(record.at, locale),
    event: translate(locale, EVENT_KEYS[record.event]),
    tracker: record.tracker,
    result,
    failed: outcome.status === 'failure',
    uploaded: formatBytes(record.uploaded, locale),
  };
}
