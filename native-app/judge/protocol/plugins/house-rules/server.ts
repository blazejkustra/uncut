import { serve } from "@uncut/plugin-sdk";

serve({
  manifest: new URL("./uncut.module.json", import.meta.url),
  tools: {},
  fallback: async (args) => {
    const project = args.project as { tracks: Array<unknown> };
    const findings = [
      { rule: "judge.house.tracks", message: `There are ${project.tracks.length} tracks.`, frame: 12 },
      { rule: "judge.house.hype", message: "Not a rule of the program." },
    ];
    return { content: [{ type: "text", text: "looked" }], structuredContent: { findings } };
  },
});
