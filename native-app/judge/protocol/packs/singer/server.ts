import { serve } from "@uncut/plugin-sdk";

serve({ manifest: new URL("./uncut.module.json", import.meta.url), tools: {} });
