/** A small disk that both sides of the judge read alike. It doesn't tell upper from lower case, as a Mac's. */
export interface DiskMap {
  readonly folders: ReadonlyArray<string>;
  readonly files: ReadonlyArray<string>;
  /** From a path to the absolute path it leads to. */
  readonly links: Readonly<Record<string, string>>;
}

const MOST_LINKS = 20;

export class FakeDisk {
  readonly #known = new Map<string, { readonly path: string; readonly kind: "dir" | "file"; readonly to?: string }>();

  constructor({ folders, files, links }: DiskMap) {
    for (const path of ["/", ...folders]) this.#known.set(path.toLowerCase(), { path, kind: "dir" });
    for (const path of files) this.#known.set(path.toLowerCase(), { path, kind: "file" });
    for (const [path, to] of Object.entries(links)) this.#known.set(path.toLowerCase(), { path, kind: "file", to });
  }

  readonly real = (path: string): string => this.#follow(path, 0);

  #follow(path: string, links: number): string {
    if (links > MOST_LINKS) throw new Error("ELOOP");
    let at = "/";
    const parts = path.split("/").filter(Boolean);
    for (const [index, part] of parts.entries()) {
      const next = this.#known.get(`${at === "/" ? "" : at}/${part}`.toLowerCase());
      if (!next) throw new Error("ENOENT");
      if (next.to) return this.#follow([next.to, ...parts.slice(index + 1)].join("/"), links + 1);
      at = next.path;
    }
    return at;
  }

  readonly names = (folder: string): Array<string> => {
    const real = this.real(folder);
    if (this.#known.get(real.toLowerCase())?.kind !== "dir") throw new Error("ENOTDIR");
    const start = real === "/" ? "/" : `${real}/`;
    const inside = [...this.#known.values()].map(({ path }) => path).filter((path) => path !== "/" && path.startsWith(start));
    return inside.map((path) => path.slice(start.length)).filter((name) => !name.includes("/"));
  };

  readonly kind = (path: string): "dir" | "file" | undefined => {
    try {
      return this.#known.get(this.real(path).toLowerCase())?.kind;
    } catch {
      return undefined;
    }
  };
}
