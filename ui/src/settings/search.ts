// Settings search: which rows match what the user typed.

/** Rows whose text (title + description) contains `query`, case-insensitive and Turkish-aware
 *  (İ/ı fold correctly). An empty or blank query matches nothing. */
export function filterRows<R extends { id: string; section: string }>(rows: R[], query: string, text: (id: string) => string): R[] {
  const q = query.trim().toLocaleLowerCase("tr");
  if (!q) return [];
  return rows.filter((r) => text(r.id).toLocaleLowerCase("tr").includes(q));
}

/** Rows the user can see now: developer-only rows appear only in developer mode. */
export function visibleRows<R extends { devOnly?: boolean }>(rows: R[], developer: boolean): R[] {
  return rows.filter((r) => !r.devOnly || developer);
}
