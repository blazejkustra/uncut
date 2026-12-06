import { VOICE_TAKE_PATH, type GeneratorChoice, type KeyProvider, type VoiceCloneRequest } from "@uncut/contracts";
import { bridge } from "../../bridge.ts";
import { set } from "../core.ts";
import { call, plainError, uploadOne } from "../server.ts";
import type { GenerateDraft } from "../types.ts";
import { actions } from "../actions.ts";

let draftSeq = 0;

export const generateActions = {
  // ---- generators and keys (D99) ----
  async listGenerators() {
    const result = await call((c) => c["generate.list"]({}));
    if (result.ok) set({ generators: result.value });
  },
  async startGenerate(draft: GenerateDraft, placeAt?: number) {
    set({ generateError: undefined });
    const result = await call((c) =>
      c["generate.start"]({
        generator: draft.generator,
        prompt: draft.prompt,
        ...(draft.kind ? { kind: draft.kind } : {}),
        ...(draft.size ? { size: draft.size } : {}),
        ...(draft.seconds !== undefined ? { seconds: draft.seconds } : {}),
        ...(draft.options && Object.keys(draft.options).length ? { options: draft.options } : {}),
        ...(placeAt !== undefined ? { placeAt } : {}),
      }),
    );
    if (!result.ok) {
      set({ generateError: plainError(result.error) });
      void actions.listGenerators();
    }
  },
  cancelGenerate: (jobId: string) => call((c) => c["generate.cancel"]({ jobId })),
  /** A plugin generator's choices for an option, from the plugin (#108: the account's voices); an error in words. */
  async generatorChoices(generator: string, option: string): Promise<{ readonly choices: ReadonlyArray<GeneratorChoice> } | { readonly error: string }> {
    const result = await call((c) => c["generate.choices"]({ generator, option }));
    return result.ok ? { choices: result.value } : { error: plainError(result.error) };
  },
  /** Clones a voice for the offline voiceover; its progress comes on voices.state. Returns the job's id when it started. */
  async cloneVoice(request: VoiceCloneRequest) {
    set({ voiceError: undefined });
    const result = await call((c) => c["voices.clone"](request));
    if (!result.ok) return void set({ voiceError: plainError(result.error) });
    return result.value.jobId;
  },
  /** A recording from Clone a voice, up to the server's data folder: its path there for cloneVoice, or why not. */
  uploadVoiceTake: (blob: Blob) => uploadOne(new File([blob], "Recording.webm", { type: blob.type }), VOICE_TAKE_PATH),
  cancelClone: () => call((c) => c["voices.cancel"]({})),
  async removeVoice(id: string) {
    set({ voiceError: undefined });
    const result = await call((c) => c["voices.remove"]({ id }));
    if (!result.ok) set({ voiceError: plainError(result.error) });
    return result.ok;
  },
  /** "Edit prompt" on a generated result: the Generate tab with its generator, prompt and settings. */
  editPrompt(draft: GenerateDraft) {
    set({ generateDraft: { ...draft, seq: ++draftSeq }, generateError: undefined });
  },
  async listKeys() {
    const result = await call((c) => c["keys.list"]({}));
    if (result.ok) set({ keys: result.value });
  },
  /** Stores a key (it goes to the server once and never comes back). Returns whether it was saved. */
  async setKey(provider: KeyProvider, key: string) {
    set({ keysError: undefined });
    const result = await call((c) => c["keys.set"]({ provider, key }));
    if (!result.ok) {
      set({ keysError: plainError(result.error) });
      return false;
    }
    set({ keys: result.value });
    void actions.listGenerators();
    return true;
  },
  async removeKey(provider: KeyProvider) {
    set({ keysError: undefined });
    const result = await call((c) => c["keys.remove"]({ provider }));
    if (result.ok) set({ keys: result.value });
    else set({ keysError: plainError(result.error) });
    void actions.listGenerators();
  },
  /** Settings › Keys. */
  openKeys() {
    set({ setupOpen: true, setupFocus: "keys" });
    void actions.checkSetup();
    void actions.listKeys();
  },
  copy: (text: string) => bridge.copyText(text),
  /** Finish (or skip) onboarding; it won't open on launch again. */
  async finishSetup(next: "new-project" | "stay") {
    set({ setupOpen: false, setupFocus: undefined });
    void actions.listGenerators();
    await call((c) => c["setup.complete"]({}));
    if (next === "new-project") actions.showNewProject();
  },
};
