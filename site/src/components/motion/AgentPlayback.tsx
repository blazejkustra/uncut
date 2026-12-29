"use client";
import { ArrowUp, ChevronDown, ChevronRight, Plus, Square } from "./icons.tsx";
import { usePlayback } from "./usePlayback.ts";

const PROMPT = "Cut a 24 second film of one orbit. Soft music, a quiet title.";
const REPLY = "Six shots in 24 seconds, from the desert to the night side. The aurora holds longest.";
const SHOT_FRAMES = [130, 110, 110, 120, 140, 110];
const ALT =
  "The agent's turn on a film of one orbit: the prompt asks for 24 seconds with soft music and a quiet title, then the agent writes a brief, plans a storyboard with 5 shots, cuts the film and sums it up. A card lists 13 edits with Compare, Show edits and Undo.";

const IDLE_MS = 500;
const TYPE_MS = 30;
const SENT_MS = 650;
const DONE_MS = 220;
const WORD_MS = 55;
const HOLD_MS = 6500;

type Row = { kind: "work"; doing: string; runMs: number } | { kind: "plan"; done: string; runMs: number };

const WORKED = "Worked for a moment";

const ROWS: ReadonlyArray<Row> = [
  { kind: "work", doing: "Starting", runMs: 900 },
  { kind: "plan", done: "Brief: One orbit in 24 seconds, desert to night", runMs: 420 },
  { kind: "work", doing: "Thinking", runMs: 1000 },
  { kind: "plan", done: "Storyboard with 5 shots", runMs: 420 },
  { kind: "work", doing: "Thinking", runMs: 1600 },
];

const REPLY_WORD_ENDS = REPLY.split(" ").reduce<Array<number>>((ends, word) => [...ends, (ends.at(-1) ?? -1) + 1 + word.length], []);

function buildTimeline() {
  const waits: Array<number> = [];
  const mark = (ms: number, times = 1) => {
    const first = waits.length;
    for (let i = 0; i < times; i++) waits.push(ms);
    return first;
  };
  mark(IDLE_MS);
  const typing = mark(TYPE_MS, PROMPT.length);
  const sent = mark(SENT_MS);
  const rows = ROWS.map((row) => ({ row, runAt: mark(row.runMs), doneAt: mark(DONE_MS) }));
  const reply = mark(WORD_MS, REPLY_WORD_ENDS.length);
  const end = mark(HOLD_MS);
  return { waits, typing, sent, rows, reply, end };
}

const TIMELINE = buildTimeline();

type RowState = "off" | "run" | "done";

function rowState(step: number, runAt: number, doneAt: number): RowState {
  if (step < runAt) return "off";
  return step < doneAt ? "run" : "done";
}

/** Text that appears from the left while the rest keeps its place in the layout. */
function Revealing({ text, shown, live }: { text: string; shown: number; live: boolean }) {
  return (
    <>
      {text.slice(0, shown)}
      {live && <i className="pb-caret" />}
      <span className="pb-ghost">{text.slice(shown)}</span>
    </>
  );
}

function ThreadRow({ row, state }: { row: Row; state: RowState }) {
  if (row.kind === "plan") {
    return (
      <div className="pb-row pb-plan" data-state={state}>
        <span>{row.done}</span>
        <b>Open the plan</b>
      </div>
    );
  }
  return (
    <div className="pb-row pb-work" data-state={state}>
      <span className="pb-doing">{row.doing}</span>
      <span className="pb-done">
        {WORKED}
        <ChevronRight />
      </span>
    </div>
  );
}

function EditsCard({ state }: { state: RowState }) {
  return (
    <div className="pb-row pb-edits" data-state={state}>
      <div className="pb-edits-head">
        <b>13 edits</b>
        <span>0:00 to 0:24</span>
      </div>
      <svg className="pb-shots" viewBox="0 0 720 6" preserveAspectRatio="none">
        {SHOT_FRAMES.map((frames, i) => {
          const start = SHOT_FRAMES.slice(0, i).reduce((sum, n) => sum + n, 0);
          return <rect key={start} x={start} width={frames - 5} height="6" />;
        })}
      </svg>
      <div className="pb-edits-foot">
        <span>Compare</span>
        <span>Show edits</span>
        <span className="pb-undo">Undo</span>
      </div>
    </div>
  );
}

function Composer({ step }: { step: number }) {
  const { typing, sent, end } = TIMELINE;
  const typed = step < sent ? Math.max(0, step - typing) : 0;
  const sendState = step >= end ? "idle" : step >= sent ? "stop" : typed > 0 ? "ready" : "idle";
  return (
    <div className="pb-composer">
      <div className="pb-composer-box">
        <span className="pb-placeholder" data-hidden={typed > 0}>
          Ask for an edit
        </span>
        <span className="pb-typed">
          <Revealing text={PROMPT} shown={typed} live={typed > 0} />
        </span>
      </div>
      <div className="pb-composer-foot">
        <Plus />
        <span className="pb-model">
          <b>Opus 5.6</b> High <ChevronDown />
        </span>
        <span className="pb-model">
          Auto <ChevronDown />
        </span>
        <span className="pb-spacer" />
        <span className="pb-send" data-state={sendState}>
          <ArrowUp />
          <Square />
        </span>
      </div>
    </div>
  );
}

export default function AgentPlayback() {
  const { root, step, finished } = usePlayback(TIMELINE.waits);
  const { sent, rows, reply, end } = TIMELINE;
  const wordsShown = Math.min(step - reply + 1, REPLY_WORD_ENDS.length);
  const replyChars = wordsShown > 0 ? REPLY_WORD_ENDS[wordsShown - 1]! : 0;
  const atEnd = step >= end ? "done" : "off";
  return (
    <div ref={root} className="pb agent-pb" role="img" aria-label={ALT} data-finished={finished}>
      <div className="pb-body" aria-hidden="true">
        <div className="pb-thread">
          <div className="pb-row pb-user" data-state={step >= sent ? "done" : "off"}>
            {PROMPT}
          </div>
          {rows.map(({ row, runAt, doneAt }) => (
            <ThreadRow key={runAt} row={row} state={rowState(step, runAt, doneAt)} />
          ))}
          <div className="pb-row pb-reply" data-state={step >= reply ? "done" : "off"}>
            <Revealing text={REPLY} shown={replyChars} live={step >= reply && step < end} />
          </div>
          <EditsCard state={atEnd} />
          <div className="pb-row pb-foot" data-state={atEnd}>
            Opus 5.6, 5 s
          </div>
        </div>
        <Composer step={step} />
      </div>
    </div>
  );
}
