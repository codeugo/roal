import { describe, expect, it } from 'vitest';
import {
  clickRow,
  EMPTY_SELECTION,
  moveTo,
  prune,
  selectAll,
  toggleCursor,
  type Selection,
} from './selection';

const order = ['a', 'b', 'c', 'd', 'e'];
const ids = (s: Selection) => [...s.selected].sort();

describe('clickRow', () => {
  it('selects one row on a plain click', () => {
    let s = clickRow(EMPTY_SELECTION, order, 'b');
    s = clickRow(s, order, 'd');
    expect(ids(s)).toEqual(['d']);
    expect(s).toMatchObject({ anchor: 'd', cursor: 'd' });
  });

  it('toggles with Ctrl', () => {
    let s = clickRow(EMPTY_SELECTION, order, 'b');
    s = clickRow(s, order, 'd', { toggle: true });
    expect(ids(s)).toEqual(['b', 'd']);
    s = clickRow(s, order, 'b', { toggle: true });
    expect(ids(s)).toEqual(['d']);
  });

  it('selects ranges from the anchor with Shift, in both directions', () => {
    let s = clickRow(EMPTY_SELECTION, order, 'b');
    s = clickRow(s, order, 'd', { shift: true });
    expect(ids(s)).toEqual(['b', 'c', 'd']);
    s = clickRow(s, order, 'a', { shift: true });
    expect(ids(s)).toEqual(['a', 'b']);
    expect(s.anchor).toBe('b');
  });

  it('adds a range to the selection with Ctrl+Shift', () => {
    let s = clickRow(EMPTY_SELECTION, order, 'a');
    s = clickRow(s, order, 'd', { toggle: true });
    s = clickRow(s, order, 'e', { shift: true, toggle: true });
    expect(ids(s)).toEqual(['a', 'd', 'e']);
  });
});

describe('keyboard', () => {
  it('moves, extends and moves the focus only', () => {
    let s = moveTo(EMPTY_SELECTION, order, 0);
    expect(ids(s)).toEqual(['a']);
    s = moveTo(s, order, 2, { shift: true });
    expect(ids(s)).toEqual(['a', 'b', 'c']);
    s = moveTo(s, order, 4, { toggle: true });
    expect(ids(s)).toEqual(['a', 'b', 'c']);
    expect(s.cursor).toBe('e');
    s = toggleCursor(s, order);
    expect(ids(s)).toEqual(['a', 'b', 'c', 'e']);
    expect(moveTo(s, order, 99).cursor).toBe('e');
    expect(moveTo(s, order, -5).cursor).toBe('a');
  });

  it('selects all', () => {
    expect(ids(selectAll(EMPTY_SELECTION, order))).toEqual(order);
  });
});

describe('prune', () => {
  it('forgets rows that are gone', () => {
    const s = clickRow(clickRow(EMPTY_SELECTION, order, 'a'), order, 'c', { shift: true });
    const p = prune(s, new Set(['b', 'c', 'd']));
    expect(ids(p)).toEqual(['b', 'c']);
    expect(p.anchor).toBeNull();
    expect(prune(p, new Set(order))).toBe(p);
  });
});
