export class Random {
  private state: number;

  constructor(seed: number) {
    this.state = seed | 0;
  }

  next(): number {
    this.state = (this.state + 0x6d2b79f5) | 0;
    let t = Math.imul(this.state ^ (this.state >>> 15), 1 | this.state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  }

  int(low: number, high: number): number {
    return low + Math.floor(this.next() * (high - low + 1));
  }

  chance(share: number): boolean {
    return this.next() < share;
  }

  pick<T>(values: ReadonlyArray<T>): T {
    if (!values.length) throw new Error("pick from an empty list");
    return values[this.int(0, values.length - 1)]!;
  }

  some<T>(values: ReadonlyArray<T>, share: number): Array<T> {
    return values.filter(() => this.chance(share));
  }

  weighted<T>(choices: ReadonlyArray<readonly [number, T]>): T {
    const total = choices.reduce((sum, [weight]) => sum + weight, 0);
    let left = this.next() * total;
    for (const [weight, value] of choices) {
      left -= weight;
      if (left < 0) return value;
    }
    return choices.at(-1)![1];
  }

  decimal(low: number, high: number, digits = 2): number {
    return Number((low + this.next() * (high - low)).toFixed(digits));
  }
}
