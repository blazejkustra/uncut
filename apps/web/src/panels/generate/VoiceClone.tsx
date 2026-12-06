import { FileAudio, LoaderCircle, X } from "lucide-react";
import type { GeneratorChoice, VoiceCloneRequest } from "@uncut/contracts";
import React, { useEffect, useState } from "react";

import { bridge } from "../../state/bridge.ts";
import { actions, type Project, useAppPick } from "../../state/store.ts";
import { VoiceRecord } from "./VoiceRecord.tsx";
import { clipRequest, DEFAULT_LANGUAGE, DEFAULT_NAME, recordingRequest, SCRIPT, type Take } from "./voiceTake.ts";

const CONSENT = "I have the right to use this voice";
const OWN_CONSENT = "This is my own voice and I agree to clone it";

type Source = "record" | "clip" | "file";
const SOURCES: ReadonlyArray<{ readonly id: Source; readonly label: string }> = [
  { id: "record", label: "Record" },
  { id: "clip", label: "Project clip" },
  { id: "file", label: "File" },
];

const clipsOf = (project: Project | undefined) => (project?.media ?? []).filter((m) => m.kind === "audio" || m.kind === "video");

function SourceSwitch({ value, onChange, disabled }: { value: Source; onChange: (source: Source) => void; disabled: boolean }) {
  return (
    <div className="seg gen-clone-sources" role="radiogroup" aria-label="Voice from" data-testid="voice-clone-source">
      {SOURCES.map((s) => (
        <button
          key={s.id}
          role="radio"
          aria-checked={s.id === value}
          className={s.id === value ? "active" : ""}
          data-testid={`voice-clone-source-${s.id}`}
          disabled={disabled}
          onClick={() => onChange(s.id)}
        >
          {s.label}
        </button>
      ))}
    </div>
  );
}

interface ClipState {
  readonly start: string;
  readonly seconds: string;
  readonly transcript: string;
  readonly language: string;
}

function ClipFields({
  value,
  onChange,
  languages,
  disabled,
}: {
  value: ClipState;
  onChange: (patch: Partial<ClipState>) => void;
  languages: ReadonlyArray<GeneratorChoice>;
  disabled: boolean;
}) {
  const typed = value.transcript.trim().length > 0;
  const spoken = value.language || (typed ? DEFAULT_LANGUAGE : "");
  return (
    <>
      <div className="gen-opt">
        <span className="k">Starts at</span>
        <input
          className="field input gen-num"
          data-testid="voice-clone-start"
          aria-label="Start, in seconds"
          inputMode="decimal"
          value={value.start}
          disabled={disabled}
          onChange={(e) => onChange({ start: e.target.value })}
        />
        <span className="small muted">s</span>
      </div>
      <div className="gen-opt">
        <span className="k">Length</span>
        <input
          className="field input gen-num"
          data-testid="voice-clone-seconds"
          aria-label="Length, in seconds"
          inputMode="decimal"
          value={value.seconds}
          disabled={disabled}
          onChange={(e) => onChange({ seconds: e.target.value })}
        />
        <span className="small muted">s</span>
      </div>
      <div className="small muted gen-clone-hint">Pick 3 to 15 s of one person talking with no music. About 10 s works best.</div>
      <div className="gen-opt">
        <span className="k">It says</span>
        <input
          className="field input gen-text"
          data-testid="voice-clone-transcript"
          placeholder="Leave empty and Whisper writes it"
          maxLength={1000}
          value={value.transcript}
          disabled={disabled}
          onChange={(e) => onChange({ transcript: e.target.value })}
        />
      </div>
      <div className="gen-opt">
        <span className="k">Language</span>
        <select
          className="field input gen-select"
          data-testid="voice-clone-language"
          aria-label="The clip's language"
          value={spoken}
          disabled={disabled}
          onChange={(e) => onChange({ language: e.target.value })}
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
  );
}

function CloneProgress({ status, online }: { status: string | undefined; online: boolean }) {
  return (
    <div className="import-progress gen-progress" data-testid="voice-clone-progress">
      <LoaderCircle className="spin" />
      <span className="gen-status">{status ?? "Working…"}</span>
      <button className="link-btn" data-testid="voice-clone-cancel" disabled={!online} onClick={() => void actions.cancelClone()}>
        <X />
        Cancel
      </button>
      <div className="bar indeterminate">
        <span />
      </div>
    </div>
  );
}

const NO_CLIP: ClipState = { start: "0", seconds: "10", transcript: "", language: "" };

