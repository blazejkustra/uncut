import { CircleDot, RotateCcw, Square } from "lucide-react";
import React, { useEffect, useRef, useState, useSyncExternalStore } from "react";

import { clock, loadInputs, refreshAccess, useRecorder } from "../../capture/recorder.ts";
import { micConstraints } from "../../capture/recorder/devices.ts";
import { errorText } from "../../capture/recorder/state.ts";
import { Access, LevelMeter, MicSelect, useMonitor } from "../thisMac/controls.tsx";
import { MAX_SECONDS, SCRIPT, VoiceTakeRecorder, type Take } from "./voiceTake.ts";

const MIME_TYPES = ["audio/webm;codecs=opus", "audio/webm"];

const recordFrom = (stream: MediaStream) => {
  const mimeType = MIME_TYPES.find((m) => MediaRecorder.isTypeSupported(m));
  return new MediaRecorder(stream, { ...(mimeType ? { mimeType } : {}), audioBitsPerSecond: 192_000 });
};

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
    const timer = setInterval(() => setNow(Date.now()), 250);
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

export function VoiceRecord({ disabled, onTake }: { disabled: boolean; onTake: (take: Take | undefined) => void }) {
  const mics = useRecorder((s) => s.mics);
  const access = useRecorder((s) => s.access?.microphone);
  const [picked, setPicked] = useState("");
  const mic = picked && mics.some((m) => m.id === picked) ? picked : (mics[0]?.id ?? "");
  const { recorder, state } = useVoiceTake(mic);
  const take = state.phase === "done" ? state.take : undefined;
  const url = useObjectUrl(take?.blob);
  const seconds = useSecondsSince(state.phase === "recording" ? state.startedAt : undefined);
  const busy = state.phase === "opening" || state.phase === "recording";

  useEffect(() => {
    void refreshAccess().then(loadInputs);
  }, []);
  useMonitor(access === "granted" || access === "unknown", mic);
  useEffect(() => onTake(take), [take]);

  return (
    <Access kind="microphone">
      <div className="gen-record" data-testid="voice-record" data-phase={state.phase}>
        <div className="small muted">Press Record and read this aloud:</div>
        <p className="gen-record-script" data-testid="voice-record-script">
          {SCRIPT}
        </p>
        <MicSelect value={mic} onChange={setPicked} testId="voice-record-mic" disabled={disabled || busy} />
        <LevelMeter compact testId="voice-record-level" />
        {state.phase === "recording" ? (
          <div className="gen-record-row">
            <span className="capture-timer" data-testid="voice-record-timer">
              <CircleDot />
              {clock(seconds)} / {clock(MAX_SECONDS)}
            </span>
            <button className="record-ctl stop" data-testid="voice-record-stop" onClick={() => recorder.stop()}>
              <Square />
              Stop
            </button>
          </div>
        ) : take ? (
          <div className="gen-record-take">
            <audio className="gen-record-playback" data-testid="voice-record-playback" controls src={url} />
            <div className="gen-record-row">
              <span className="small muted" data-testid="voice-record-length">
                {take.seconds.toFixed(1)} s recorded
              </span>
              <button className="link-btn" data-testid="voice-record-again" disabled={disabled} onClick={() => void recorder.start()}>
                <RotateCcw />
                Record again
              </button>
            </div>
          </div>
        ) : (
          <button className="record-button" data-testid="voice-record-start" disabled={disabled || busy} onClick={() => void recorder.start()}>
            <span className="record-dot" />
            <span className="record-label">{state.phase === "opening" ? "Starting…" : "Record"}</span>
          </button>
        )}
        {state.phase === "failed" && (
          <div className="inline-error small" data-testid="voice-record-error">
            {state.message}
          </div>
        )}
      </div>
    </Access>
  );
}
