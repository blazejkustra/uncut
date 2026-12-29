"use client";
import { useEffect, useState, type CSSProperties, type ReactNode } from "react";
import { usePlayback } from "./usePlayback.ts";

const IMAGE_WIDTH = 592;
const IMAGE_HEIGHT = 1076;
const LINE_REACH = 20;
const PAUSE_MS = 420;
const HOLD_MS = 1600;

type Line = { y: number; words: ReadonlyArray<readonly [number, number]>; pauseAfter?: number };

const LINES: ReadonlyArray<Line> = [
  {
    y: 588,
    words: [
      [33, 153],
      [168, 235],
      [251, 329],
      [343, 379],
      [392, 423],
      [437, 499],
    ],
  },
  {
    y: 636,
    words: [
      [33, 122],
      [136, 176],
      [192, 270],
      [283, 334],
      [348, 388],
      [403, 480],
    ],
  },
  {
    y: 684,
    words: [
      [33, 126],
      [204, 252],
      [267, 313],
      [327, 385],
      [398, 467],
      [481, 554],
    ],
    pauseAfter: 0,
  },
  {
    y: 732,
    words: [
      [34, 66],
      [82, 189],
      [203, 231],
      [244, 284],
      [299, 361],
      [375, 434],
      [451, 482],
    ],
  },
  {
    y: 780,
    words: [
      [33, 141],
      [155, 226],
      [241, 293],
      [370, 424],
      [437, 522],
    ],
    pauseAfter: 2,
  },
  {
    y: 828,
    words: [
      [32, 72],
      [88, 134],
      [150, 240],
      [256, 299],
      [316, 334],
      [348, 386],
    ],
  },
  {
    y: 876,
    words: [
      [33, 142],
      [219, 283],
      [296, 336],
      [351, 436],
      [452, 494],
      [510, 539],
    ],
    pauseAfter: 0,
  },
  {
    y: 924,
    words: [
      [34, 52],
      [68, 120],
      [135, 222],
      [237, 293],
      [306, 346],
      [361, 447],
    ],
    pauseAfter: 5,
  },
  {
    y: 972,
    words: [
      [33, 82],
      [97, 126],
      [140, 180],
      [196, 259],
      [273, 332],
      [346, 386],
      [401, 486],
    ],
  },
  {
    y: 1020,
    words: [
      [33, 108],
      [121, 194],
      [210, 285],
      [298, 338],
      [353, 415],
      [429, 516],
    ],
  },
];

type Word = { x0: number; x1: number; y: number; wait: number };

function spokenMs(x0: number, x1: number): number {
  return 130 + (x1 - x0) * 2.2;
}

const WORDS: ReadonlyArray<Word> = LINES.flatMap((line) =>
  line.words.map(([x0, x1], i) => ({
    x0,
    x1,
    y: line.y,
    wait: spokenMs(x0, x1) + (i === line.pauseAfter ? PAUSE_MS : 0),
  })),
);

const WAITS: ReadonlyArray<number> = [...WORDS.map((w) => w.wait), HOLD_MS];

function wordBox(word: Word): CSSProperties {
  const pad = 6;
  return {
    left: `${((word.x0 - pad) / IMAGE_WIDTH) * 100}%`,
    width: `${((word.x1 - word.x0 + 2 * pad) / IMAGE_WIDTH) * 100}%`,
    top: `${((word.y - LINE_REACH) / IMAGE_HEIGHT) * 100}%`,
    height: `${((2 * LINE_REACH) / IMAGE_HEIGHT) * 100}%`,
  };
}

export default function TranscriptWords({ children }: { children: ReactNode }) {
  const { root, step } = usePlayback(WAITS);
  const [marksReady, setMarksReady] = useState(false);
  useEffect(() => setMarksReady(true), []);
  return (
    <div ref={root} className="tx-stage">
      {children}
      {marksReady && WORDS.map((word, i) => <span key={i} className="tx-mark" aria-hidden="true" data-on={i === step} style={wordBox(word)} />)}
    </div>
  );
}
