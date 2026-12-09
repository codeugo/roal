import { describe, expect, it } from 'vitest';
import { compareVersions, groupClients, parseClient } from './clients';

describe('parseClient', () => {
  it('parses family, version and build', () => {
    expect(parseClient('qbittorrent-5.0.0.client')).toMatchObject({
      family: 'qbittorrent',
      familyLabel: 'qBittorrent',
      version: '5.0.0',
      build: null,
      label: 'qBittorrent 5.0.0',
    });
    expect(parseClient('utorrent-3.5.0_43916.client')).toMatchObject({
      family: 'utorrent',
      familyLabel: 'µTorrent',
      version: '3.5.0',
      build: '43916',
      label: 'µTorrent 3.5.0 (43916)',
    });
    expect(parseClient('rtorrent-0.9.6_0.13.6.client').build).toBe('0.13.6');
  });

  it('copes with unknown families and odd names', () => {
    expect(parseClient('newclient-1.2.client').familyLabel).toBe('Newclient');
    expect(parseClient('weird.client').family).toBe('weird');
  });
});

describe('compareVersions', () => {
  it('compares numerically', () => {
    expect(compareVersions('4.10.0', '4.9.9')).toBeGreaterThan(0);
    expect(compareVersions('4.3.0', '4.3.0.1')).toBeLessThan(0);
    expect(compareVersions('5.0.0', '5.0.0')).toBe(0);
    expect(compareVersions(null, '1')).toBeLessThan(0);
  });
});

describe('groupClients', () => {
  const files = [
    'utorrent-3.5.0_43916.client',
    'qbittorrent-4.6.7.client',
    'qbittorrent-5.0.0.client',
    'qbittorrent-4.10.0.client',
    'utorrent-3.5.0_44090.client',
    'deluge-2.1.1.client',
    'transmission-3.00.client',
  ];

  it('groups by family alphabetically, newest first', () => {
    const groups = groupClients(files);
    expect(groups.map((g) => g.label)).toEqual(['Deluge', 'qBittorrent', 'Transmission', 'µTorrent']);
    expect(groups[1]!.clients.map((c) => c.version)).toEqual(['5.0.0', '4.10.0', '4.6.7']);
    expect(groups[3]!.clients.map((c) => c.build)).toEqual(['44090', '43916']);
  });

  it('filters by query on label and file name', () => {
    expect(groupClients(files, 'qbit 5').length).toBe(0);
    expect(groupClients(files, 'qbittorrent 5')[0]!.clients).toHaveLength(1);
    expect(groupClients(files, '44090')[0]!.clients[0]!.file).toBe('utorrent-3.5.0_44090.client');
    expect(groupClients(files, 'µtorrent')).toHaveLength(1);
  });
});
