import { type ChildProcessWithoutNullStreams, spawn } from "node:child_process";
import { once } from "node:events";
import { createInterface } from "node:readline";

export type Request = { readonly do: string; readonly [key: string]: unknown };

/** The Rust side: crates/uncut-store/examples/store_probe.rs, one request at a time. */
export class Probe {
  private readonly child: ChildProcessWithoutNullStreams;
  private readonly answers: AsyncIterator<string>;

  constructor(binary: string, modules: string, dataFolder: string) {
    this.child = spawn(binary, [modules, dataFolder]);
    this.child.stderr.pipe(process.stderr);
    this.answers = createInterface({ input: this.child.stdout })[Symbol.asyncIterator]();
  }

  get pid() {
    return this.child.pid;
  }

  async ask(request: Request): Promise<any> {
    this.child.stdin.write(`${JSON.stringify(request)}\n`);
    const { value, done } = await this.answers.next();
    if (done) throw new Error(`The probe ended at ${request.do}`);
    const answer = JSON.parse(value);
    if (answer?.crash) throw new Error(`${request.do}: ${answer.crash}`);
    return answer;
  }

  async kill() {
    this.child.kill("SIGKILL");
    await once(this.child, "exit");
  }

  async stop() {
    this.child.stdin.end();
    await once(this.child, "exit");
  }
}
