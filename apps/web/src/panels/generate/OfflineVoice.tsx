import type { GeneratorChoice, VoiceInfo } from "@uncut/contracts";
import { Check, ChevronDown, Mic, Trash2 } from "lucide-react";
import React, { useEffect, useRef, useState } from "react";

import { actions, useAppPick } from "../../state/store.ts";
import { VoiceClone } from "./VoiceClone.tsx";

export const DEFAULT_VOICE = "en_male_narrator_1";

const shortDate = (iso: string | undefined) => (iso ? new Date(iso).toLocaleDateString(undefined, { month: "short", day: "numeric" }) : "");

const detailOf = (v: VoiceInfo) => [v.seconds !== undefined ? `${v.seconds.toFixed(1)} s sample` : "", shortDate(v.createdAt)].filter(Boolean).join(", ");

function useDismiss(open: boolean, close: () => void) {
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (!root.current?.contains(e.target as Node)) close();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") close();
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);
  return root;
}

function VoiceRow({ voice, selected, onPick }: { voice: VoiceInfo; selected: boolean; onPick: () => void }) {
  return (
    <button
      role="option"
      aria-selected={selected}
      className={`voice-row${selected ? " active" : ""}`}
      data-testid="voice-option"
      data-id={voice.id}
      onClick={onPick}
    >
      <span className="voice-row-check">{selected && <Check />}</span>
      <span className="voice-row-text">
        <span className="voice-row-name">{voice.name}</span>
        {!voice.preset && <span className="voice-row-sub">{detailOf(voice)}</span>}
      </span>
    </button>
  );
}

function OwnVoiceRow({
  voice,
  selected,
  online,
  onPick,
  onRemove,
}: {
  voice: VoiceInfo;
  selected: boolean;
  online: boolean;
  onPick: () => void;
  onRemove: () => void;
}) {
  const [confirming, setConfirming] = useState(false);
  if (confirming)
    return (
      <div className="voice-row confirm" data-testid="voice-remove-confirm" data-id={voice.id}>
        <span className="voice-row-text">
          <span className="voice-row-name">Remove {voice.name}?</span>
          <span className="voice-row-sub">It's deleted from this Mac. Voiceovers already made keep their sound.</span>
        </span>
        <span className="voice-row-actions">
          <button className="btn danger small-btn" data-testid="voice-remove-yes" disabled={!online} onClick={onRemove}>
            Remove
          </button>
          <button className="btn ghost small-btn" data-testid="voice-remove-no" onClick={() => setConfirming(false)}>
            Keep
          </button>
        </span>
      </div>
    );
  return (
    <div className="voice-own">
      <VoiceRow voice={voice} selected={selected} onPick={onPick} />
      <button
        className="icon-btn voice-remove"
        data-testid="voice-remove"
        data-id={voice.id}
        aria-label={`Remove ${voice.name}`}
        title={`Remove ${voice.name}`}
        disabled={!online}
        onClick={() => setConfirming(true)}
      >
        <Trash2 />
      </button>
    </div>
  );
}

function VoicePicker({
  voices,
  selected,
  online,
  onPick,
  onClone,
}: {
  voices: ReadonlyArray<VoiceInfo>;
  selected: string;
  online: boolean;
  onPick: (id: string) => void;
  onClone: () => void;
}) {
  const [open, setOpen] = useState(false);
  const root = useDismiss(open, () => setOpen(false));
  const menu = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (open) menu.current?.scrollIntoView({ block: "nearest" });
  }, [open]);
  const own = voices.filter((v) => !v.preset);
  const presets = voices.filter((v) => v.preset);
  const current = voices.find((v) => v.id === selected);
  const choose = (id: string) => {
    onPick(id);
    setOpen(false);
  };
  const remove = async (voice: VoiceInfo) => {
    const removed = await actions.removeVoice(voice.id);
    if (removed && voice.id === selected) onPick(DEFAULT_VOICE);
  };
  return (
    <div className="voice-picker" ref={root}>
      <button
        className="voice-picker-btn"
        data-testid="voice-picker"
        aria-haspopup="listbox"
        aria-expanded={open}
        data-value={selected}
        onClick={() => setOpen((o) => !o)}
      >
        <span className="voice-picker-name">{current?.name ?? selected}</span>
        {current && !current.preset && <span className="voice-picker-tag">Yours</span>}
        <ChevronDown />
      </button>
      {open && (
        <div className="voice-menu" ref={menu} role="listbox" aria-label="Voice" data-testid="voice-menu">
          <div className="voice-menu-label">Your voices</div>
          {own.map((v) => (
            <OwnVoiceRow key={v.id} voice={v} selected={v.id === selected} online={online} onPick={() => choose(v.id)} onRemove={() => void remove(v)} />
          ))}
          {own.length === 0 && <div className="voice-menu-empty small muted">Voices you clone show up here.</div>}
          <button
            className="voice-row voice-menu-clone"
            data-testid="voice-menu-clone"
            disabled={!online}
            onClick={() => {
              setOpen(false);
              onClone();
            }}
          >
            <span className="voice-row-check">
              <Mic />
            </span>
            <span className="voice-row-name">Clone a voice</span>
          </button>
          <div className="voice-menu-label">Reverb voices</div>
          {presets.map((v) => (
            <VoiceRow key={v.id} voice={v} selected={v.id === selected} onPick={() => choose(v.id)} />
          ))}
        </div>
      )}
    </div>
  );
}

export function OfflineVoice({
  languages,
  selected,
  onPick,
}: {
  languages: ReadonlyArray<GeneratorChoice>;
  selected: string;
  onPick: (voiceId: string) => void;
}) {
  const app = useAppPick("connection", "voices", "voiceError");
  const online = app.connection === "connected";
  const voices = app.voices?.voices ?? [];
  const running = app.voices?.clone?.phase === "running";
  const [cloning, setCloning] = useState(false);
  const [cloned, setCloned] = useState<string | undefined>();
  const fresh = voices.find((v) => v.id === cloned && v.id === selected);
  const finish = (voiceId: string) => {
    onPick(voiceId);
    setCloned(voiceId);
    setCloning(false);
  };
  return (
    <>
      <div className="gen-opt" data-testid="generate-option" data-kind="voice" data-option="voice">
        <span className="k">Voice</span>
        <VoicePicker
          voices={voices}
          selected={selected}
          online={online}
          onPick={onPick}
          onClone={() => {
            setCloned(undefined);
            setCloning(true);
          }}
        />
      </div>
      {!cloning && !running && (
        <div className="gen-voice-foot">
          {fresh ? (
            <span className="gen-clone-done small" data-testid="voice-cloned">
              <Check />
              {fresh.name} is ready and selected
            </span>
          ) : (
            <button className="link-btn" data-testid="voice-clone-open" disabled={!online} onClick={() => setCloning(true)}>
              <Mic />
              Clone a voice
            </button>
          )}
        </div>
      )}
      {!cloning && !running && app.voiceError && (
        <div className="inline-error small" data-testid="voice-error">
          {app.voiceError}
        </div>
      )}
      {(cloning || running) && <VoiceClone languages={languages} onClose={() => setCloning(false)} onCloned={finish} />}
    </>
  );
}
