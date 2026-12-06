import type { GeneratorChoice } from "@uncut/contracts";
import { CircleDot, Pause, Play, RotateCcw, Shuffle, Square } from "lucide-react";
import React, { useEffect, useRef, useState, useSyncExternalStore } from "react";

import { clock, loadInputs, refreshAccess, useRecorder } from "../../capture/recorder.ts";
import { micConstraints } from "../../capture/recorder/devices.ts";
import { errorText } from "../../capture/recorder/state.ts";
import { Access, LevelMeter, MicSelect, useMonitor } from "../thisMac/controls.tsx";
import { checkScript, concreteMics, MAX_SECONDS, MIN_SECONDS, nextScript, resolveMic, VoiceTakeRecorder, type Take } from "./voiceTake.ts";

const MIME_TYPES = ["audio/webm;codecs=opus", "audio/webm"];
const MIC_KEY = "uncut.voiceClone.mic";

const recordFrom = (stream: MediaStream) => {
  const mimeType = MIME_TYPES.find((m) => MediaRecorder.isTypeSupported(m));
  return new MediaRecorder(stream, { ...(mimeType ? { mimeType } : {}), audioBitsPerSecond: 192_000 });
};

function readSavedMic() {
  try {
    return localStorage.getItem(MIC_KEY) ?? undefined;
  } catch {
    return undefined;
  }
}

function writeSavedMic(id: string) {
  try {
    localStorage.setItem(MIC_KEY, id);
  } catch {}
}

let sessionMic: string | undefined;

function useReloadOnDeviceChange() {
  useEffect(() => {
    const devices = navigator.mediaDevices;
    const reload = () => void loadInputs();
    devices.addEventListener("devicechange", reload);
    return () => devices.removeEventListener("devicechange", reload);
  }, []);
}

function useStickyMic() {
  const mics = useRecorder((s) => s.mics);
  const [saved, setSaved] = useState(readSavedMic);
  const mic = resolveMic(mics, saved ?? sessionMic);
  useEffect(() => {
    if (!saved && !sessionMic && mic) sessionMic = mic;
  }, [saved, mic]);
  useReloadOnDeviceChange();
  const pick = (id: string) => {
    writeSavedMic(id);
    setSaved(id);
  };
  return { mic, pick };
}

function useVoiceTake(mic: string) {
  const micRef = useRef(mic);
  micRef.current = mic;
  const [recorder] = useState(
    () =>
      new VoiceTakeRecorder({
        open: () => navigator.mediaDevices.getUserMedia({ audio: micConstraints(micRef.current || undefined) }),
        record: recordFrom,
        describe: errorText,
      }),
  );
  const state = useSyncExternalStore(recorder.subscribe, () => recorder.state);
  useEffect(() => () => recorder.dispose(), [recorder]);
  return { recorder, state };
}

function useSecondsSince(startedAt: number | undefined) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    if (startedAt === undefined) return;
    const timer = setInterval(() => setNow(Date.now()), 100);
    return () => clearInterval(timer);
  }, [startedAt]);
  return startedAt === undefined ? 0 : Math.max(0, now - startedAt) / 1000;
}

function useObjectUrl(blob: Blob | undefined) {
  const [url, setUrl] = useState<string | undefined>();
  useEffect(() => {
    if (!blob) return setUrl(undefined);
    const next = URL.createObjectURL(blob);
    setUrl(next);
    return () => URL.revokeObjectURL(next);
  }, [blob]);
  return url;
}

const share = (seconds: number) => `${Math.min(100, (seconds / MAX_SECONDS) * 100)}%`;

function RecordingBar({ seconds, onStop }: { seconds: number; onStop: () => void }) {
  return (
    <div className="gen-record-live" data-testid="voice-record-live">
      <div className="gen-record-row">
        <span className="capture-timer" data-testid="voice-record-timer">
          <CircleDot />
          {clock(seconds)} / {clock(MAX_SECONDS)}
        </span>
        <button className="record-ctl stop" data-testid="voice-record-stop" onClick={onStop}>
          <Square />
          Stop
        </button>
      </div>
      <div className="gen-record-progress" data-enough={seconds >= MIN_SECONDS}>
        <span className="gen-record-progress-fill" style={{ width: share(seconds) }} />
        <span className="gen-record-progress-min" style={{ left: share(MIN_SECONDS) }} />
      </div>
      <div className="small muted">{seconds < MIN_SECONDS ? `Keep reading, at least ${MIN_SECONDS} s` : "Press Stop when you finish the text"}</div>
    </div>
  );
}

function TakePlayer({ take }: { take: Take }) {
  const url = useObjectUrl(take.blob);
  const audio = useRef<HTMLAudioElement>(null);
  const [playing, setPlaying] = useState(false);
  const [at, setAt] = useState(0);
  const toggle = () => {
    const el = audio.current;
    if (!el) return;
    if (el.paused) void el.play();
    else el.pause();
  };
  return (
    <div className="gen-player" data-testid="voice-record-take">
      <button
        className="gen-player-btn"
        data-testid="voice-record-play"
        aria-label={playing ? "Pause" : "Play the recording"}
        disabled={!url}
        onClick={toggle}
      >
        {playing ? <Pause /> : <Play />}
      </button>
      <div className="gen-player-track">
        <span className="gen-player-fill" style={{ width: `${Math.min(100, (at / take.seconds) * 100)}%` }} />
      </div>
      <span className="gen-player-time small" data-testid="voice-record-length">
        {clock(at)} / {take.seconds.toFixed(1)} s
      </span>
      <audio
        ref={audio}
        data-testid="voice-record-playback"
        src={url}
        preload="auto"
        onPlay={() => setPlaying(true)}
        onPause={() => setPlaying(false)}
        onEnded={() => {
          setPlaying(false);
          setAt(0);
        }}
        onTimeUpdate={(e) => setAt(Math.min(take.seconds, e.currentTarget.currentTime))}
      />
    </div>
  );
}

