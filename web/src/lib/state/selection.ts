// List-view selection, as in native report views: click, Ctrl-click, Shift-click, keyboard
// cursor moves with Shift / Ctrl, select all. Pure functions over an ordered list of ids.

export interface Selection {
  selected: ReadonlySet<string>;
  /** Where Shift-ranges start. */
  anchor: string | null;
  /** The focused row (keyboard cursor). */
  cursor: string | null;
}

export interface Modifiers {
  /** Ctrl on Windows / Linux, Cmd on macOS. */
  toggle?: boolean;
  shift?: boolean;
}

export const EMPTY_SELECTION: Selection = { selected: new Set(), anchor: null, cursor: null };

function range(order: readonly string[], from: string | null, to: string): string[] {
  const end = order.indexOf(to);
  const start = from === null ? -1 : order.indexOf(from);
  if (end < 0) return [];
  if (start < 0) return [to];
  return order.slice(Math.min(start, end), Math.max(start, end) + 1);
}

/** A click on row `id`. */
export function clickRow(
  sel: Selection,
  order: readonly string[],
  id: string,
  mods: Modifiers = {},
): Selection {
  if (mods.shift) {
    const anchor = sel.anchor !== null && order.includes(sel.anchor) ? sel.anchor : id;
    const span = range(order, anchor, id);
    const selected = new Set(mods.toggle ? [...sel.selected, ...span] : span);
    return { selected, anchor, cursor: id };
  }
  if (mods.toggle) {
    const selected = new Set(sel.selected);
    if (selected.has(id)) selected.delete(id);
    else selected.add(id);
    return { selected, anchor: id, cursor: id };
  }
  return { selected: new Set([id]), anchor: id, cursor: id };
}

/**
 * Keyboard move of the cursor to `order[index]` (clamped): plain moves select the row, Shift
 * extends from the anchor, Ctrl only moves the focus.
 */
export function moveTo(
  sel: Selection,
  order: readonly string[],
  index: number,
  mods: Modifiers = {},
): Selection {
  if (order.length === 0) return sel;
  const id = order[Math.max(0, Math.min(order.length - 1, index))]!;
  if (mods.shift) return clickRow(sel, order, id, { shift: true, toggle: mods.toggle });
  if (mods.toggle) return { ...sel, cursor: id };
  return clickRow(sel, order, id);
}

/** Ctrl+Space: toggles the row under the cursor. */
export function toggleCursor(sel: Selection, order: readonly string[]): Selection {
  return sel.cursor !== null && order.includes(sel.cursor)
    ? clickRow(sel, order, sel.cursor, { toggle: true })
    : sel;
}

export function selectAll(sel: Selection, order: readonly string[]): Selection {
  return {
    selected: new Set(order),
    anchor: sel.anchor ?? order[0] ?? null,
    cursor: sel.cursor ?? order[0] ?? null,
  };
}

/** Drops ids that are no longer listed (keeps the object when nothing changed). */
export function prune(sel: Selection, present: ReadonlySet<string>): Selection {
  let changed = false;
  const selected = new Set<string>();
  for (const id of sel.selected) {
    if (present.has(id)) selected.add(id);
    else changed = true;
  }
  const anchor = sel.anchor !== null && present.has(sel.anchor) ? sel.anchor : null;
  const cursor = sel.cursor !== null && present.has(sel.cursor) ? sel.cursor : null;
  if (!changed && anchor === sel.anchor && cursor === sel.cursor) return sel;
  return { selected, anchor, cursor };
}
