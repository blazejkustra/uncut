export interface RunningApp {
  readonly pid: number;
  /** Opens a project from the welcome screen; milliseconds from the click to its first picture. */
  readonly openProject: (dir: string) => Promise<number>;
  /** Plays from the first frame to the end. */
  readonly playThrough: () => Promise<void>;
  readonly placePlayhead: (frame: number) => Promise<void>;
  /** Milliseconds from the key press until the timeline shows the change, painted. */
  readonly splitAtPlayhead: () => Promise<number>;
  readonly undo: () => Promise<number>;
  /** One request to the engine, as the window makes it; milliseconds until its answer. */
  readonly timedCall: (method: string, payload: unknown) => Promise<number>;
  readonly exportVideo: (request: ExportRequest) => Promise<ExportOutcome>;
  /** Drops every test connection, so nothing but the app itself is measured. */
  readonly letGo: () => Promise<void>;
  readonly close: () => Promise<void>;
}

export interface ExportRequest {
  readonly output: string;
  readonly quality: "draft" | "standard" | "high";
  readonly loudness: "off" | "normal" | "target";
  readonly targetLufs?: number;
  readonly motionBlur?: boolean;
  readonly overwrite?: boolean;
  readonly range?: { readonly from: number; readonly to: number };
  readonly video?: ExportVideo;
}

export interface ExportVideo {
  readonly codec?: string;
  readonly encoder?: "hardware" | "software";
  readonly bitrateMbps?: number;
  readonly shortSide?: number;
  readonly fps?: number;
  readonly alpha?: boolean;
}

export interface ExportOutcome {
  readonly wallSeconds: number;
  readonly encoder?: string;
  readonly codec?: string;
  readonly warnings: ReadonlyArray<string>;
}

export interface LaunchTimes {
  readonly windowMs: number;
  readonly firstPaintMs: number;
  readonly lastPaintMs: number;
}

export interface AppUnderTest {
  readonly launch: (dataDir: string, projects: ReadonlyArray<string>) => Promise<RunningApp>;
  readonly timeLaunch: (dataDir: string) => Promise<LaunchTimes>;
  /** Its graphics are scripts, where the TypeScript app has HTML. */
  readonly drawsScripts?: boolean;
}

export async function appUnderTest(name: string): Promise<AppUnderTest> {
  if (name === "typescript") return (await import("./app-typescript.ts")).typescriptApp;
  if (name === "native") return (await import("./app-native.ts")).nativeApp;
  if (name === "native-server") return (await import("./app-native-server.ts")).nativeServer;
  throw new Error(`No adapter for "${name}": write one that implements AppUnderTest and list it in app.ts.`);
}