function ScriptField({
  script,
  onScript,
  language,
  onLanguage,
  languages,
  disabled,
}: {
  script: string;
  onScript: (text: string) => void;
  language: string;
  onLanguage: (language: string) => void;
  languages: ReadonlyArray<GeneratorChoice>;
  disabled: boolean;
}) {
  const check = checkScript(script);
  return (
    <div className="gen-script">
      <div className="gen-script-head">
        <span>Read this aloud</span>
        <button className="link-btn" data-testid="voice-record-next-script" disabled={disabled} onClick={() => onScript(nextScript(script))}>
          <Shuffle />
          Another text
        </button>
      </div>
      <textarea
        className="gen-script-text"
        data-testid="voice-record-script"
        aria-label="Text to read aloud"
        rows={3}
        maxLength={600}
        value={script}
        disabled={disabled}
        onChange={(e) => onScript(e.target.value)}
      />
      <div className="gen-script-foot">
        <span className={`small ${check.ok ? "muted" : "gen-warn"}`} data-testid="voice-record-estimate">
          {check.ok ? `About ${Math.max(1, Math.round(check.seconds))} s to read` : check.why}
        </span>
        <select
          className="field input gen-select gen-script-lang"
          data-testid="voice-record-language"
          aria-label="Language of the text"
          value={language}
          disabled={disabled}
          onChange={(e) => onLanguage(e.target.value)}
        >
          {languages.map((l) => (
            <option key={String(l.value)} value={String(l.value)}>
              {l.label}
            </option>
          ))}
        </select>
      </div>
    </div>
  );
}

export function VoiceRecord({
  disabled,
  script,
  onScript,
  language,
  onLanguage,
  languages,
  onTake,
}: {
  disabled: boolean;
  script: string;
  onScript: (text: string) => void;
  language: string;
  onLanguage: (language: string) => void;
  languages: ReadonlyArray<GeneratorChoice>;
  onTake: (take: Take | undefined) => void;
}) {
  const access = useRecorder((s) => s.access?.microphone);
  const { mic, pick } = useStickyMic();
  const { recorder, state } = useVoiceTake(mic);
  const take = state.phase === "done" ? state.take : undefined;
  const seconds = useSecondsSince(state.phase === "recording" ? state.startedAt : undefined);
  const busy = state.phase === "opening" || state.phase === "recording";
  const scriptOk = checkScript(script).ok;

  useEffect(() => {
    void refreshAccess().then(loadInputs);
  }, []);
  useMonitor((access === "granted" || access === "unknown") && !take, mic);
  useEffect(() => onTake(take && !take.capped ? take : undefined), [take]);

  const editScript = (text: string) => {
    onScript(text);
    if (take) recorder.reset();
  };

  return (
    <div className="gen-record" data-testid="voice-record" data-phase={state.phase}>
      <ScriptField
        script={script}
        onScript={editScript}
        language={language}
        onLanguage={onLanguage}
        languages={languages}
        disabled={disabled || busy}
      />
      <Access kind="microphone">
        {!take && (
          <div className="gen-mic">
            <MicSelect value={mic} onChange={pick} testId="voice-record-mic" disabled={disabled || busy} only={concreteMics} />
            <LevelMeter testId="voice-record-level" />
          </div>
        )}
        {state.phase === "recording" ? (
          <RecordingBar seconds={seconds} onStop={() => recorder.stop()} />
        ) : take ? (
          <>
            <TakePlayer take={take} />
            {take.capped && (
              <div className="small gen-warn" data-testid="voice-record-capped">
                Recording stops at {MAX_SECONDS} s, so the end of the text may be missing. Shorten the text or read a little faster, then record
                again.
              </div>
            )}
            <button className="link-btn gen-record-again" data-testid="voice-record-again" disabled={disabled || !scriptOk} onClick={() => void recorder.start()}>
              <RotateCcw />
              Record again
            </button>
          </>
        ) : (
          <div className="gen-record-start">
            <button className="record-button" data-testid="voice-record-start" disabled={disabled || busy || !scriptOk} onClick={() => void recorder.start()}>
              <span className="record-dot" />
              <span className="record-label">{state.phase === "opening" ? "Starting…" : "Record"}</span>
            </button>
            <span className="small muted" data-testid="voice-record-limit">
              {MIN_SECONDS} to {MAX_SECONDS} seconds. Reverb copies a voice best from a short, clean sample, so recording stops at {MAX_SECONDS} s.
            </span>
          </div>
        )}
        {state.phase === "failed" && (
          <div className="inline-error small" data-testid="voice-record-error">
            {state.message}
          </div>
        )}
      </Access>
    </div>
  );
}
