import { plugin } from "bun";

plugin({
  name: "uncut-plugin-sdk",
  setup(build) {
    build.module("@uncut/plugin-sdk", async () => ({
      exports: await import("./index.ts"),
      loader: "object",
    }));
  },
});
