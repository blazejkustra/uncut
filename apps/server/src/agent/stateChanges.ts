import type { AgentState, AgentStateChange } from "@uncut/contracts";

/**
 * Issue #215: one agent.watch stream's values. Each state carries only the turns that differ from
 * what this stream sent before, so a long session doesn't resend every turn several times a second.
 */
export function stateChanges() {
  let dir: string | undefined;
  let sent = new Map<string, string>();
  return (state: AgentState | null): AgentStateChange | null => {
    if (!state || state.dir !== dir) sent = new Map();
    dir = state?.dir;
    if (!state) return null;
    const next = new Map<string, string>();
    const turns = state.turns.filter((t) => {
      const json = JSON.stringify(t);
      next.set(t.id, json);
      return sent.get(t.id) !== json;
    });
    sent = next;
    return { ...state, turns, turnIds: state.turns.map((t) => t.id) };
  };
}
