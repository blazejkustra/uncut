// Issue #215: the turn cards' Undo turn state costs no dry run per publish, however many turns the
// session has; the dry run runs when Undo turn is refused (checkUndo) and the card then shows why.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { loadModules, validateProject } from "../../packages/core/src/timeline/validate.ts";
import { applyEdit, createSession, undoTurn } from "../../packages/core/src/timeline/apply-ops.ts";
import type { Project, Session } from "../../packages/core/src/timeline/types.ts";
import { checkUndo, undoState } from "../../apps/server/src/agent/turns/notes.ts";
import type { StoredTurn } from "../../apps/server/src/agent/session/types.ts";
import type { ProjectView } from "../../apps/server/src/project/projects.ts";

const modules = await loadModules(new URL("../../spec/modules/builtin/", import.meta.url).pathname);
const promo: Project = JSON.parse(await readFile(new URL("../../spec/examples/close-the-loop.uncut/project.json", import.meta.url), "utf8"));
let validations = 0;
const validate = (p: Project) => (validations++, validateProject(p, modules));

const viewOf = (session: Session) =>
  ({ dir: "/p", openId: 1, openRevision: 0, session, initial: promo, unlogged: [], stateAt: () => undefined, undone: new Map() }) as ProjectView;
const turnOf = (id: string, session: Session) =>
  ({
    id,
    status: "done",
    edits: session.log.filter((e) => e.turnId === id).map((e) => ({ revision: e.revision, summary: e.summary ?? "" })),
  }) as unknown as StoredTurn;

function sessionOf(turns: number) {
  let session = createSession(promo);
  for (let k = 0; k < turns; k++) {
    const ops = [{ op: "update_item", item: "txt-hook", set: { text: `Pass ${k}` } }] as const;
    session = applyEdit(session, { actor: "agent", turnId: `t${k}`, summary: `pass ${k}`, ops: [...ops] }, validate);
  }
  return session;
}

/** What stateNow does for each turn on a publish: the validations it costs, and the states. */
function publish(session: Session, turns: number) {
  validations = 0;
  const view = viewOf(session);
  const states = Array.from({ length: turns }, (_, k) => undoState(turnOf(`t${k}`, session), view, 1, validate).state);
  return { validations, states };
}

test("#215: a publish's undo states validate nothing, at 10 turns as at 40", () => {
  for (const turns of [10, 40]) {
    const { validations: count, states } = publish(sessionOf(turns), turns);
    assert.equal(count, 0, `${turns} turns`);
    assert.deepEqual(new Set(states), new Set(["available"]));
  }
});

test("#215: a refused Undo turn's check shows the turn blocked with its reason until the project changes", () => {
  let session = applyEdit(
    createSession(promo),
    {
      actor: "agent",
      turnId: "t1",
      summary: "add a label",
      ops: [{ op: "insert_item", track: "t1", item: { id: "txt-new", type: "text", start: 760, duration: 60, text: "x" } as never }],
    },
    validate,
  );
  session = applyEdit(session, { actor: "user", summary: "reword it", ops: [{ op: "update_item", item: "txt-new", set: { text: "y" } }] }, validate);
  const turn = turnOf("t1", session);
  assert.equal(undoState(turn, viewOf(session), 1, validate).state, "available", "no dry run before the click");

  const checked = checkUndo(turn, viewOf(session), 1, validate);
  assert.deepEqual(checked, { state: "blocked", reason: "A later edit builds on it: reword it. Undo that first." });
  assert.deepEqual(undoState(turn, viewOf(session), 1, validate), checked, "the card shows it now");
  validations = 0;
  checkUndo(turn, viewOf(session), 1, validate);
  assert.equal(validations, 0, "checked once per session");

  const next = applyEdit(session, { actor: "user", ops: [{ op: "update_item", item: "txt-hook", set: { text: "z" } }] }, validate);
  assert.equal(undoState(turnOf("t1", next), viewOf(next), 1, validate).state, "available", "a new session isn't checked yet");
});

test("#215: an available turn's check passes and the real undo takes it back", () => {
  const session = sessionOf(3);
  const turn = turnOf("t1", session);
  assert.deepEqual(checkUndo(turn, viewOf(session), 1, validate), { state: "available" });
  const undone = undoTurn(promo, session, "t1", validate);
  assert.deepEqual(
    undone.log.map((e) => e.turnId),
    ["t0", "t2"],
  );
});
