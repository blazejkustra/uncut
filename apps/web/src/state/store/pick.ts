/** `keys` of `from`, as the `last` object while none of them changed (a stable snapshot for useSyncExternalStore). */
export function pickFields<S extends object, K extends keyof S>(from: S, keys: ReadonlyArray<K>, last: Pick<S, K> | undefined): Pick<S, K> {
  if (last && keys.every((k) => last[k] === from[k])) return last;
  const picked: Partial<Pick<S, K>> = {};
  for (const k of keys) picked[k] = from[k];
  return picked as Pick<S, K>;
}
