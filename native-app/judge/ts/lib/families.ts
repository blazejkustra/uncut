export const FAMILIES = [
  "edit",
  "apply",
  "validate",
  "timeline",
  "audio",
  "checks",
  "plan",
  "speed",
  "transcript",
  "captions",
  "library",
  "keymap",
  "interchange",
] as const;
export type Family = (typeof FAMILIES)[number];
