// The offline voiceover's Clone a voice (Reverb). By default the user records themselves reading a
// short script (VoiceRecord), so the transcript and language are known. A clip from Media or a file
// on this Mac also works: where the speech starts and how long, and Whisper writes what it says
// unless it's typed here. Either way a name and the user's confirmation that they may use the
// voice. Progress and Cancel stay in the form; the new voice is picked once it's ready. A cloned
// voice that's picked can be removed here.
import { Check, FileAudio, LoaderCircle, Mic, Trash2, X } from "lucide-react";
import type { GeneratorChoice } from "@uncut/contracts";
import React, { useEffect, useState } from "react";

import { bridge } from "../../state/bridge.ts";
import { actions, type Project, useAppPick } from "../../state/store.ts";
import { VoiceRecord } from "./VoiceRecord.tsx";
import { DEFAULT_NAME, recordingRequest, type Take } from "./voiceTake.ts";

const CONSENT = "I have the right to use this voice";
const OWN_CONSENT = "This is my own voice and I agree to clone it";
const FILE = "file";
const RECORD = "record";

const clipsOf = (project: Project | undefined) => (project?.media ?? []).filter((m) => m.kind === "audio" || m.kind === "video");

/** A number from a field, clamped; the fallback when it isn't one. */
const numberOf = (text: string, min: number, max: number, fallback: number) => {
  const n = Number(text);
  return Number.isFinite(n) ? Math.min(max, Math.max(min, n)) : fallback;
};

const DEFAULT_VOICE = "en_male_narrator_1";

