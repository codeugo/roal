// Client profile names look like `qbittorrent-5.0.0.client` or `utorrent-3.5.0_43916.client`.

export interface ClientProfile {
  file: string;
  family: string;
  familyLabel: string;
  version: string;
  build: string | null;
  label: string;
}

export interface ClientGroup {
  family: string;
  label: string;
  clients: ClientProfile[];
}

const FAMILY_LABELS: Record<string, string> = {
  bittorrent: 'BitTorrent',
  deluge: 'Deluge',
  leap: 'Leap',
  qbittorrent: 'qBittorrent',
  rtorrent: 'rTorrent',
  transmission: 'Transmission',
  utorrent: 'µTorrent',
  vuze: 'Vuze',
};

export function parseClient(file: string): ClientProfile {
  const stem = file.replace(/\.client$/i, '');
  const dash = stem.indexOf('-');
  const family = (dash > 0 ? stem.slice(0, dash) : stem).toLowerCase();
  const rest = dash > 0 ? stem.slice(dash + 1) : '';
  const underscore = rest.indexOf('_');
  const version = underscore >= 0 ? rest.slice(0, underscore) : rest;
  const build = underscore >= 0 ? rest.slice(underscore + 1) : null;
  const familyLabel = FAMILY_LABELS[family] ?? (family ? family[0]!.toUpperCase() + family.slice(1) : file);
  const label = [familyLabel, version, build ? `(${build})` : ''].filter(Boolean).join(' ');
  return { file, family, familyLabel, version, build, label };
}

function segments(v: string | null): number[] {
  if (!v) return [];
  return v.split(/[.\-_]/).map((s) => {
    const n = Number.parseInt(s, 10);
    return Number.isNaN(n) ? 0 : n;
  });
}

/** Compares dotted versions numerically (`4.10.0` > `4.9.9`). */
export function compareVersions(a: string | null, b: string | null): number {
  const x = segments(a);
  const y = segments(b);
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    const d = (x[i] ?? 0) - (y[i] ?? 0);
    if (d !== 0) return d;
  }
  return 0;
}

/** Groups profiles by family (families alphabetical), newest version first within a family. */
export function groupClients(files: readonly string[], query = ''): ClientGroup[] {
  const q = query.trim().toLowerCase();
  const groups = new Map<string, ClientGroup>();
  for (const file of files) {
    const profile = parseClient(file);
    if (q && !`${profile.label} ${profile.file}`.toLowerCase().includes(q)) continue;
    let group = groups.get(profile.family);
    if (!group) {
      group = { family: profile.family, label: profile.familyLabel, clients: [] };
      groups.set(profile.family, group);
    }
    group.clients.push(profile);
  }
  const sorted = [...groups.values()].sort((a, b) =>
    a.label.localeCompare(b.label, 'en', { sensitivity: 'base' }),
  );
  for (const g of sorted) {
    g.clients.sort((a, b) => compareVersions(b.version, a.version) || compareVersions(b.build, a.build));
  }
  return sorted;
}
