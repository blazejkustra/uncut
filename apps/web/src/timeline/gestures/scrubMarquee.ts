// The ruler and empty timeline: scrubbing the playhead (D70 beat snap) and the marquee selection (T8).
import type React from "react";
import { getBeats } from "../../audio/beats.ts";
import { SNAP_PX, snapPlayhead } from "../edit.ts";
import { getPlayback, playback } from "../../preview/playback.ts";
import { gapAt } from "@uncut/core/arrange";
import { layoutOf, type ProjectModel } from "../../state/project.ts";
import { DRAG_PX } from "../ItemBox.tsx";
import { type Marquee, selectionIds } from "./dragView.ts";
import type { LaneGeometry } from "./lanes.ts";

export interface ScrubMarqueeCtx {
  readonly project: ProjectModel;
  readonly ppf: number;
  readonly lanesRef: React.RefObject<HTMLDivElement | null>;
  readonly frameAt: LaneGeometry["frameAt"];
  readonly setScrubSnap: React.Dispatch<React.SetStateAction<number | undefined>>;
  readonly setMarquee: React.Dispatch<React.SetStateAction<Marquee | undefined>>;
}

export function makeScrubMarquee(ctx: ScrubMarqueeCtx) {
  const { project, ppf, lanesRef, frameAt, setScrubSnap, setMarquee } = ctx;
  /** Click or drag on the ruler or the playhead: move the playhead there (with snapping on, to a beat within reach, D70). */
  const scrub = (e: React.PointerEvent) => {
    if (e.button !== 0) return;
    e.preventDefault();
    playback.pause();
    const seek = (ev: { clientX: number; metaKey: boolean }) => {
      const frame = frameAt(ev.clientX);
      const snapped = getPlayback().snapping && !ev.metaKey ? snapPlayhead(project, frame, { beats: getBeats().map, ppf }, SNAP_PX / ppf) : { frame };
      setScrubSnap(snapped.snapAt);
      playback.seek(snapped.frame);
    };
    seek(e);
    const move = (ev: PointerEvent) => seek(ev);
    const up = () => {
      setScrubSnap(undefined);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
  };

  /** The frame under the pointer, snapped like the playhead (⌘ or the magnet off: not). */
  const snappedAt = (ev: { clientX: number; metaKey: boolean }) => {
    const frame = frameAt(ev.clientX);
    return getPlayback().snapping && !ev.metaKey ? snapPlayhead(project, frame, { beats: getBeats().map, ppf }, SNAP_PX / ppf) : { frame };
  };

  /**
   * Press on the ruler: a click or drag moves the playhead (scrubs). With ⇧ held, away from the
   * playhead's handle, a drag marks In to Out over the frames it covers instead (drawn as it goes,
   * the preview showing the frame under the pointer).
   */
  const onRulerDown = (e: React.PointerEvent) => {
    if (e.button !== 0) return;
    if (!e.shiftKey || (e.target as Element).closest(".playhead")) return scrub(e);
    markRange(e);
  };

  const markRange = (e: React.PointerEvent) => {
    e.preventDefault();
    playback.pause();
    const end = layoutOf(project).end;
    const clampFrame = (frame: number) => Math.max(0, Math.min(end, Math.round(frame)));
    const anchor = clampFrame(snappedAt(e).frame);
    playback.seek(anchor);
    const x0 = e.clientX;
    let marking = false;
    const move = (ev: PointerEvent) => {
      if (!marking && Math.abs(ev.clientX - x0) < DRAG_PX) return;
      marking = true;
      const snapped = snappedAt(ev);
      const frame = clampFrame(snapped.frame);
      setScrubSnap(snapped.snapAt);
      playback.hover(frame);
      if (frame === anchor) return;
      playback.setMark("in", Math.min(anchor, frame));
      playback.setMark("out", Math.max(anchor, frame));
    };
    const up = () => {
      setScrubSnap(undefined);
      if (marking) playback.hover(undefined);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
  };

  /**
   * Press on empty timeline (T8): a click moves the playhead there and clears the selection (in a
   * gap between items or before the first, D350: selects that gap); a drag draws a marquee and
   * selects every item it touches (with ⇧ or ⌘, added to the selection).
   */
  const onEmptyDown = (e: React.PointerEvent, fromHeads = false) => {
    if (e.button !== 0) return;
    // From the track heads (F12): anywhere but their buttons, fields and sliders; the marquee starts at the lanes' visible left edge.
    if (fromHeads ? (e.target as HTMLElement).closest("button, input, select, textarea, .track-volume") : e.target !== e.currentTarget) return;
    e.preventDefault();
    const lanes = lanesRef.current;
    if (!lanes) return;
    const keep = e.shiftKey || e.metaKey ? selectionIds() : [];
    const r0 = lanes.getBoundingClientRect();
    const headsRight = (e.currentTarget as HTMLElement).getBoundingClientRect().right;
    const start = { x: fromHeads ? Math.max(0, headsRight - r0.left) : e.clientX - r0.left, y: e.clientY - r0.top };
    let active = false;
    if (!keep.length && !fromHeads) {
      playback.pause();
      playback.select(undefined);
      const frame = frameAt(e.clientX);
      const snapped = getPlayback().snapping && !e.metaKey ? snapPlayhead(project, frame, { beats: getBeats().map, ppf }, SNAP_PX / ppf) : { frame };
      playback.seek(snapped.frame);
      selectGapAt(e.currentTarget as HTMLElement, frame);
    }
    const hit = (m: Marquee) => {
      const r = lanes.getBoundingClientRect();
      const box = {
        left: Math.min(m.x0, m.x1) + r.left,
        right: Math.max(m.x0, m.x1) + r.left,
        top: Math.min(m.y0, m.y1) + r.top,
        bottom: Math.max(m.y0, m.y1) + r.top,
      };
      const ids = [...lanes.querySelectorAll<HTMLElement>("[data-testid=timeline-item]")]
        .filter((el) => el.dataset.type !== "captions")
        .filter((el) => {
          const b = el.getBoundingClientRect();
          return b.right > box.left && b.left < box.right && b.bottom > box.top && b.top < box.bottom;
        })
        .map((el) => el.dataset.item!);
      playback.selectMany([...new Set([...keep, ...ids])]);
    };
    const move = (ev: PointerEvent) => {
      const r = lanes.getBoundingClientRect();
      const at = { x: ev.clientX - r.left, y: ev.clientY - r.top };
      if (!active && Math.abs(at.x - start.x) < DRAG_PX && Math.abs(at.y - start.y) < DRAG_PX) return;
      active = true;
      const m = { x0: start.x, y0: start.y, x1: Math.max(0, Math.min(r.width, at.x)), y1: Math.max(0, Math.min(r.height, at.y)) };
      setMarquee(m);
      hit(m);
    };
    const up = () => {
      setMarquee(undefined);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
  };
  /** D350: selects the gap under a press on a lane, if there is one, and returns it. */
  const selectGapAt = (lane: HTMLElement, frame: number) => {
    const track = lane.dataset.track;
    const gap = track === undefined ? undefined : gapAt(project, track, Math.floor(frame));
    if (gap) playback.selectGap({ track: gap.track, next: gap.next });
    return gap;
  };
  return { scrub, onRulerDown, onEmptyDown, selectGapAt };
}
