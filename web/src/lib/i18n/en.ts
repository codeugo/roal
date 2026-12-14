// English dictionary — the reference: every other language must provide the same keys.
// `{name}` placeholders are interpolated; `.one` / `.other` suffixes are plural forms, which each
// language gives in its own plural categories (see `Dictionary`).

export const en = {
  'common.ok': 'OK',
  'common.cancel': 'Cancel',
  'common.dismiss': 'Dismiss',
  'common.close': 'Close',

  'conn.connecting': 'Connecting…',
  'conn.reconnecting': 'Reconnecting…',
  'conn.reconnectingIn': 'Connection to ROAL lost. Reconnecting in {seconds} s.',
  'conn.retryNow': 'Retry now',
  'conn.mock': 'Demo data',

  'loading.title': 'Connecting to ROAL…',
  'loading.slow': 'Still trying. Is the ROAL server running?',

  'auth.token': 'Access token',
  'auth.submit': 'Connect',
  'auth.checking': 'Checking…',
  'auth.help': 'The token is printed when ROAL starts and stored in instance.json in its data directory.',
  'auth.rejected': 'This token was rejected.',
  'auth.throttled': 'Too many wrong tokens were tried from this address. Try again in a minute.',
  'auth.expired': 'The token is no longer accepted. Please sign in again.',
  'auth.unreachable': 'Could not reach the ROAL server: {message}',
  'auth.required': 'Please enter the token.',

  'toolbar.label': 'Actions',
  'toolbar.start': 'Start seeding',
  'toolbar.stop': 'Stop seeding',
  'toolbar.starting': 'Starting…',
  'toolbar.stopping': 'Stopping…',
  'toolbar.add': 'Add…',
  'toolbar.addTitle': 'Add .torrent files',
  'toolbar.remove': 'Remove',
  'toolbar.settings': 'Settings…',

  'list.label': 'Torrents',
  'list.col.name': 'Name',
  'list.col.status': 'Status',
  'list.col.speed': 'Speed',
  'list.col.uploaded': 'Uploaded',
  'list.col.peers': 'Peers',
  'list.peers': '{seeders} seeders, {leechers} leechers',
  'list.empty': 'No torrents. Add .torrent files or drop them here.',
  'list.menu': 'Torrent',
  'list.menu.pause': 'Pause',
  'list.menu.resume': 'Resume',
  'list.menu.log': 'Announce log…',
  'list.menu.remove': 'Remove…',
  'list.drop': 'Drop .torrent files to add them',

  'status.seeding': 'Seeding',
  'status.queued': 'Queued',
  'status.paused': 'Paused',
  'status.stopped': 'Stopped',
  'status.failed': 'Announce failed',

  'remove.title': 'Remove “{name}”?',
  'remove.body': 'ROAL stops announcing it and deletes its .torrent file.',
  'remove.titleMany.one': 'Remove {count} torrent?',
  'remove.titleMany.other': 'Remove {count} torrents?',
  'remove.bodyMany': 'ROAL stops announcing them and deletes their .torrent files.',
  'remove.confirm': 'Remove',
  'remove.done.one': '{count} torrent removed',
  'remove.done.other': '{count} torrents removed',
  'remove.failed': 'Could not remove {name}: {message}',
  'pause.failed': 'Could not pause {name}: {message}',
  'resume.failed': 'Could not resume {name}: {message}',

  'log.title': 'Announce log of “{name}”',
  'log.col.time': 'Time',
  'log.col.event': 'Event',
  'log.col.tracker': 'Tracker',
  'log.col.result': 'Result',
  'log.event.started': 'Started',
  'log.event.none': 'Regular',
  'log.event.stopped': 'Stopped',
  'log.event.completed': 'Completed',
  'log.success': '{seeders} seeders, {leechers} leechers, every {interval} ({duration})',
  'log.failure': '{error} ({duration})',
  'log.empty': 'No announces yet.',
  'log.failed': 'Could not load the announce log: {message}',

  'add.done.one': '{count} torrent added',
  'add.done.other': '{count} torrents added',
  'add.failed': 'Could not add {name}: {message}',
  'add.notTorrent': '{name} is not a .torrent file.',

  'bar.label': 'Status',
  'bar.notSeeding': 'Not seeding',
  'bar.speed': 'Total upload speed',
  'bar.uploaded': '{value} uploaded',
  'bar.uploadedTitle': 'Uploaded this session',
  'bar.client': 'Emulated client',
  'bar.count.one': '{count} torrent',
  'bar.count.other': '{count} torrents',
  'bar.restart': 'Restart seeding to apply the new client or proxy',

  'settings.title': 'Settings',
  'settings.rate': 'Upload rate',
  'settings.minRate': 'Minimum upload rate',
  'settings.maxRate': 'Maximum upload rate',
  'settings.rateUnit': 'kB/s',
  'settings.fieldError': '{field}: {message}',
  'settings.rateHint':
    'Minimum and maximum of one global budget shared across the seeding torrents, not a per-torrent limit (1 kB/s = 1000 bytes/s).',
  'settings.seeds': 'Simultaneous seeds',
  'settings.client': 'Emulated client',
  'settings.keepZero': 'Keep torrents with zero leechers',
  'settings.ratio': 'Upload ratio target',
  'settings.ratioUnlimited': 'Unlimited',
  'settings.ratioHint': 'A torrent is removed once it has uploaded this many times its size.',
  'settings.proxy': 'Proxy URL',
  'settings.proxyHint': 'Optional: http://, https:// or socks5://.',
  'settings.nextStart': 'The client and proxy take effect the next time seeding starts.',
  'settings.language': 'Language',
  'settings.languageAuto': 'Browser default',
  'settings.theme': 'Theme',
  'settings.themeAuto': 'Browser default',
  'settings.themeLight': 'Light',
  'settings.themeDark': 'Dark',
  'settings.signOut': 'Sign out',
  'settings.saving': 'Saving…',
  'settings.saved': 'Settings saved',
  'settings.serverError': 'The server rejected the settings: {message}',
  'settings.version': 'ROAL {version}',

  'v.required': 'Required.',
  'v.integer': 'Enter a whole number.',
  'v.nonNegative': 'Must be 0 or more.',
  'v.minAboveMax': 'Must be greater than or equal to the minimum.',
  'v.seedAtLeastOne': 'Must be at least 1.',
  'v.ratioNonNegative': 'Enter a number of 0 or more.',
  'v.clientRequired': 'Pick a client.',
  'v.clientUnknown': 'This profile is not available.',
  'v.proxyInvalid': 'Not a valid URL.',
  'v.proxyScheme': 'Use http://, https:// or socks5://.',

  'error.startFailed': 'Could not start seeding: {message}',
  'error.stopFailed': 'Could not stop seeding: {message}',
};

type Key = keyof typeof en;
type PluralBase<K extends string> = K extends `${infer B}.other` ? B : never;

/** A plural message: the key of its forms without their `.one` / `.other` suffix. */
export type PluralKey = PluralBase<Key>;

/** A message without plural forms. */
export type MessageKey = Exclude<Key, `${PluralKey}.${Intl.LDMLPluralRule}`>;

/** A language's messages: every message, plural ones in the language's plural categories `F`. */
export type Dictionary<F extends Intl.LDMLPluralRule> = Record<MessageKey, string> &
  Record<`${PluralKey}.${F}`, string>;
