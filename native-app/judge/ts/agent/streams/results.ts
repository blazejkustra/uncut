import { DatabaseSync } from "node:sqlite";

type Json = Record<string, any>;

/** The graphics of the two apps are written in other languages, so their tools answer in other words. */
const GRAPHIC_TOOLS = ["graphic_write", "graphic_elements", "graphic_element_edit"];

/** How long an export took and how large its file is are another value on every run. */
const plainExport = (text: string) => text.replace(/"tookSeconds":[\d.]+/, '"tookSeconds":0').replace(/"size":"[\d.]+ MB"/, '"size":"<size>"');

/** What a tool answered, with the size of each picture in place of its bytes. */
export function resultOf(line: Json): Json {
  const { tool, result } = line;
  if (!result?.content) return line;
  if (GRAPHIC_TOOLS.includes(tool)) return { tool, isError: Boolean(result.isError) };
  const content = result.content.map((part: Json) => {
    if (part.type === "image") return { ...part, data: sizeOfPicture(Buffer.from(part.data, "base64")) };
    if (tool === "export_video") return { ...part, text: plainExport(part.text) };
    return tool === "measure" ? { ...part, text: undefined, measured: valueOf(part.text) } : part;
  });
  return { tool, result: { ...result, content } };
}

function valueOf(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    return text;
  }
}

function sizeOfPicture(bytes: Buffer): string {
  if (bytes.readUInt32BE(0) === 0x89504e47) return `${bytes.readUInt32BE(16)}x${bytes.readUInt32BE(20)}`;
  let at = 2;
  while (at < bytes.length) {
    const marker = bytes[at + 1]!;
    if (marker >= 0xc0 && marker <= 0xc3) return `${bytes.readUInt16BE(at + 7)}x${bytes.readUInt16BE(at + 5)}`;
    at += 2 + bytes.readUInt16BE(at + 2);
  }
  return "not a picture";
}

const REVISIONS = "SELECT revision, kind, author, turn_id, summary, label, lines, parent, boundary, undo_turn, depth, ops FROM revisions ORDER BY revision";
const IN_JSON = ["lines", "ops"];

/** The edits as the project's history keeps them. */
export function revisionsOf(file: string): Array<Json> {
  const db = new DatabaseSync(file, { readOnly: true });
  try {
    return db
      .prepare(REVISIONS)
      .all()
      .map((row) => Object.fromEntries(Object.entries(row).map(([name, value]) => [name, IN_JSON.includes(name) && value ? valueOf(String(value)) : value])));
  } finally {
    db.close();
  }
}