export function VoiceClone({
  languages,
  onClose,
  onCloned,
}: {
  languages: ReadonlyArray<GeneratorChoice>;
  onClose: () => void;
  onCloned: (voiceId: string) => void;
}) {
  const app = useAppPick("connection", "snapshot", "voices", "voiceError");
  const online = app.connection === "connected";
  const clips = clipsOf(app.snapshot?.project as Project | undefined);
  const job = app.voices?.clone;
  const running = job?.phase === "running";
  const [source, setSource] = useState<Source>("record");
  const [clip, setClip] = useState("");
  const [file, setFile] = useState<string | undefined>();
  const [clipState, setClipState] = useState<ClipState>(NO_CLIP);
  const [script, setScript] = useState(SCRIPT);
  const [language, setLanguage] = useState(DEFAULT_LANGUAGE);
  const [name, setName] = useState(DEFAULT_NAME);
  const [take, setTake] = useState<Take | undefined>();
  const [consent, setConsent] = useState(false);
  const [sending, setSending] = useState(false);
  const [uploadError, setUploadError] = useState<string | undefined>();
  const [startedId, setStartedId] = useState<string | undefined>();

  const pickedClip = clips.some((m) => m.id === clip) ? clip : clips[0]?.id;
  const hasSource = source === "record" ? !!take : source === "file" ? !!file : !!pickedClip;
  const locked = running || sending;
  const ready = online && !locked && consent && name.trim().length > 0 && hasSource;

  useEffect(() => {
    if (!job || job.id !== startedId || job.phase !== "done" || !job.voice) return;
    onCloned(job.voice.id);
  }, [job?.id, job?.phase, startedId]);

  const chooseFile = async () => {
    const [path] = await bridge.chooseMedia();
    if (path) setFile(path);
  };
  const fields = () => ({ ...clipState, name, consent });
  const recordedRequest = async (recorded: Take): Promise<VoiceCloneRequest | undefined> => {
    const uploaded = await actions.uploadVoiceTake(recorded.blob);
    if ("message" in uploaded) return void setUploadError(`The recording couldn't be sent to the server: ${uploaded.message}`);
    return recordingRequest(uploaded.path, recorded, { name, consent, script, language });
  };
  const requestFor = () => {
    if (source === "record") return recordedRequest(take!);
    if (source === "file") return clipRequest({ path: file! }, fields());
    return clipRequest({ media: pickedClip! }, fields());
  };
  const clone = async () => {
    if (!ready) return;
    setUploadError(undefined);
    setSending(true);
    const request = await requestFor();
    const jobId = request && (await actions.cloneVoice(request));
    setSending(false);
    if (jobId) setStartedId(jobId);
  };
  const failed = job?.phase === "failed" && job.id === startedId;
  const error = uploadError ?? app.voiceError ?? (failed ? job?.error : undefined);

  return (
    <div className="gen-clone" data-testid="voice-clone">
      <div className="gen-clone-head">
        <span>Clone a voice</span>
        {!running && (
          <button className="icon-btn" title="Close" data-testid="voice-clone-close" onClick={onClose}>
            <X />
          </button>
        )}
      </div>
      <SourceSwitch value={source} onChange={setSource} disabled={locked} />
      {source === "record" && (
        <VoiceRecord
          disabled={locked}
          script={script}
          onScript={setScript}
          language={language}
          onLanguage={setLanguage}
          languages={languages}
          onTake={setTake}
        />
      )}
      {source === "clip" &&
        (clips.length ? (
          <div className="gen-opt">
            <span className="k">Clip</span>
            <select
              className="field input gen-select"
              data-testid="voice-clone-clip"
              aria-label="Clip"
              value={pickedClip}
              disabled={locked}
              onChange={(e) => setClip(e.target.value)}
            >
              {clips.map((m) => (
                <option key={m.id} value={m.id}>
                  {m.name}
                </option>
              ))}
            </select>
          </div>
        ) : (
          <div className="small muted" data-testid="voice-clone-no-clips">
            This project has no audio or video yet. Record your voice or pick a file instead.
          </div>
        ))}
      {source === "file" && (
        <div className="gen-opt">
          <span className="k">File</span>
          <button className="link-btn gen-clone-file" data-testid="voice-clone-file" disabled={locked} onClick={() => void chooseFile()}>
            <FileAudio />
            {file ? file.split("/").pop() : "Choose a file"}
          </button>
        </div>
      )}
      {source !== "record" && (source === "file" || clips.length > 0) && (
        <ClipFields value={clipState} onChange={(patch) => setClipState((s) => ({ ...s, ...patch }))} languages={languages} disabled={locked} />
      )}
      {hasSource && (
        <div className="gen-clone-finish" data-testid="voice-clone-finish">
          <div className="gen-opt">
            <span className="k">Name</span>
            <input
              className="field input gen-text"
              data-testid="voice-clone-name"
              placeholder={DEFAULT_NAME}
              maxLength={60}
              value={name}
              disabled={locked}
              onChange={(e) => setName(e.target.value)}
            />
          </div>
          <label className="opt-check gen-clone-consent" data-testid="voice-clone-consent">
            <input type="checkbox" checked={consent} disabled={locked} onChange={(e) => setConsent(e.target.checked)} />
            <span>{source === "record" ? OWN_CONSENT : CONSENT}</span>
          </label>
          {!running && (
            <button className="btn gen-clone-run" data-testid="voice-clone-run" disabled={!ready} onClick={() => void clone()}>
              {sending ? "Sending the recording…" : "Clone voice"}
            </button>
          )}
        </div>
      )}
      {running && <CloneProgress status={job.status} online={online} />}
      {error && (
        <div className="inline-error small" data-testid="voice-clone-error">
          {error}
        </div>
      )}
    </div>
  );
}
