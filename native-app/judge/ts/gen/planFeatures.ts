/** Functions of the planners by the row of FEATURES.tsv they belong to. */
const FUNCTIONS_OF: Readonly<Record<string, ReadonlyArray<string>>> = {
  "timeline.move": ["move", "moveToNewTrack", "layer"],
  "timeline.group-drag": ["moveGroup", "selection"],
  "timeline.trim": ["trim", "trimGroup"],
  "timeline.tools": ["slipDrag", "roll", "blade"],
  "timeline.slip-view": ["slip"],
  "timeline.split": ["split", "splitAll"],
  "timeline.delete": ["delete", "deleteClosingUp"],
  "timeline.close-gap": ["closeGap", "gaps"],
  "timeline.snap": ["snapping", "editPoints"],
  "timeline.cuts": ["setTransition", "stretchTransition", "cuts"],
  "timeline.clipboard": ["copy", "paste", "duplicate"],
  "timeline.volume-line": ["volume", "fade", "addVolumeKey", "moveVolumeKey", "removeVolumeKey", "volumeLine"],
  "timeline.track-head": ["trackVolume", "switchTrack", "renameTrack"],
  "timeline.tracks": ["addTrack", "deleteTrack", "names"],
  "timeline.select": ["renameItem", "renameMedia", "switchItem"],
  "timeline.keys": ["toggleKey", "keyEase", "keys"],
  "timeline.drop": ["dropMedia", "addLibrarySound", "addText"],
  "timeline.marks": ["views"],
  "engine.nesting": ["nest", "unnest"],
  "engine.hold": ["loop", "hold"],
  "engine.pairs": ["placeMedia"],
  "engine.retime-graphics": ["retimeGraphics"],
  "arrange.add-playhead": ["addMedia", "addAtPlayhead"],
  "arrange.detach": ["detachAudio"],
  "arrange.sync": ["link", "unlink", "moveIntoSync", "links"],
  "arrange.group": ["group"],
  "arrange.replace": ["replaceRange", "replaceMarks", "replaceMedia"],
  "arrange.speed": ["speedOfAll"],
  "arrange.fit-music": ["fitToVideo"],
  "arrange.remove-media": ["removeMedia", "mediaUse"],
  "arrange.background": ["addBackground", "canGoBehind"],
  "elements.panel": ["addComponent"],
  "elements.device": ["setDevice", "setScreen", "alignScreen"],
  "agentop.put_on_main": ["putOnMain"],
  "agentop.place_item": ["expand", "fixes", "difference"],
  "agentop.set_speed": ["shapes"],
};

export const FEATURE_OF_PLAN: Readonly<Record<string, string>> = {
  ...Object.fromEntries(Object.entries(FUNCTIONS_OF).flatMap(([row, names]) => names.map((name) => [`plan.${name}`, row]))),
  "speed.set": "arrange.speed",
  "speed.ramp": "arrange.ramp-ui",
  "speed.reverse": "engine.reverse",
  "speed.maths": "engine.ramps",
  "speed.presets": "arrange.ramp-ui",
  "speed.limits": "engine.ramps",
};

/** The agent's ops in the input of plan.expand, and the ops of a plan. */
export function planCovers(input: { readonly ops?: ReadonlyArray<unknown> }): Array<string> {
  const names = (input.ops ?? []).map((op) => (op as { op?: unknown } | null)?.op);
  return [...new Set(names.filter((name) => typeof name === "string" && AGENT_OPS.has(name)).map((name) => `agentop.${name}`))].sort();
}

const AGENT_OPS = new Set(["insert_text", "place_item", "put_on_main", "detach_audio", "set_speed", "replace_range"]);
