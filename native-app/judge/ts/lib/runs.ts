/** Equal neighbours as [count, value]. */
export function runsOf(levels: ReadonlyArray<number>): Array<[number, number]> {
  const runs: Array<[number, number]> = [];
  for (const db of levels) {
    const last = runs.at(-1);
    if (last && last[1] === db) last[0]++;
    else runs.push([1, db]);
  }
  return runs;
}
