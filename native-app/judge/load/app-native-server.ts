import type { AppUnderTest, ExportRequest, RunningApp } from "./app.ts";
import { timedExport } from "./export-job.ts";
import { startNativeServer } from "./native-server.ts";

const NO_WINDOW = "this measures the native app without its window: only exports and calls";
const notHere = async () => {
  throw new Error(NO_WINDOW);
};

async function launch(dataDir: string): Promise<RunningApp> {
  const { pid, client, stop } = await startNativeServer(dataDir, "server");
  const timedCall = async (method: string, payload: unknown) => {
    const started = performance.now();
    await client.ok(method as "project.open", payload);
    return performance.now() - started;
  };
  return {
    pid,
    openProject: (dir) => timedCall("project.open", { dir }),
    timedCall,
    exportVideo: (request: ExportRequest) => timedExport(client, request),
    playThrough: notHere,
    placePlayhead: notHere,
    splitAtPlayhead: notHere,
    undo: notHere,
    letGo: async () => undefined,
    close: async () => {
      client.close();
      await stop();
    },
  };
}

export const nativeServer: AppUnderTest = { launch, timeLaunch: notHere, drawsScripts: true };
