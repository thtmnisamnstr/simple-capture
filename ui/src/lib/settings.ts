/** Settings as another window just saved them, with the changes made here since `known` kept: they
 *  are not saved yet. */
export function keepEdits<T extends object>(known: T, mine: T, theirs: T): T {
  const edits = Object.entries(mine).filter(([k, v]) => JSON.stringify(v) !== JSON.stringify(known[k as keyof T]));
  return { ...theirs, ...Object.fromEntries(edits) };
}
