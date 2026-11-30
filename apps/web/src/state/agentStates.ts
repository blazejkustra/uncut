import type { AgentState, AgentStateChange, AgentTurn } from "@uncut/contracts";
import type { Connection } from "./connection.ts";

/**
 * Issue #215: one agent.watch stream's values back into whole states. A turn the server didn't
 * resend keeps the object it had, so the cards of unchanged turns don't render again.
 */
export function agentStates() {
  let known = new Map<string, AgentTurn>();
  return (change: AgentStateChange | null): AgentState | null => {
    if (!change) {
      known = new Map();
      return null;
    }
    const { turnIds, turns: changed, ...rest } = change;
    for (const t of changed) known.set(t.id, t);
    const turns = turnIds.flatMap((id) => known.get(id) ?? []);
    known = new Map(turns.map((t) => [t.id, t]));
    return { ...rest, turns };
  };
}

/**
 * agent.watch (only the turns that changed), or agent.subscribe when the watch fails before its first
 * value: a remote environment's server from before agent.watch (D106).
 */
export function watchAgent(conn: Pick<Connection, "subscribe">, onState: (agent: AgentState | null) => void) {
  const toState = agentStates();
  let heard = false;
  const onChange = (change: AgentStateChange | null) => {
    heard = true;
    onState(toState(change));
  };
  let cancel = conn.subscribe(
    (c) => c["agent.watch"]({}),
    onChange,
    () => {
      if (!heard) cancel = conn.subscribe((c) => c["agent.subscribe"]({}), onState);
    },
  );
  return () => cancel();
}
