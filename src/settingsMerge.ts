// Bring settings saved elsewhere (the memory question, another save) into what the user is
// editing, without losing either side (review 2026-12, N-04/G-14). A three-way merge per
// setting: `base` is what the editing started from, `mine` the screen, `theirs` the file.
// A list (the dictionary, say) counts as one setting.

export type Merged<T> = {
  value: T;
  /// Settings changed both on screen and elsewhere, to different values: the screen's
  /// value is kept, and the user is told (dotted paths, for example "polish.provider").
  conflicts: string[];
};

type Json = null | boolean | number | string | Json[] | { [key: string]: Json };

function isObject(value: unknown): value is { [key: string]: Json } {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function sameValue(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function mergeAt(base: unknown, mine: unknown, theirs: unknown, path: string, conflicts: string[]): unknown {
  if (sameValue(mine, base)) return theirs;
  if (sameValue(theirs, base) || sameValue(mine, theirs)) return mine;
  if (isObject(base) && isObject(mine) && isObject(theirs)) {
    const result: { [key: string]: unknown } = {};
    const keys = new Set([...Object.keys(base), ...Object.keys(mine), ...Object.keys(theirs)]);
    for (const key of keys) {
      const merged = mergeAt(base[key], mine[key], theirs[key], path ? `${path}.${key}` : key, conflicts);
      if (merged !== undefined) result[key] = merged;
    }
    return result;
  }
  conflicts.push(path);
  return mine;
}

/// The merged settings carry `theirs`' revision, so the next save is checked against the
/// file as it is now.
export function mergeSettings<T extends { revision: number }>(base: T, mine: T, theirs: T): Merged<T> {
  const conflicts: string[] = [];
  const merged = mergeAt(
    { ...base, revision: 0 },
    { ...mine, revision: 0 },
    { ...theirs, revision: 0 },
    "",
    conflicts,
  ) as T;
  return { value: { ...merged, revision: theirs.revision }, conflicts };
}

/// Settings older than those the screen already has (an answer that arrived late, after
/// a newer save or switch): never taken in (review 2026-12-10, C3-06).
export function isOlder(latest: { revision: number }, known: { revision: number } | null | undefined): boolean {
  return !!known && latest.revision < known.revision;
}

/// The save was refused only because the settings were saved elsewhere meanwhile: the
/// one error worth retrying with the file as it is now.
export function isRevisionConflict(error: unknown): boolean {
  return String(error).includes("別の操作で変更されました");
}