export function VoiceClone({
  languages,
  selected,
  onPick,
}: {
  languages: ReadonlyArray<GeneratorChoice>;
  selected: string | undefined;
  onPick: (voiceId: string) => void;
}) {
  const app = useAppPick("connection", "snapshot", "voices", "voiceError");
  const online = app.connection === "connected";
  const clips = clipsOf(app.snapshot?.project as Project | undefined);
  const job = app.voices?.clone;
  const running = job?.phase === "running";
  const [open, setOpen] = useState(false);
  const [source, setSource] = useState("");
  const [file, setFile] = useState<string | undefined>();
  const [start, setStart] = useState("0");
  const [seconds, setSeconds] = useState("10");
  const [name, setName] = useState<string | undefined>();
  const [take, setTake] = useState<Take | undefined>();
  const [sending, setSending] = useState(false);
  const [uploadError, setUploadError] = useState<string | undefined>();
  const [transcript, setTranscript] = useState("");
  const [language, setLanguage] = useState("");
  const [consent, setConsent] = useState(false);
  const [startedId, setStartedId] = useState<string | undefined>();

  const picked = source || RECORD;
  const typed = transcript.trim().length > 0;
  const spoken = language || (typed ? "en" : "");
  const fromFile = picked === FILE;
  const fromRecord = picked === RECORD;
  const named = name ?? (fromRecord ? DEFAULT_NAME : "");
  const hasSource = fromRecord ? !!take : fromFile ? !!file : !!picked;
  const ready = online && !running && !sending && consent && named.trim().length > 0 && hasSource;

  useEffect(() => {
    if (!job || job.id !== startedId || job.phase !== "done" || !job.voice) return;
    onPick(job.voice.id);
    setOpen(false);
    setName(undefined);
    setTranscript("");
    setLanguage("");
    setConsent(false);
  }, [job?.id, job?.phase, startedId]);

  const chooseFile = async () => {
    const [path] = await bridge.chooseMedia();
    if (path) setFile(path);
  };
  const clipRequest = () => ({
    ...(fromFile ? { path: file! } : { media: picked }),
    start: numberOf(start, 0, 1e6, 0),
    seconds: numberOf(seconds, 3, 15, 10),
    name: named.trim(),
    ...(typed ? { transcript: transcript.trim() } : {}),
    ...(spoken ? { language: spoken } : {}),
    consent,
  });
  const recordedRequest = async (recorded: Take) => {
    const uploaded = await actions.uploadVoiceTake(recorded.blob);
    if ("message" in uploaded) return void setUploadError(`The recording couldn't be sent to the server: ${uploaded.message}`);
    return recordingRequest(uploaded.path, recorded, named, consent);
  };
  const clone = async () => {
    if (!ready) return;
    setUploadError(undefined);
    setSending(true);
    const request = fromRecord ? await recordedRequest(take!) : clipRequest();
    const jobId = request && (await actions.cloneVoice(request));
    setSending(false);
    if (jobId) setStartedId(jobId);
  };

  const done = job?.phase === "done" && job.id === startedId && job.voice;
  const mine = app.voices?.voices.find((v) => v.id === selected && !v.preset);
  const remove = async () => {
    if (!mine) return;
    await actions.removeVoice(mine.id);
    onPick(DEFAULT_VOICE);
  };
  if (!open && !running)
    return (
      <div className="gen-clone-closed">
        <button className="link-btn" data-testid="voice-clone-open" disabled={!online} onClick={() => setOpen(true)}>
          <Mic />
          Clone a voice
        </button>
        {mine && (
          <button className="link-btn" data-testid="voice-remove" disabled={!online} title={`Remove ${mine.name} from this Mac`} onClick={() => void remove()}>
            <Trash2 />
            Remove this voice
          </button>
        )}
        {done && (
          <span className="gen-clone-done small" data-testid="voice-cloned">
            <Check />
            {job.voice!.name} is ready
          </span>
        )}
      </div>
    );
  return (
    <div className="gen-clone" data-testid="voice-clone">
      <div className="gen-clone-head">
        <span>Clone a voice</span>
        {!running && (
          <button className="icon-btn" title="Close" data-testid="voice-clone-close" onClick={() => setOpen(false)}>
            <X />
          </button>
        )}
      </div>
      <div className="gen-opt">
        <span className="k">Voice from</span>
        <select
          className="field input gen-select"
          data-testid="voice-clone-source"
          aria-label="Voice from"
          value={picked}
          disabled={running || sending}
          onChange={(e) => setSource(e.target.value)}
        >
          <option value={RECORD}>Record my voice</option>
          {clips.map((m) => (
            <option key={m.id} value={m.id}>
              {m.name}
            </option>
          ))}
          <option value={FILE}>A file on this Mac</option>
        </select>
      </div>
      {fromRecord && <VoiceRecord disabled={running || sending} onTake={setTake} />}
      {fromFile && (
        <div className="gen-opt">
          <span className="k" />
          <button className="link-btn gen-clone-file" data-testid="voice-clone-file" disabled={running} onClick={() => void chooseFile()}>
            <FileAudio />
            {file ? file.split("/").pop() : "Choose a file"}
          </button>
        </div>
      )}
      {!fromRecord && (
        <div className="gen-opt">
          <span className="k">From</span>
          <input
            className="field input gen-num"
            data-testid="voice-clone-start"
            aria-label="Start, in seconds"
            inputMode="decimal"
            value={start}
            disabled={running}
            onChange={(e) => setStart(e.target.value)}
          />
          <span className="small muted">s, for</span>
          <input
            className="field input gen-num"
            data-testid="voice-clone-seconds"
            aria-label="Length, in seconds"
            title="3 to 15 seconds of one person speaking"
            inputMode="decimal"
            value={seconds}
            disabled={running}
            onChange={(e) => setSeconds(e.target.value)}
          />
          <span className="small muted">s</span>
        </div>
      )}
      <div className="gen-opt">
        <span className="k">Name</span>
        <input
          className="field input gen-text"
          data-testid="voice-clone-name"
          placeholder={DEFAULT_NAME}
          maxLength={60}
          value={named}
          disabled={running || sending}
          onChange={(e) => setName(e.target.value)}
        />
      </div>
      {!fromRecord && (
        <>
          <div className="gen-opt">
            <span className="k">It says</span>
            <input
              className="field input gen-text"
              data-testid="voice-clone-transcript"
              placeholder="Leave empty and Whisper writes it"
              maxLength={1000}
              value={transcript}
              disabled={running}
              onChange={(e) => setTranscript(e.target.value)}
            />
          </div>
          <div className="gen-opt">
            <span className="k">Language</span>
            <select
              className="field input gen-select"
              data-testid="voice-clone-language"
              aria-label="The clip's language"
              value={spoken}
              disabled={running}
              onChange={(e) => setLanguage(e.target.value)}
            >
              {!typed && <option value="">Whisper hears it</option>}
              {languages.map((l) => (
                <option key={String(l.value)} value={String(l.value)}>
                  {l.label}
                </option>
              ))}
            </select>
          </div>
        </>
      )}
      <label className="gen-toggle gen-clone-consent" data-testid="voice-clone-consent">
        <input type="checkbox" checked={consent} disabled={running || sending} onChange={(e) => setConsent(e.target.checked)} />
        <span>{fromRecord ? OWN_CONSENT : CONSENT}</span>
      </label>
      {running ? (
        <div className="import-progress gen-progress" data-testid="voice-clone-progress">
          <LoaderCircle className="spin" />
          <span className="gen-status">{job.status ?? "Working…"}</span>
          <button className="link-btn" data-testid="voice-clone-cancel" disabled={!online} onClick={() => void actions.cancelClone()}>
            <X />
            Cancel
          </button>
          <div className="bar indeterminate">
            <span />
          </div>
        </div>
      ) : (
        <button className="btn gen-clone-run" data-testid="voice-clone-run" disabled={!ready} onClick={() => void clone()}>
          {sending ? "Sending the recording…" : "Clone voice"}
        </button>
      )}
      {(uploadError || app.voiceError || (job?.phase === "failed" && job.id === startedId)) && (
        <div className="inline-error small" data-testid="voice-clone-error">
          {uploadError ?? app.voiceError ?? job?.error}
        </div>
      )}
    </div>
  );
}
