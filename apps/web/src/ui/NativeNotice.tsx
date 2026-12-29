import { useEffect, useRef } from "react";

import { answerNativeNotice, startNativeApp, useNativeApp } from "../state/nativeApp.ts";
import picture from "./native-uncut.webp";
import "./nativeNotice.css";

/** Measured in both apps on one Mac (M6, macOS 27) with the same project. */
const GAINS = [
  { what: "Memory with a project open", now: "80 MB", before: "1 GB" },
  { what: "CPU while playing", now: "25%", before: "65%" },
  { what: "Size on disk", now: "130 MB", before: "310 MB" },
];

const keep = () => answerNativeNotice("keep");

export function NativeNotice() {
  useEffect(startNativeApp, []);
  const { asks, reopened, runsHere, macos } = useNativeApp();
  return asks || reopened ? <Sheet runsHere={runsHere} macos={macos} /> : null;
}

function Sheet({ runsHere, macos }: { runsHere: boolean; macos: string }) {
  const sheet = useRef<HTMLDivElement>(null);
  useEffect(() => {
    sheet.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopImmediatePropagation();
      keep();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);
  return (
    <div className="modal-layer" data-testid="native-notice">
      <div className="modal native-notice" role="dialog" aria-modal="true" aria-labelledby="native-notice-title" tabIndex={-1} ref={sheet}>
        <img src={picture} alt="The new Uncut with a project open" />
        <div className="native-notice-text">
          <h2 id="native-notice-title">The new Uncut is here</h2>
          <p>Rebuilt as a native Mac app: lighter, faster, and where all new work goes. This version keeps working as it is.</p>
          <table>
            <thead>
              <tr>
                <td>Same project, same Mac</td>
                <th scope="col">New Uncut</th>
                <th scope="col">This one</th>
              </tr>
            </thead>
            <tbody>
              {GAINS.map((gain) => (
                <tr key={gain.what}>
                  <th scope="row">{gain.what}</th>
                  <td>{gain.now}</td>
                  <td>{gain.before}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {runsHere ? (
            <>
              <p className="muted">
                Your projects open in both, but one you make or edit in the new Uncut may not open here. API keys have to be typed in once more.
              </p>
              <p className="muted">
                Both apps are named Uncut, so the new one replaces this one in Applications. To keep both, quit this one and rename it first.
              </p>
            </>
          ) : (
            <p data-testid="native-notice-macos">The new Uncut needs macOS 14 or later. This Mac has macOS {macos}.</p>
          )}
        </div>
        <div className="native-notice-buttons">
          <button className="btn" data-testid="native-notice-keep" onClick={keep}>
            Keep using this one
          </button>
          {runsHere && (
            <button className="btn primary" data-testid="native-notice-get" onClick={() => answerNativeNotice("get")}>
              Get the new Uncut
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
