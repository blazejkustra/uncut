/* uncutUI (Uncut, MIT): Uncut's own editor UI for a film about Uncut itself: the real app's markup
   and CSS, generated from its React components (scripts/ui-parts.ts), as live DOM (crisp at any
   size). Load it with the marker uncut:lib/ui.js (a script tag with that src). Dark, as the app.
   READABLE: every word the viewer must read stands at least 3 % of the frame's height (its letters; a font
   of 4.2 %). Two calls get there: a piece at its default type (4.8 % of the height; a smaller type is
   smaller words, and type sizes the piece's FIRST line: a thread's 12 px step rows come out 12/13 of its
   message, so give steps their own "turn.steps" key), or uncutUI.frameText(el, world, { width, height })
   as the camera key on the stage. render_frames lists every word under 3 % in each frame it draws.
   Build the film from PIECES: one element of the UI on its own (the composer, a step row, a lane of
   clips, the filter slider, the preview, Export, Saved), set LARGE on a calm canvas (60 to 90 % of
   the width, its text 4.5 % of the frame's height or more), each one morphing into the next. A whole
   panel only briefly, and only when its words read on a phone; never a camera panning over a
   desktop-sized window: that reads as a screen recording. Or the whole program as the STAGE: the
   editor mounted live (its panels follow props every frame), blurred behind a big hero piece, then
   in focus while a camera (uncutMotion.camera) pushes into the region where the work happens.
     uncutUI.sequence(host, t, keys, { dur: 0.9 })    // ONE shell carried through keys (call it every frame):
       keys: [{ at, piece: "composer", props }, { at: 2, piece: "message", props, carry: [["input", "text"]] }, ...]
       piece: "part.slot" (or "part"); props: the part's props below; index: the nth match. Big by default:
       centred in the host, 86 % of its width, its words type px tall (default 4.8 % of the host's height:
       the layout narrows so they wrap and set large). x, y: its centre; width: host px; type: words' height
       (0: the app's); size: its own layout size in app px instead; height: a taller or wider shell; pad,
       radius, background, color (restyles); theme: "light" (white surfaces, dark words) or the app's dark;
       press: the shell's scale (uncutMotion.click's .button); fit: "contain" | "cover" (default cover for
       preview.frame); shadow: false; dur: its morph; from: "down" (default), "up", "left", "right", "none".
       From each key's at the shell's centre, size, radius and colour travel to it in dur s (a calm glide:
       eases off, slows down longer than it sped up, no overshoot) while the new content pushes in from its
       side out of a blur and the old leaves by the other, both at one uniform scale (never two legible
       pictures at once); carry: selectors (or [old's, new's]) that travel instead, the prompt shrinking
       into its message. A leaving preview frame stays put, cropped by the shell. The same piece twice (one more step) grows without a swap. Pure in t.
       A swapped-in piece reads from about at + 0.6 dur and is at rest at at + dur: start the key at least its dur before
       the moment it shows (a frame mid-swap is blurred and dim by design; render_frames names a word softened by a swap).
       typing: { at, dur, from }: props.text typed in (from characters at at, all of it by at + dur), the shell
       growing a line at a time over 0.22 s at each wrap, its toolbar riding the bottom edge: pass the WHOLE text
       (also in a fly's from key), never a slice you cut per frame, which makes the card jump a line per wrap.
       Returns { x, y, w, h, r, p, key, el, type } (el: the shown piece's element, for find and rectIn).
     uncutUI.piece(host, "export.high", { props, width, x, y, ... })  // one piece alone (sequence's key at rest)
     uncutUI.mount(host, "editor", { width: 1440, height: 1000, blur, dim, ...props })  // the program as a live stage:
       call it every frame; each panel is rebuilt only when its props change (clips moving, steps growing,
       the playhead, an export's progress). blur (px on screen at its scale) and dim (0..1): the program
       behind a hero. width, height: the window it lays out in (the real responsive layout). time: t, so a
       running step's spinner turns (pass it every frame).
     uncutUI.fly(fx, t, { at, dur: 0.9, from, to, arc, leave, fit, id })  // one element travelling into its place,
       call it every frame for every flight: from a piece key (the big hero composer, shown at rest before at,
       its Send pressed), an element (a media tile, the prompt's text) or a rect, to an element in the stage
       (the editor's composer, a timeline clip, the preview's frame); rect, radius and colour travel on an arc
       (host px, negative: up) while the start's look hands over to the landing element's own; the landing
       element is hidden until it lands, then the real one shows. leave: the from element goes at at (the
       prompt leaving the composer); fit: "cover" (default) | "contain" (text into a bubble); id: one per
       flight in the air. fx: a layer above the stage's camera (rects are measured on screen, so a moving
       camera is fine), best once the camera has settled; several flights go one after another, each
       leaving as the last lands. Returns { x, y, w, h, p, el } (el: the hero piece's element while it is up).
     uncutUI.rectIn(el, host)                         // { x, y, w, h }: an element's rect in host px (aim a click at Send)
     uncutUI.frameText(el, host, { width, height, text: 0.048, safe: 72 })  // a camera key { x, y, zoom } on el's
       words (host: the world div the camera moves) zoomed until their font is text of the frame's height (a piece's
       4.8 %), kept whole inside the safe inset; returns text (the share they get) and fits (false: too wide to set
       that large: framing the agent panel's whole width leaves its 12 px steps about 2 % tall; set them as a piece)
     uncutUI.mount(host, name, props)                 // a whole part (returns its root): rarely, briefly
     uncutUI.parts()                                  // editor, topbar, agent, message, turn, review, timeline, preview,
                                                      // composer, storyboard, export, exportProgress, inspector, effects, menu
     uncutUI.slots(name), uncutUI.size(name)          // its slots (what a piece can be); its box in the app, CSS px
     uncutUI.find(root, slot), uncutUI.findAll(root, slot)  // a slot's element (or any CSS selector's) in a part or piece
   Pieces (part.slot): composer, composer.box, composer.send; message; turn.steps, turn.step, turn.edit,
     turn.review; storyboard.beat, storyboard.approve; review.score; timeline.main, timeline.lane, timeline.clip,
     timeline.playhead; preview.frame, preview.play; inspector.amount (a filter's slider), inspector.effect,
     inspector.filter; effects.warm (any look: natural, cool, vintage, film, bw, vivid), effects.tile, effects.filters;
     export.draft, export.standard, export.high, export.export; exportProgress.job (status and bar), exportProgress.progress, exportProgress.bar;
     topbar.export, topbar.saved, topbar.title; menu (the whole menu), menu.addToChat, menu.item.
   Props (every part): text { slot: "..." }; press { slot: scale }; highlight, hide (keeps its room), remove (slot
   or [slots]); background (mount: "none" or a colour behind a part that isn't opaque). Each part's own:
       composer: text (typed so far; empty disables Send), caret, placeholder, context ("Playhead 00:00:12:00"),
         chips: ["DJI 0063"] (each "@DJI 0063" in text drawn as the app's chip: right-click a clip, Add to chat, and
         the composer holds "@<its name> " with the caret after it; a typing key's from past the chip types after it)
       message: text (the user's prompt bubble), chips (as the composer's: the sent prompt keeps its chip)
       turn: steps: ["Read the brand kit", ...], done (rows done, the rest running), edit (the edit row's label),
         reply (the agent's answer), review (true, or the review's props: its card in the turn), status
       storyboard: summary, beats: [{ start, end, title, lines: ["..."] }], count (the first n)
       review: scores { hook, readability, motion, variety, sound, brand } (0 to 10), progress 0..1, status, title
       timeline: clips: [{ track: "Main" | "Text" | "Graphics" | "Audio" | "Sound effects" | index, start, duration
         (s), name, image, media (its media id), in (s into the media), selected, color }]: the whole timeline
         (it starts empty); playhead (s)
       preview: frame (your canvas or img: it fills the frame; false: empty), time (s: the timecode), duration
         (s: the length after it; an editor's is its clips' end), canvas ("1080×1350, 60 fps"). Without a frame,
         the editor's preview shows the clip under the playhead (timeline.playhead, else preview.time): its
         media's frame at in + (playhead - start) through uncut.frame, else its image; a gap is black
       inspector: title (the clip's name), filter (the look's name on its slider), amount (0 to 100),
         filter: false, effects: false (those sections out)
       effects: active (the look picked: "warm"; none: ""), target ("On DJI 0063")
       export: quality ("draft" | "standard" | "high"), file ("Launch film.mp4"), motionBlur, duration (s: the range)
       exportProgress: progress 0..1 ("Rendering... 42%"), eta (s left)
       topbar: exportLabel ("Exporting 42%"), title (the project's name)
       menu: a timeline clip's right-click menu as the app builds it for a video clip on Main (Add to chat ⌘L,
         Split S, Copy, Paste, Duplicate, Delete, Ripple delete, Speed, Rename, Replace media, Show in Media,
         Reveal in Finder, Lock), "Add to chat" highlighted under the pointer; active: the row under the pointer
         (an entry id: "add-to-chat", "split", "copy", ...; "": none). Its top-left corner goes at the pointer.
       agent (the side panel), editor (the window, 1920 x 900): the parts inside by name ({ composer: { text } });
         editor: media: [{ name, meta, image, duration }] (the library's tiles), side: "inspector" (that tab, its
         props: inspector), library: "effects" (that panel, props: effects), export or exportProgress (that dialog
         over the window); a running step (turn: done) shows the app's spinner
   An image is a data: or blob: URL: await uncut.url(id, seconds) once before the first frame (an uncut:media/
   marker only resolves in the graphic's own HTML). No run fact of the fixture shows unless you pass it: no prompt
   in a message, no clips, media tiles, steps, reply, edit count or review card in a turn (review: true
   is a blank card), no export progress; the review says "Reviewing" with empty bars, no round, model,
   time or time left; the project's title, length and canvas, a tile's length badge, the clip named in the
   Inspector and Effects, its timings and the export's file name start blank too (topbar title, preview
   duration and canvas, media duration, inspector title, effects target, export duration and file). Run facts are real or absent: pass a result,
   round, score or timing only from this run's real results (review_submit, beat_grid), never invented.
     uncutUI.cursor(host, { x, y, scale, size: 28 })  // the macOS pointer, its tip at (x, y) in host px
     uncutUI.timecode(seconds, fps), uncutUI.css()    // "00:00:12:30"; the parts' CSS (added once by mount)
   The fonts are the Mac's system UI fonts, as in the app; nothing loads from the network. */
/* uncut-ui-inputs: cfd6c5da7d19523a34b006c3790172cdf6b3c092f3f8a5087613ba029554e479 */
(function () {
var DATA = {"css":".uncut-ui .composer-ctx .ellipsis{min-width: 0px}\n.uncut-ui .critic-row .critic-head{align-items: center; gap: 8px; padding: 8px}\n.uncut-ui .critic-icon{background: var(--raised); border-radius: 50%; flex: 0 0 auto; place-items: center; width: 22px; height: 22px; display: grid}\n.uncut-ui .critic-row .critic-icon svg{width: 14px; height: 14px; color: var(--muted)}\n.uncut-ui .critic-icon.passed svg{color: var(--ok)}\n.uncut-ui .critic-text{flex-direction: column; flex: 1 1 0%; gap: 2px; min-width: 0px; display: flex}\n.uncut-ui .critic-title{flex-wrap: wrap; align-items: baseline; column-gap: 8px; min-width: 0px; display: flex}\n.uncut-ui .critic-name{white-space: nowrap; font-weight: 600}\n.uncut-ui .critic-status{background: 0px 0px; padding: 0px}\n.uncut-ui .critic-status.passed{color: var(--ok)}\n.uncut-ui .critic-row .review-by,.uncut-ui .critic-row > .small{padding: 0px 8px 8px}\n.uncut-ui .critic-verdict{border-radius: var(--radius-sm); background: var(--raised); flex-direction: column; gap: 2px; margin: 0px 8px 8px; padding: 8px; display: flex}\n.uncut-ui .critic-verdict-title{font-size: 13px; font-weight: 600; line-height: 1.3}\n.uncut-ui .critic-verdict.passed .critic-verdict-title{color: var(--ok)}\n.uncut-ui .critic-row .scores{gap: 8px; padding: 0px 8px 8px}\n.uncut-ui .critic-row .score{grid-template-columns: 118px 1fr 28px; row-gap: 1px; font-size: 13px}\n.uncut-ui .critic-row .score-value{font-variant-numeric: tabular-nums; font-size: 13px; font-weight: 600}\n.uncut-ui .agent{position: relative}\n.uncut-ui .agent-add svg.lucide{width: 14px; height: 14px}\n.uncut-ui .tile-chat{width: 24px; height: 24px; color: var(--on-media); opacity: 0; background: rgba(0, 0, 0, 0.6); border-radius: 50%; place-items: center; padding: 0px; display: grid; position: absolute; top: 4px; right: 32px}\n.uncut-ui .tile-chat.second{right: 60px}\n.uncut-ui .tile-chat svg.lucide{width: 14px; height: 14px}\n.uncut-ui .media-bar > span:first-child{text-overflow: ellipsis; min-width: 0px; overflow: hidden}\n.uncut-ui .media-bar-tools{flex: 0 0 auto}\n.uncut-ui .media-bar{container-type: inline-size}\n.uncut-ui .media-bar-tools{margin-left: auto}\n.uncut-ui .clip.video::before{content: \"\"; z-index: 1; pointer-events: none; background: linear-gradient(rgba(0, 0, 0, 0.6), rgba(0, 0, 0, 0.15) 75%); position: absolute; inset: 0px}\n.uncut-ui .clip.graphic{height: calc(var(--lane-h,40px) - 8px); top: 4px; bottom: auto}\n.uncut-ui .el-note{z-index: 2; color: var(--muted); font-size: 10px; position: absolute; top: 3px; right: 4px}\n.uncut-ui .seg.lane-sizes button{font: 11px var(--mono); padding: 2px 7px}\n.uncut-ui .tl-resize{z-index: 1; cursor: row-resize; height: 6px; position: absolute; bottom: -3px; left: 0px; right: 0px}\n.uncut-ui .app > .banners{z-index: 2147483500}\n.uncut-ui .agent-cursors{pointer-events: none; z-index: 35; position: fixed; inset: 0px; overflow: hidden}\n.uncut-ui .app{--focus-col: clamp(360px, 34vw, 560px)}\n.uncut-ui .layout-toggles{border-radius: var(--radius-sm); align-items: center; gap: 1px; margin-right: 4px; padding: 1px; display: inline-flex}\n.uncut-ui .layout-toggles .icon-btn[aria-pressed=\"false\"]{color: var(--muted); opacity: 0.6}\n.uncut-ui .rail{--rail-fade-top: 0px; --rail-fade-end: 0px; mask-image: linear-gradient(to bottom, transparent 0, #000 var(--rail-fade-top), #000 calc(100% - var(--rail-fade-end)), transparent 100%)}\n.uncut-ui .rail[data-more-down=\"true\"]{--rail-fade-end: 36px}\n.uncut-ui .wordmark{align-items: center; gap: 8px; min-width: 0px; display: flex}\n.uncut-ui .wordmark-name{flex: 0 0 auto; align-items: center; gap: 8px; display: inline-flex}\n.uncut-ui .wordmark-mark{width: 11px; height: 13px; color: var(--fg); flex: 0 0 auto}\n.uncut-ui .wordmark-text{letter-spacing: -0.01em; background-image: linear-gradient(118deg, var(--fg) 0 40%, #fff 45%, #a9bcff 50%, #fff 55%, var(--fg) 60% 100%); color: rgba(0, 0, 0, 0); background-position: 100% 0px; background-size: 300% 100%; background-clip: text; font-weight: 600}\n.uncut-ui .wordmark-slash{background: var(--border-strong); flex: 0 0 auto; width: 1px; height: 14px; transform: rotate(28deg)}\n.uncut-ui .wordmark .project-title{padding: 4px 2px}\n.uncut-ui{--bg: #0a0a0a; --panel: #111; --panel-2: #161616; --raised: #1c1c1c; --ink: 255 255 255; --border: rgb(var(--ink) / 7%); --border-strong: rgb(var(--ink) / 12%); --fg: #ededed; --fg-hover: #fff; --on-fg: #0a0a0a; --muted: #9a9a9a; --dim: #8a8a8a; --select: #6d8cff; --select-soft: #6d8cff29; --on-select: #0a0a0a; --ok: #4ade80; --warn: #fbbf24; --error: #f87171; --warn-fg: #f6d77b; --error-fg: #f8b4b4; --ok-soft: color-mix(in srgb, var(--ok) 10%, transparent); --warn-soft: color-mix(in srgb, var(--warn) 10%, transparent); --error-soft: color-mix(in srgb, var(--error) 10%, transparent); --stage: #080808; --on-media: #ededed; --overlay: #0009; --shadow: 0 8px 24px #0006; --radius: 10px; --radius-sm: 6px; --font: -apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Inter\", system-ui, sans-serif; --mono: \"SF Mono\", ui-monospace, Menlo, monospace; --lightningcss-light:; --lightningcss-dark: initial; color-scheme: dark}\n.uncut-ui, .uncut-ui *{box-sizing: border-box}\n.uncut-ui{color: var(--fg); font: 13px/1.4 var(--font)}\n.uncut-ui button{font: inherit; color: inherit; cursor: pointer; background: 0px 0px; border: 0px}\n.uncut-ui button:disabled{cursor: not-allowed; opacity: 0.45}\n.uncut-ui input{font: inherit; color: inherit}\n.uncut-ui svg.lucide{stroke-width: 1.75px; flex: 0 0 auto; width: 16px; height: 16px}\n.uncut-ui .muted{color: var(--muted)}\n.uncut-ui .small{font-size: 11px}\n.uncut-ui .mono{font-family: var(--mono)}\n.uncut-ui .ellipsis{white-space: nowrap; text-overflow: ellipsis; min-width: 0px; overflow: hidden}\n.uncut-ui .icon-btn{border-radius: var(--radius-sm); width: 28px; height: 28px; color: var(--muted); justify-content: center; align-items: center; display: inline-flex}\n.uncut-ui .icon-btn.active{color: var(--fg); background: var(--raised)}\n.uncut-ui .btn{border-radius: var(--radius-sm); border: 1px solid var(--border-strong); white-space: nowrap; flex: 0 0 auto; align-items: center; gap: 8px; height: 28px; padding: 0px 12px; display: inline-flex}\n.uncut-ui .btn svg.lucide{width: 14px; height: 14px}\n.uncut-ui .btn.primary{background: var(--fg); color: var(--on-fg); border-color: rgba(0, 0, 0, 0); font-weight: 600}\n.uncut-ui .btn.ghost{color: var(--muted); border-color: rgba(0, 0, 0, 0)}\n.uncut-ui .modal{background: var(--panel); border: 1px solid var(--border-strong); border-radius: var(--radius)}\n.uncut-ui .modal.wiz{border-radius: var(--radius); width: 640px; max-width: 100%; overflow: hidden}\n.uncut-ui .wiz-panel{background: rgb(var(--ink) / 2%); border-top: 1px solid rgb(var(--ink) / 5%); padding: 20px 24px}\n.uncut-ui .wiz-panel h1{letter-spacing: -0.01em; margin: 0px; font-size: 20px; font-weight: 600}\n.uncut-ui .wiz-lead{color: var(--muted); margin: 8px 0px 16px; font-size: 13px; line-height: 1.6}\n.uncut-ui .wiz-list{flex-direction: column; gap: 8px; display: flex}\n.uncut-ui .wiz-cards{grid-template-columns: repeat(3, 1fr); gap: 8px; display: grid}\n.uncut-ui .wiz-cards.four{grid-template-columns: repeat(4, 1fr)}\n.uncut-ui .wiz-card{border: 1px solid var(--border); border-radius: var(--radius); background: var(--bg); text-align: left; flex-direction: column; align-items: flex-start; gap: 2px; padding: 12px; font-weight: 600; display: flex}\n.uncut-ui .wiz-card span{color: var(--muted); font-size: 12px; font-weight: 400}\n.uncut-ui .wiz-card.active{border-color: var(--fg)}\n.uncut-ui .wiz-field{border: 1px solid var(--border); border-radius: var(--radius); background: var(--bg); align-items: center; gap: 12px; min-height: 46px; padding: 8px 8px 8px 12px; display: flex}\n.uncut-ui .wiz-field > span:first-child{width: 48px; color: var(--muted); flex: 0 0 auto; font-size: 12px}\n.uncut-ui .wiz-field b{flex: 1 1 0%; font-weight: 600}\n.uncut-ui .wiz-field input{background: 0px 0px; border: 0px; outline: 0px; flex: 1 1 0%; min-width: 0px; height: 32px; padding: 0px; font-size: 13px}\n.uncut-ui .wiz-meta{color: var(--dim); margin: 12px 0px 0px; font-size: 12px}\n.uncut-ui .wiz-foot{justify-content: flex-end; align-items: center; gap: 8px; margin-top: 20px; display: flex}\n.uncut-ui .form-fields{margin-top: 12px}\n.uncut-ui .app{--lib-col: clamp(200px, 20vw, 272px); --side-col: clamp(260px, 24vw, 320px); --bottom-row: clamp(170px, 30vh, 280px); grid-template-columns: 56px var(--lib-track,var(--lib-col)) minmax(0, 1fr) var(--side-track,var(--side-col)); grid-template-rows: 40px minmax(0, 1fr) minmax(0, var(--bottom-track,var(--bottom-row))); grid-template-areas: \"top top top top\" \"rail lib stage side\" \"bottom bottom bottom bottom\"; height: 100vh; display: grid; position: relative; overflow: clip}\n.uncut-ui .resizer{z-index: 20; position: relative}\n.uncut-ui .resizer.v{cursor: col-resize; grid-row: 2; width: 7px}\n.uncut-ui .resizer.h{cursor: row-resize; grid-area: bottom; align-self: start; height: 7px; margin-top: -3px}\n.uncut-ui .resizer-lib{grid-column: 2; justify-self: end; margin-right: -4px}\n.uncut-ui .resizer-side{grid-column: 4; justify-self: start; margin-left: -4px}\n.uncut-ui .resizer::after{content: \"\"; background: var(--select); opacity: 0; pointer-events: none; border-radius: 2px; position: absolute}\n.uncut-ui .resizer.v::after{width: 2px; margin-left: -1px; top: 0px; bottom: 0px; left: 50%}\n.uncut-ui .resizer.h::after{height: 2px; margin-top: -1px; top: 50%; left: 0px; right: 0px}\n.uncut-ui input,.uncut-ui textarea,.uncut-ui .msg-user,.uncut-ui .turn .reply{user-select: text}\n.uncut-ui input[type=\"checkbox\"],.uncut-ui input[type=\"range\"]{user-select: none}\n.uncut-ui .topbar{border-bottom: 1px solid var(--border); app-region: drag; user-select: none; grid-area: top; align-items: center; gap: 6px; padding: 0px 10px 0px 80px; display: flex}\n.uncut-ui .topbar button{app-region: no-drag}\n.uncut-ui .brand{letter-spacing: -0.01em; font-weight: 600}\n.uncut-ui .project-title{color: var(--muted); white-space: nowrap; text-overflow: ellipsis; min-width: 0px; padding: 4px 8px; overflow: hidden}\n.uncut-ui .topbar-spacer{flex: 1 1 0%}\n.uncut-ui .saved{color: var(--dim); align-items: center; gap: 4px; margin-right: 8px; font-size: 12px; display: flex}\n.uncut-ui .saved svg.lucide{width: 14px; height: 14px}\n.uncut-ui .banners{z-index: 30; pointer-events: none; flex-direction: column; gap: 8px; width: min(680px, 100% - 32px); display: flex; position: absolute; top: 48px; left: 50%; transform: translate(-50%)}\n.uncut-ui .rail{border-right: 1px solid var(--border); scrollbar-width: none; flex-direction: column; grid-area: rail; align-items: center; gap: 2px; min-height: 0px; padding: 8px 0px; display: flex; overflow: hidden auto}\n.uncut-ui .rail button{border-radius: var(--radius-sm); width: 52px; color: var(--muted); flex-direction: column; flex: 0 0 auto; align-items: center; gap: 4px; padding: 8px 0px 4px; display: flex}\n.uncut-ui .rail button span{font-size: 10px}\n.uncut-ui .rail button.active{color: var(--fg); background: var(--raised)}\n.uncut-ui .library{border-right: 1px solid var(--border); background: var(--panel); flex-direction: column; grid-area: lib; display: flex; overflow: auto}\n.uncut-ui .lib-head{flex: 0 0 auto; justify-content: space-between; align-items: center; height: 48px; padding: 0px 12px; font-weight: 600; display: flex}\n.uncut-ui .stage{flex-direction: column; grid-area: stage; min-width: 0px; min-height: 0px; display: flex; position: relative; container: stage / size}\n.uncut-ui .stage-canvas{background: var(--stage); flex: 1 1 0%; justify-content: center; align-items: center; min-height: 0px; padding: 16px; display: flex}\n.uncut-ui .frame{isolation: isolate; outline: 1px solid var(--border); background: rgb(0, 0, 0); position: relative; overflow: hidden; container-type: size}\n.uncut-ui .pv-canvas{transform-origin: 0px 0px; position: absolute; top: 0px; left: 0px; container-type: size}\n.uncut-ui .pv-layer{position: absolute; inset: 0px}\n.uncut-ui .pv-box{width: 100%; height: 100%; position: absolute; top: 0px; left: 0px; overflow: hidden}\n.uncut-ui .pv-box > video{object-fit: contain; width: 100%; max-width: none; height: 100%; position: absolute; top: 0px; left: 0px}\n.uncut-ui .pv-layer > canvas.pv-gpu{pointer-events: none; width: 100%; height: 100%; display: block; position: absolute; top: 0px; left: 0px}\n.uncut-ui .pv-missing{padding: calc(16px / var(--pv-scale)); text-align: center; color: var(--muted); font-size: calc(12px / var(--pv-scale)); background: repeating-linear-gradient(135deg, #111 0 calc(10px / var(--pv-scale)), #0d0d0d calc(10px / var(--pv-scale)) calc(20px / var(--pv-scale))); place-items: center; display: grid; position: absolute; inset: 0px}\n.uncut-ui .pv-overlay{z-index: 100000; pointer-events: none}\n.uncut-ui .transport{border-top: 1px solid var(--border); flex: 0 0 auto; align-items: center; gap: 8px; height: 40px; min-height: 40px; padding: 0px 12px; display: flex; overflow: hidden}\n.uncut-ui .transport > *,.uncut-ui .transport-mid > *{flex: 0 0 auto}\n.uncut-ui .timecode{font: 12px var(--mono); white-space: nowrap}\n.uncut-ui .transport > [data-testid=\"canvas-info\"]{white-space: nowrap; flex: 0 0 auto}\n.uncut-ui .transport > .transport-mid{flex: 1 0 auto; justify-content: center; gap: 4px; display: flex}\n.uncut-ui .icon-btn.play{color: var(--fg)}\n.uncut-ui .side{border-left: 1px solid var(--border); background: var(--panel); flex-direction: column; grid-area: side; min-height: 0px; display: flex}\n.uncut-ui .tabs{border-bottom: 1px solid var(--border); gap: 2px; padding: 8px; display: flex}\n.uncut-ui .tabs button{border-radius: var(--radius-sm); height: 28px; color: var(--muted); flex: 1 1 0%}\n.uncut-ui .tabs button.active{background: var(--raised); color: var(--fg)}\n.uncut-ui .side-body{flex-direction: column; flex: 1 1 0%; min-height: 0px; display: flex; overflow: auto}\n.uncut-ui .insp-title{align-items: center; gap: 8px; padding: 12px 12px 4px; font-weight: 600; display: flex}\n.uncut-ui .insp-sub{color: var(--muted); padding: 0px 12px 8px; font-size: 11px}\n.uncut-ui .group{border-bottom: 1px solid var(--border); padding: 12px}\n.uncut-ui .group-label{color: var(--muted); margin-bottom: 8px; font-size: 11px}\n.uncut-ui .field-row{grid-template-columns: 1fr 1fr; gap: 8px; display: grid}\n.uncut-ui .field{border: 1px solid var(--border); border-radius: var(--radius-sm); background: var(--panel-2); align-items: center; gap: 8px; min-width: 0px; height: 28px; padding: 0px 8px; display: flex}\n.uncut-ui .field .k{color: var(--dim); white-space: nowrap; flex: 0 0 auto; font-size: 11px}\n.uncut-ui .field .v{font-family: var(--mono); margin-left: auto; font-size: 12px}\n.uncut-ui .field.input{outline: 0px; width: 100%}\n.uncut-ui .bottom{border-top: 1px solid var(--border); background: var(--panel); flex-direction: column; grid-area: bottom; min-width: 0px; display: flex}\n.uncut-ui .bottom-toolbar{border-bottom: 1px solid var(--border); flex: 0 0 auto; align-items: center; gap: 12px; height: 38px; padding: 0px 8px; display: flex}\n.uncut-ui .seg{border: 1px solid var(--border); border-radius: var(--radius-sm); padding: 2px; display: flex}\n.uncut-ui .seg button{border-radius: var(--radius-sm); color: var(--muted); padding: 4px 8px}\n.uncut-ui .seg button.active{background: var(--raised); color: var(--fg)}\n.uncut-ui .bottom-body{flex: 1 1 0%; min-height: 0px; overflow: auto}\n.uncut-ui .tl{grid-template-rows: 1fr; grid-template-columns: 184px 1fr; width: max-content; min-width: 100%; min-height: 100%; display: grid; position: relative}\n.uncut-ui .tl-heads{z-index: 3; background: var(--panel); position: sticky; left: 0px}\n.uncut-ui .tl-corner{border-bottom: 1px solid var(--border); border-right: 1px solid var(--border); z-index: 2; background: var(--panel); height: 44px; position: sticky; top: 0px}\n.uncut-ui .tl-lanes{z-index: 0; position: relative}\n.uncut-ui .tl-ruler{z-index: 8; border-bottom: 1px solid var(--border); background: var(--panel); height: 44px; position: sticky; top: 0px}\n.uncut-ui .tl-ruler .tick{border-left: 1px solid var(--border-strong); position: absolute; top: 24px; bottom: 0px}\n.uncut-ui .tl-ruler .tick span{font: 10px var(--mono); color: var(--dim); position: absolute; top: -2px; left: 4px}\n.uncut-ui .tl-head{border-bottom: 1px solid var(--border); border-right: 1px solid var(--border); align-items: center; gap: 4px; height: 40px; padding: 0px 6px 0px 10px; display: flex; position: relative}\n.uncut-ui .tl-head .name{white-space: nowrap; flex: 1 1 0%; align-items: center; gap: 6px; min-width: 0px; font-size: 12px; display: flex}\n.uncut-ui .tl-head .name .code{min-width: 20px; font: 600 11px var(--mono); color: var(--muted); flex: 0 0 auto}\n.uncut-ui .tl-head.main .name .code{color: var(--fg)}\n.uncut-ui .tl-head .icon-btn{width: 22px; height: 22px}\n.uncut-ui .tl-head .icon-btn svg.lucide{width: 13px; height: 13px}\n.uncut-ui .tl-head.main{background: var(--panel-2); height: 52px}\n.uncut-ui .tl-lane{border-bottom: 1px solid var(--border); height: 40px; position: relative}\n.uncut-ui .tl-lane.main{background: var(--panel-2); height: 52px}\n.uncut-ui .playhead{height: calc(var(--tl-view-h,200px) - 1px); background: var(--fg); z-index: 4; pointer-events: none; width: 1px; position: absolute; top: 0px}\n.uncut-ui .playhead-handle{pointer-events: auto; cursor: ew-resize; width: 15px; height: 44px; position: absolute; top: 0px; left: -7px}\n.uncut-ui .playhead::before{content: \"\"; border-right: 5px solid rgba(0, 0, 0, 0); border-bottom: 5px solid rgba(0, 0, 0, 0); border-left: 5px solid rgba(0, 0, 0, 0); border-image: none; border-top: 7px solid var(--fg); position: absolute; top: 0px; left: -5px}\n.uncut-ui .bottom{position: relative}\n.uncut-ui .modal-layer{background: var(--overlay); z-index: 50; flex-direction: column; padding: 24px; display: flex; position: fixed; inset: 0px; overflow: auto}\n.uncut-ui .modal-layer > .modal{flex: 0 0 auto; margin: auto}\n.uncut-ui .link-btn{color: var(--muted); border-radius: var(--radius-sm); align-items: center; gap: 4px; padding: 4px 8px; font-size: 12px; display: inline-flex}\n.uncut-ui .link-btn svg.lucide{width: 14px; height: 14px}\n.uncut-ui .wiz-foot p{color: var(--muted); flex: 1 1 0%; margin: 0px; font-size: 12px; line-height: 1.5}\n.uncut-ui .wiz-foot{justify-content: space-between; gap: 20px}\n.uncut-ui .library{position: relative}\n.uncut-ui .lib-section{padding: 8px 12px 12px}\n.uncut-ui .lib-label{color: var(--muted); margin: 4px 0px 8px; font-size: 11px}\n.uncut-ui .grid2{grid-template-columns: repeat(auto-fill, minmax(80px, 1fr)); gap: 8px; display: grid}\n.uncut-ui .tile{border: 1px solid var(--border); border-radius: var(--radius-sm); background: var(--panel-2); text-align: left; cursor: pointer; min-width: 0px; overflow: hidden}\n.uncut-ui .thumb{aspect-ratio: 16 / 10; color: var(--dim); background: repeating-linear-gradient(135deg, rgb(26, 26, 26) 0px, rgb(26, 26, 26) 6px, rgb(22, 22, 22) 6px, rgb(22, 22, 22) 12px); justify-content: center; align-items: center; display: flex; position: relative; overflow: hidden}\n.uncut-ui .thumb .dur{font: 10px var(--mono); color: var(--on-media); border-radius: var(--radius-sm); background: rgba(0, 0, 0, 0.6); padding: 0px 4px; position: absolute; bottom: 4px; right: 4px}\n.uncut-ui .tile-name{white-space: nowrap; text-overflow: ellipsis; padding: 4px 8px 0px; font-size: 11px; overflow: hidden}\n.uncut-ui .tile-sub{color: var(--muted); padding: 1px 8px 8px; font-size: 10px; line-height: 1.35}\n.uncut-ui [data-testid=\"media-tile\"] .tile-name{white-space: normal; overflow-wrap: anywhere; -webkit-line-clamp: 2; -webkit-box-orient: vertical; line-height: 1.3; display: -webkit-box}\n.uncut-ui .media-bar{white-space: nowrap; justify-content: space-between; align-items: center; gap: 8px; display: flex}\n.uncut-ui .media-bar-tools{align-items: center; gap: 2px; display: inline-flex}\n.uncut-ui .media-bar-tools .icon-btn{width: 22px; height: 22px}\n.uncut-ui .media-bar-tools .icon-btn svg.lucide{width: 14px; height: 14px}\n.uncut-ui .media-bar-tools .icon-btn.active{color: var(--fg); background: var(--raised)}\n.uncut-ui .media-sort{background: var(--panel-2); height: 22px; color: var(--fg); border: 1px solid var(--border); border-radius: var(--radius-sm); margin-right: 4px; padding: 0px 4px; font-size: 11px}\n.uncut-ui .tile-used{border-radius: var(--radius-sm); height: 15px; color: var(--on-media); pointer-events: none; background: rgba(0, 0, 0, 0.6); padding: 0px 4px; font-size: 10px; font-weight: 600; line-height: 15px; position: absolute; top: 4px; left: 4px}\n.uncut-ui .toolbar-spacer{flex: 1 1 0%}\n.uncut-ui .bottom-body{overscroll-behavior: contain}\n.uncut-ui .tl-ruler{cursor: ew-resize; user-select: none}\n.uncut-ui .tl-ruler .tick span{white-space: nowrap}\n.uncut-ui .clip{cursor: pointer; user-select: none; color: var(--on-media); border: 1px solid rgba(255, 255, 255, 0.1); border-radius: 5px; flex-direction: column; justify-content: space-between; padding: 3px 6px; font-size: 11px; display: flex; position: absolute; top: 4px; bottom: 4px; overflow: hidden; container: clip / inline-size}\n.uncut-ui .clip .nm,.uncut-ui .clip .meta{z-index: 1; white-space: nowrap; text-overflow: ellipsis; position: relative; overflow: hidden}\n.uncut-ui .clip .meta{font: 10px var(--mono); color: rgba(255, 255, 255, 0.6)}\n.uncut-ui .clip.video{background: rgb(29, 29, 29)}\n.uncut-ui .clip.video .nm,.uncut-ui .clip.video .meta{text-shadow: rgb(0, 0, 0) 0px 1px 3px}\n.uncut-ui .clip .strip{opacity: 0.85; background-repeat: repeat-x; background-size: auto 100%; position: absolute; inset: 0px}\n.uncut-ui .clip .filmstrip{pointer-events: none; overflow: hidden}\n.uncut-ui .clip.text{background: rgb(59, 47, 92); border-color: rgb(90, 74, 138)}\n.uncut-ui .clip.audio{background: rgb(23, 53, 42); border-color: rgb(36, 80, 58)}\n.uncut-ui .clip.graphic{background: rgb(42, 44, 51); border-color: rgb(72, 75, 86)}\n.uncut-ui .tile{position: relative}\n.uncut-ui .tile[draggable=\"true\"]{cursor: grab}\n.uncut-ui .tile-add{background: var(--on-media); width: 24px; height: 24px; color: var(--on-fg); opacity: 0; border-radius: 50%; place-items: center; padding: 0px; display: grid; position: absolute; top: 4px; right: 4px}\n.uncut-ui .tile-add svg.lucide{stroke-width: 1.75px; width: 14px; height: 14px}\n.uncut-ui .tile-analyze{width: 24px; height: 24px; color: var(--on-media); opacity: 0; background: rgba(0, 0, 0, 0.6); border-radius: 50%; place-items: center; padding: 0px; display: grid; position: absolute; top: 4px; right: 32px}\n.uncut-ui .tile-analyze svg.lucide{width: 14px; height: 14px}\n.uncut-ui .agent{flex-direction: column; flex: 1 1 0%; min-height: 0px; display: flex}\n.uncut-ui .agent-thread{overscroll-behavior: contain; flex-direction: column; flex: 1 1 0%; gap: 8px; min-height: 0px; padding: 12px; display: flex; overflow: auto}\n.uncut-ui .turn-wrap{flex-direction: column; gap: 8px; display: flex}\n.uncut-ui .msg-user{background: var(--raised); border-radius: var(--radius); white-space: pre-wrap; overflow-wrap: anywhere; align-self: flex-end; max-width: 88%; padding: 8px}\n.uncut-ui .turn{flex-direction: column; gap: 4px; padding: 2px 0px 0px; display: flex}\n.uncut-ui .agent-thread .turn:not(.running){content-visibility: auto; contain-intrinsic-size: auto 160px}\n.uncut-ui .turn > .reply{border: 1px solid var(--border); border-radius: var(--radius); background: var(--panel-2); align-self: flex-start; max-width: 100%; padding: 2px 8px 4px}\n.uncut-ui .turn > .worklog,.uncut-ui .turn > .edit-row{padding: 0px 4px}\n.uncut-ui .step{color: var(--muted); align-items: flex-start; gap: 8px; font-size: 12px; line-height: 1.4; display: flex}\n.uncut-ui .step svg.lucide{width: 14px; height: 14px; margin-top: 2px}\n.uncut-ui .reply p{overflow-wrap: anywhere; margin: 8px 0px 2px; line-height: 1.5}\n.uncut-ui .turn-edits{display: inline-flex; position: relative}\n.uncut-ui .turn-edits-list{flex-direction: column; gap: 8px; display: flex}\n.uncut-ui .turn-edits-label{border: 1px solid var(--border); border-radius: var(--radius-sm); color: var(--muted); font-style: inherit; font-variant: inherit; font-weight: inherit; font-stretch: inherit; line-height: inherit; font-family: inherit; font-optical-sizing: inherit; font-size-adjust: inherit; font-kerning: inherit; font-feature-settings: inherit; font-variation-settings: inherit; font-language-override: inherit; cursor: pointer; background: 0px 0px; align-items: center; gap: 4px; padding: 1px 8px; font-size: 11px; display: inline-flex}\n.uncut-ui .turn-edits-label svg.lucide{width: 12px; height: 12px}\n.uncut-ui .turn-edit-summary{font-size: 12px; font-weight: 600}\n.uncut-ui .turn-edit-line{color: var(--muted); overflow-wrap: anywhere; padding-left: 8px; font-size: 11px; line-height: 1.4}\n.uncut-ui .turn-foot{color: var(--dim); white-space: nowrap; flex-wrap: nowrap; align-items: center; gap: 8px; min-width: 0px; min-height: 24px; padding: 0px 2px 0px 4px; font-size: 11px; display: flex}\n.uncut-ui .turn-status{text-overflow: ellipsis; flex: 0 1 auto; min-width: 0px; display: block; overflow: hidden}\n.uncut-ui .turn-foot > .turn-edits,.uncut-ui .turn-foot > .link-btn{flex: 0 0 auto}\n.uncut-ui .turn-wrap{container: turn / inline-size}\n.uncut-ui .turn-foot .spacer{flex: 1 1 0%}\n.uncut-ui .turn-foot .link-btn svg.lucide{width: 14px; height: 14px}\n.uncut-ui .composer{border: 1px solid var(--border-strong); border-radius: var(--radius); background: var(--panel-2); flex-direction: column; flex: 0 0 auto; margin: 0px 12px 12px; display: flex}\n.uncut-ui .composer-ctx{color: var(--dim); align-items: center; gap: 8px; min-width: 0px; padding: 8px 8px 0px; font-size: 11px; display: flex}\n.uncut-ui .composer-ctx svg.lucide{width: 12px; height: 12px}\n.uncut-ui .composer{position: relative}\n.uncut-ui .composer-box{display: grid; position: relative}\n.uncut-ui .composer-box > textarea,.uncut-ui .composer-hl{font: 13px/1.45 var(--font); white-space: pre-wrap; overflow-wrap: anywhere; letter-spacing: normal; grid-area: 1 / 1; min-height: 58px; max-height: 180px; padding: 8px}\n.uncut-ui .composer textarea{resize: none; color: var(--fg); background: 0px 0px; border: 0px; outline: 0px; position: relative; overflow-y: auto}\n.uncut-ui .composer-hl{color: rgba(0, 0, 0, 0); pointer-events: none; overflow: hidden}\n.uncut-ui .composer-hl mark.chip,.uncut-ui .msg-user mark.chip{background: var(--select-soft); color: inherit; border-radius: var(--radius-sm); box-shadow: 0 0 0 1px color-mix(in srgb, var(--select) 30%, transparent)}\n.uncut-ui .msg-user mark.chip{color: var(--fg); padding: 0px 2px}\n.uncut-ui .composer-at{color: var(--dim)}\n.uncut-ui .composer-at svg.lucide{width: 14px; height: 14px}\n.uncut-ui .sr-only{clip: rect(0px, 0px, 0px, 0px); white-space: nowrap; width: 1px; height: 1px; position: absolute; overflow: hidden}\n.uncut-ui .turn-wrap{user-select: text; cursor: auto}\n.uncut-ui .turn-wrap button,.uncut-ui .turn-wrap svg,.uncut-ui .turn-wrap .sr-only,.uncut-ui .copy-btn{user-select: none}\n.uncut-ui .turn-wrap .edit-step{cursor: pointer}\n.uncut-ui .copy-btn{flex: 0 0 auto; width: 22px; height: 22px}\n.uncut-ui .copy-btn svg.lucide{width: 12px; height: 12px}\n.uncut-ui .reply{position: relative}\n.uncut-ui .reply .reply-copy{opacity: 0; background: var(--panel-2); position: absolute; top: 2px; right: 2px}\n.uncut-ui .insp-chat{flex: 0 0 auto; align-items: center; gap: 4px; font-weight: 600; display: inline-flex}\n.uncut-ui .insp-chat svg.lucide{width: 12px; height: 12px}\n.uncut-ui .composer textarea::placeholder{color: var(--dim)}\n.uncut-ui .composer-foot{align-items: center; gap: 8px; padding: 0px 8px 8px; display: flex}\n.uncut-ui .composer-spacer{flex: 1 1 0px; min-width: 0px}\n.uncut-ui .composer{container-type: inline-size}\n.uncut-ui .composer-foot{flex-wrap: nowrap; gap: 2px; min-width: 0px; padding-left: 4px}\n.uncut-ui .composer-foot > .icon-btn,.uncut-ui .composer-foot > .send{flex: 0 0 auto}\n.uncut-ui .composer-choices{flex-wrap: nowrap; flex: 0 1 auto; align-items: center; gap: 1px; min-width: 0px; display: flex}\n.uncut-ui .composer-choices .choice{border-radius: var(--radius-sm); height: 24px; color: var(--muted); white-space: nowrap; flex: 0 0 auto; align-items: center; gap: 4px; padding: 0px 8px; font-size: 12px; display: inline-flex}\n.uncut-ui .composer-choices .choice svg.lucide{flex: 0 0 auto; width: 12px; height: 12px}\n.uncut-ui .composer-choices .choice.model{flex: 0 1 auto; min-width: 0px; overflow: hidden}\n.uncut-ui .composer-choices .choice.model .choice-label{text-overflow: ellipsis; flex: 0 100 auto; min-width: 0px; overflow: hidden}\n.uncut-ui .composer-choices .choice.model .provider-wordmark{flex: 0 0 auto}\n.uncut-ui .composer-choices .choice svg.choice-caret{width: 12px; height: 12px}\n.uncut-ui .send{background: var(--fg); width: 26px; height: 26px; color: var(--on-fg); border-radius: 50%; place-items: center; display: grid}\n.uncut-ui .send svg.lucide{width: 14px; height: 14px}\n.uncut-ui .send:disabled{background: var(--raised); color: var(--dim); opacity: 1}\n.uncut-ui .toolbar-sep{background: var(--border-strong); width: 1px; height: 16px; margin: 0px 4px}\n.uncut-ui .icon-btn.on{color: var(--fg)}\n.uncut-ui .clip .edge{z-index: 2; cursor: ew-resize; width: 6px; position: absolute; top: 0px; bottom: 0px}\n.uncut-ui .clip .edge.start{border-radius: 5px 0px 0px 5px; left: 0px}\n.uncut-ui .clip .edge.end{border-radius: 0px 5px 5px 0px; right: 0px}\n.uncut-ui .tool-picker{align-items: center; gap: 2px; display: flex}\n.uncut-ui .kv-row{border-bottom: 1px solid var(--border); justify-content: space-between; align-items: center; gap: 12px; padding: 4px 0px; font-size: 12px; display: flex}\n.uncut-ui .kv-row:last-child{border-bottom: 0px}\n.uncut-ui .kv-row .mono{text-align: right}\n.uncut-ui .small-btn{height: 22px; padding: 0px 8px; font-size: 11px}\n.uncut-ui .slider-row{grid-template-columns: 1fr 92px; align-items: center; gap: 8px; margin-bottom: 8px; display: grid}\n.uncut-ui .slider{width: 100%; accent-color: var(--select)}\n.uncut-ui .num-field input{text-align: right; width: 100%; min-width: 0px; color: inherit; background: 0px 0px; border: 0px; outline: 0px}\n.uncut-ui .num-field input::-webkit-inner-spin-button{display: none}\n.uncut-ui .check-row{align-items: center; gap: 8px; margin-bottom: 8px; font-size: 12px; display: flex}\n.uncut-ui .clip .wave{pointer-events: none; width: 100%; height: 100%; position: absolute; bottom: 0px; left: 0px; right: 0px}\n.uncut-ui .clip.audio .wave{top: 0px}\n.uncut-ui .clip .fade-handle{z-index: 3; cursor: ew-resize; opacity: 0; background: rgb(255, 255, 255); border: 1px solid rgba(0, 0, 0, 0.55); border-radius: 3px; width: 12px; height: 12px; margin-left: -6px; margin-right: -6px; position: absolute; top: 1px; box-shadow: rgba(0, 0, 0, 0.45) 0px 1px 3px}\n.uncut-ui .clip .fade-handle::before{content: \"\"; position: absolute; inset: -4px -5px -6px}\n.uncut-ui .clip.audio .fade-handle{opacity: 0.55}\n.uncut-ui .clip.audio:has(.fade-handle) .nm{padding: 0px 14px}\n.uncut-ui .track-volume{display: inline-flex; position: relative}\n.uncut-ui .export-head{justify-content: space-between; align-items: center; margin-bottom: 16px; display: flex}\n.uncut-ui .export-fields{margin-top: 12px}\n.uncut-ui .export-label{margin: 16px 0px 8px}\n.uncut-ui .export-note{color: var(--muted); margin: 0px auto 0px 0px; font-size: 12px}\n.uncut-ui .export-status{justify-content: space-between; gap: 12px; margin-bottom: 8px; font-size: 13px; display: flex}\n.uncut-ui .export-bar{border-radius: var(--radius-sm); background: var(--raised); height: 6px; overflow: hidden}\n.uncut-ui .export-bar > div{background: var(--fg); border-radius: var(--radius-sm); height: 100%}\n.uncut-ui .export-btn{margin-right: 4px}\n.uncut-ui .export-advanced-toggle{color: var(--muted); cursor: pointer; background: 0px 0px; border: 0px; align-items: center; gap: 4px; margin-top: 8px; padding: 2px 0px; font-size: 12px; display: inline-flex}\n.uncut-ui .export-advanced-toggle svg.lucide{width: 14px; height: 14px}\n.uncut-ui .fx-tile{cursor: pointer}\n.uncut-ui .fx-tile.active{border-color: var(--select); box-shadow: inset 0 0 0 1px var(--select)}\n.uncut-ui .fx-thumb{aspect-ratio: 16 / 9; background: rgb(13, 13, 13)}\n.uncut-ui .fx-thumb canvas{width: 100%; height: 100%; display: block; position: absolute; inset: 0px}\n.uncut-ui .fx-thumb-overlay{transform-origin: 0px 0px; pointer-events: none; width: 1920px; height: 1080px; position: absolute; top: 0px; left: 0px}\n.uncut-ui .fx-none svg.lucide{width: 20px; height: 20px; color: var(--dim)}\n.uncut-ui .fx-entry{border-top: 1px solid var(--border); flex-direction: column; gap: 4px; padding: 4px 0px 8px; display: flex}\n.uncut-ui .fx-entry:first-child{border-top: 0px}\n.uncut-ui .fx-entry-head{color: var(--fg); justify-content: space-between; align-items: center; font-size: 11px; display: flex}\n.uncut-ui .fx-entry-head .icon-btn{width: 22px; height: 22px}\n.uncut-ui .fx-entry-head .icon-btn svg.lucide{width: 14px; height: 14px}\n.uncut-ui .tr-search{align-items: center; display: flex; position: relative}\n.uncut-ui .tr-search .input{flex: 1 1 0%; padding-right: 24px}\n.uncut-ui .cut-point{z-index: 3; cursor: pointer; border-radius: 3px; width: 12px; height: 18px; margin-left: -6px; position: absolute; top: 2px}\n.uncut-ui .cut-point::after{content: \"\"; background: 0px 0px; border-radius: 1px; width: 2px; position: absolute; top: 3px; bottom: 3px; left: 5px}\n.uncut-ui .field-row.key-row{grid-template-columns: 1fr 24px 1fr 24px; align-items: center}\n.uncut-ui .slider-row.key-row{grid-template-columns: 1fr 120px 24px}\n.uncut-ui .key-btn{width: 24px; height: 24px}\n.uncut-ui .key-btn svg{width: 12px; height: 12px}\n.uncut-ui .seg.fit{margin-top: 8px}\n.uncut-ui .seg.fit button{flex: 1 1 0%}\n.uncut-ui .clip .envelope{z-index: 2; pointer-events: none; width: 100%; height: 100%; position: absolute; inset: 0px; overflow: visible}\n.uncut-ui .clip .envelope .env-line{fill: none; stroke: rgb(243, 201, 107); stroke-width: 1.5px; vector-effect: non-scaling-stroke}\n.uncut-ui .music-filters{flex-direction: column; gap: 8px; margin-bottom: 8px; display: flex}\n.uncut-ui .music-filters .input{height: 26px}\n.uncut-ui .approval{border: 1px solid color-mix(in srgb, var(--warn) 40%, transparent); border-radius: var(--radius-sm); background: color-mix(in srgb, var(--warn) 8%, transparent); flex-direction: column; gap: 8px; margin-top: 8px; padding: 8px 12px; display: flex}\n.uncut-ui .approval-text{font-size: 13px; font-weight: 600}\n.uncut-ui .approval-sub{color: var(--muted); font-size: 11px}\n.uncut-ui .approval-btns{flex-wrap: wrap; justify-content: flex-end; gap: 8px; display: flex}\n.uncut-ui .export-subs{border: 1px solid var(--border); border-radius: var(--radius); background: var(--bg); gap: 2px; padding: 8px 12px; display: grid}\n.uncut-ui .export-sub-row{align-items: center; gap: 8px; min-height: 30px; font-size: 13px; display: flex}\n.uncut-ui .export-sub-row .muted{font-size: 12px}\n.uncut-ui .grow{flex: 1 1 0%}\n.uncut-ui .check-row{align-items: center; gap: 8px; font-size: 12px; display: flex}\n.uncut-ui .stage-canvas{position: relative; overflow: hidden}\n.uncut-ui .zoom-select{background: var(--panel-2); height: 24px; color: var(--fg); border: 1px solid var(--border); border-radius: var(--radius-sm); padding: 0px 4px; font-size: 11px}\n.uncut-ui .stage-canvas > .frame{flex: 0 0 auto}\n.uncut-ui .ctx-menu{z-index: 80; border-radius: var(--radius); background: var(--raised); border: 1px solid var(--border-strong); min-width: 220px; box-shadow: var(--shadow); user-select: none; outline: none; padding: 4px; font-size: 13px; position: fixed}\n.uncut-ui .ctx-item{border-radius: var(--radius-sm); height: 24px; color: var(--fg); cursor: pointer; white-space: nowrap; align-items: center; gap: 8px; padding: 0px 8px 0px 4px; display: flex}\n.uncut-ui .ctx-item.active{background: var(--select); color: var(--on-select)}\n.uncut-ui .ctx-item.disabled{color: var(--dim); cursor: not-allowed}\n.uncut-ui .ctx-item.danger:not(.disabled):not(.active){color: var(--error)}\n.uncut-ui .ctx-check{justify-content: center; width: 14px; display: inline-flex}\n.uncut-ui .ctx-label{flex: 1 1 0%}\n.uncut-ui .ctx-key{color: var(--muted); letter-spacing: normal; padding-left: 16px; font-size: 12px}\n.uncut-ui .ctx-item.active .ctx-key{color: var(--on-select)}\n.uncut-ui .ctx-more{width: 12px; height: 12px; color: var(--muted); margin-left: 8px}\n.uncut-ui .ctx-sep{background: rgb(var(--ink) / 9%); height: 1px; margin: 4px 8px}\n.uncut-ui .speed-row{flex-wrap: wrap; gap: 4px; display: flex}\n.uncut-ui .speed-row .small-btn.active{background: var(--select); color: var(--on-select); border-color: rgba(0, 0, 0, 0)}\n.uncut-ui .psec{border-bottom: 1px solid var(--border); padding: 4px 12px 8px}\n.uncut-ui .psec-head{justify-content: space-between; align-items: center; min-height: 30px; display: flex}\n.uncut-ui .psec-title{border-radius: var(--radius-sm); color: var(--fg); letter-spacing: normal; align-items: center; gap: 4px; margin-left: -4px; padding: 2px 4px; font-size: 11px; font-weight: 600; display: inline-flex}\n.uncut-ui .psec-title svg.lucide{width: 12px; height: 12px; color: var(--dim)}\n.uncut-ui .psec-head .icon-btn{width: 22px; height: 22px}\n.uncut-ui .psec-head .icon-btn svg.lucide{width: 14px; height: 14px}\n.uncut-ui .psec-body{flex-direction: column; gap: 8px; display: flex}\n.uncut-ui .psec-body[hidden]{display: none}\n.uncut-ui .psec-actions{align-items: center; gap: 8px; display: flex}\n.uncut-ui .psec-body .group{border-bottom: 0px; padding: 2px 0px 8px}\n.uncut-ui .psec-body .group + .group{border-top: 1px solid var(--border); padding-top: 8px}\n.uncut-ui .fx-entry-head{gap: 8px}\n.uncut-ui .fx-entry-head .grow{flex: 1 1 0%; min-width: 0px}\n.uncut-ui .fx-power{display: inline-flex}\n.uncut-ui .prop{grid-template-columns: 70px minmax(0px, 1fr) 18px; align-items: center; gap: 8px; min-height: 28px; display: grid}\n.uncut-ui .prop-k{color: var(--muted); white-space: nowrap; text-overflow: ellipsis; font-size: 11px; overflow: hidden}\n.uncut-ui .prop-v{align-items: center; min-width: 0px; display: flex}\n.uncut-ui .prop-v > *{flex: 1 1 0%; min-width: 0px}\n.uncut-ui .prop-reset-gap{width: 18px; height: 18px}\n.uncut-ui .icon-btn svg.lucide{width: 14px; height: 14px}\n.uncut-ui .nfield{border: 1px solid var(--border); border-radius: var(--radius-sm); background: var(--panel-2); align-items: center; min-width: 0px; height: 28px; display: flex; overflow: hidden}\n.uncut-ui .nfield input{min-width: 0px; height: 100%; color: var(--fg); font: 12px var(--mono); text-align: left; background: 0px 0px; border: 0px; outline: 0px; flex: 1 1 0%; padding: 0px 8px}\n.uncut-ui .nfield-u{color: var(--dim); flex: 0 0 auto; padding-right: 8px; font-size: 11px}\n.uncut-ui .slider-num{grid-template-columns: minmax(0px, 1fr) 76px; align-items: center; gap: 8px; width: 100%; display: grid}\n.uncut-ui .ptoggle{border-radius: var(--radius); background: var(--raised); border: 1px solid var(--border-strong); flex: 0 0 auto; width: 30px; height: 18px; position: relative}\n.uncut-ui .ptoggle span{background: var(--muted); border-radius: 50%; width: 12px; height: 12px; position: absolute; top: 2px; left: 2px}\n.uncut-ui .ptoggle.on{background: var(--select); border-color: rgba(0, 0, 0, 0)}\n.uncut-ui .ptoggle.on span{background: rgb(255, 255, 255); transform: translate(12px)}\n.uncut-ui .psec-head .icon-btn,.uncut-ui .ptoggle,.uncut-ui .psec-title{padding: 0px}\n.uncut-ui .psec-title{padding: 2px 4px}\n.uncut-ui .insp-title .grow{flex: 1 1 0%; min-width: 0px}\n.uncut-ui .approval-text svg{vertical-align: -2px; width: 14px; height: 14px; color: var(--muted); margin-right: 8px}\n.uncut-ui .storyboard-card{border-color: var(--select); background: var(--select-soft)}\n.uncut-ui .beats{flex-direction: column; gap: 8px; display: flex}\n.uncut-ui .beat{border-left: 2px solid var(--select); background: var(--panel); border-radius: 0 var(--radius-sm) var(--radius-sm) 0; flex-direction: column; gap: 2px; padding: 8px; font-size: 12px; line-height: 1.35; display: flex}\n.uncut-ui .beat-head{align-items: baseline; gap: 8px; display: flex}\n.uncut-ui .beat-time{font-family: var(--mono); color: var(--muted); flex: 0 0 auto; font-size: 11px}\n.uncut-ui .card-item{border: 1px solid var(--border); border-radius: var(--radius-sm); background: var(--panel-2); flex-direction: column; font-size: 12px; display: flex}\n.uncut-ui .card-head{color: var(--fg); font-style: inherit; font-variant: inherit; font-weight: inherit; font-stretch: inherit; line-height: inherit; font-family: inherit; font-optical-sizing: inherit; font-size-adjust: inherit; font-kerning: inherit; font-feature-settings: inherit; font-variation-settings: inherit; font-language-override: inherit; text-align: left; cursor: pointer; background: 0px 0px; border: 0px; align-items: center; gap: 8px; width: 100%; padding: 8px; font-size: 12px; display: flex}\n.uncut-ui .card-head svg{width: 14px; height: 14px; color: var(--muted); flex: 0 0 auto}\n.uncut-ui .card-item .scores{padding: 0px 8px 8px}\n.uncut-ui .card-outcome{border-radius: var(--radius-sm); background: var(--raised); color: var(--muted); flex: 0 0 auto; padding: 1px 8px; font-size: 11px}\n.uncut-ui .scores{flex-direction: column; gap: 4px; display: flex}\n.uncut-ui .score{grid-template-columns: 112px 1fr 26px; align-items: center; gap: 8px; font-size: 12px; display: grid}\n.uncut-ui .score-bar{border-radius: var(--radius-sm); background: var(--raised); height: 6px; overflow: hidden}\n.uncut-ui .score-bar > span{background: var(--ok); height: 100%; display: block}\n.uncut-ui .score-value{font-family: var(--mono); text-align: right}\n.uncut-ui .plan-strip{z-index: 3; border-bottom: 1px solid var(--border); flex: 0 0 auto; justify-content: flex-end; padding: 8px 12px; display: flex; position: relative}\n.uncut-ui .plan-chip-btn{border: 1px solid var(--border); border-radius: var(--radius-sm); background: var(--panel); color: var(--fg); font-style: inherit; font-variant: inherit; font-weight: inherit; font-stretch: inherit; line-height: inherit; font-family: inherit; font-optical-sizing: inherit; font-size-adjust: inherit; font-kerning: inherit; font-feature-settings: inherit; font-variation-settings: inherit; font-language-override: inherit; cursor: pointer; align-items: center; gap: 8px; padding: 4px 8px; font-size: 12px; display: inline-flex}\n.uncut-ui .plan-chip-btn svg{width: 12px; height: 12px; color: var(--muted); flex: 0 0 auto}\n.uncut-ui .plan-state{color: var(--muted); flex: 0 0 auto; font-size: 11px}\n.uncut-ui .plan-state.approved{color: var(--ok)}\n.uncut-ui .card-item{scroll-margin-top: 8px}\n.uncut-ui .review-by{padding: 0px 8px 8px}\n.uncut-ui .storyboard-card .approval-btns .btn{align-items: center; gap: 4px; display: inline-flex}\n.uncut-ui .storyboard-card .approval-btns .btn svg{width: 12px; height: 12px}\n.uncut-ui .agent-thread{overflow-x: hidden}\n.uncut-ui .storyboard-card,.uncut-ui .storyboard-card .beats,.uncut-ui .beat{min-width: 0px}\n.uncut-ui .step .grow{flex: 1 1 0%; min-width: 0px}\n.uncut-ui .step svg.lucide.step-chev{opacity: 0.6; width: 12px; height: 12px}\n.uncut-ui .agent-strip{align-items: center; gap: 8px}\n.uncut-ui .agent-strip .spacer{flex: 1 1 0%}\n.uncut-ui .agent-strip{justify-content: flex-start; padding-left: 8px}\n.uncut-ui .agent-new-chat svg.lucide{width: 14px; height: 14px}\n.uncut-ui .plan-chip-wrap{display: flex}\n.uncut-ui .edit-step{cursor: pointer; color: var(--fg)}\n.uncut-ui .edit-step svg.lucide:first-child{color: var(--select)}\n.uncut-ui .agent-latest{z-index: 2; border: 1px solid var(--border-strong); border-radius: var(--radius); background: var(--panel); color: var(--fg); font-style: inherit; font-variant: inherit; font-weight: inherit; font-stretch: inherit; line-height: inherit; font-family: inherit; font-optical-sizing: inherit; font-size-adjust: inherit; font-kerning: inherit; font-feature-settings: inherit; font-variation-settings: inherit; font-language-override: inherit; cursor: pointer; box-shadow: var(--shadow); align-self: center; align-items: center; gap: 4px; margin: -36px 0px 8px; padding: 4px 8px; font-size: 12px; display: inline-flex; position: relative}\n.uncut-ui .agent-latest svg{width: 14px; height: 14px}\n.uncut-ui .num-field .k{cursor: ew-resize; user-select: none}\n.uncut-ui .rail button{position: relative}\n.uncut-ui .provider-mark{width: 16px; height: 16px; color: var(--fg); flex: 0 0 auto; justify-content: center; align-items: center; display: inline-flex}\n.uncut-ui .provider-mark .provider-logo{width: 100%; height: 100%; display: block}\n.uncut-ui .provider-wordmark{letter-spacing: -0.01em; color: var(--fg); font-weight: 600}\n.uncut-ui .composer-choices .choice .provider-wordmark{font-size: 12px}\n.uncut-ui{--ease: cubic-bezier(.2, 0, 0, 1); --fast: .12s}\n.uncut-ui select{font: 12px var(--font); color: var(--fg); border: 1px solid var(--border); border-radius: var(--radius-sm); background: var(--panel-2); cursor: pointer; height: 28px; padding: 0px 8px}\n.uncut-ui input[type=\"checkbox\"],.uncut-ui input[type=\"range\"]{cursor: pointer}\n.uncut-ui label:has(> input[type=\"checkbox\"]){cursor: pointer}\n.uncut-ui .tool-picker .icon-btn.on{background: var(--raised)}\n.uncut-ui [role=\"radio\"],.uncut-ui [role=\"button\"],.uncut-ui [role=\"menuitem\"]{cursor: pointer}\n.uncut-ui [aria-disabled=\"true\"]{cursor: not-allowed}\n.uncut-ui{text-align:left;-webkit-font-smoothing:antialiased}.uncut-ui .uncut-ui-caret{display:inline-block;width:1.5px;height:1.2em;margin:0 -1.5px 0 0;vertical-align:-0.25em;background:var(--fg)}.uncut-ui.uncut-ui-light{--ink:0 0 0;--on-fg:#fff;--bg:#fff;--panel:#fff;--panel-2:#fff;--raised:#efeeea;--border:#00000010;--border-strong:#0000001c;--fg:#111;--muted:#62625e;--dim:#9a9993;--select-soft:#6d8cff24;color-scheme:light;color:var(--fg)}.uncut-ui.uncut-ui-light .send:not(:disabled){color:#fff}.uncut-ui.uncut-ui-light .clip{border-color:#0000001a}","parts":{"composer":{"html":"\u003cdiv class=\"composer\" data-testid=\"composer\">\u003cdiv class=\"composer-ctx\" data-testid=\"agent-context\">\u00010\u0002\u003cspan class=\"ellipsis\">Playhead 00:00:00:00\u003c/span>\u003c/div>\u003cdiv class=\"composer-box\">\u003cdiv class=\"composer-hl\">Make a 28 s launch film for Uncut on the Electro Dreams beat, the drone clips as the film being edited.​\u003c/div>\u003ctextarea id=\"agent-input\" data-testid=\"agent-input\" rows=\"3\" placeholder=\"Ask for an edit; @ to point at media or a clip, / for a skill or a template\">Make a 28 s launch film for Uncut on the Electro Dreams beat, the drone clips as the film being edited.\u003c/textarea>\u003c/div>\u003cdiv class=\"composer-foot\">\u003cbutton class=\"icon-btn composer-at\" data-testid=\"agent-attach\">\u00011\u0002\u003c/button>\u003cbutton class=\"icon-btn composer-at\" data-testid=\"agent-at\">\u00012\u0002\u003c/button>\u003cdiv class=\"composer-choices\">\u003cbutton class=\"choice provider\" data-testid=\"agent-provider\" data-provider=\"claude\">\u003cspan class=\"provider-mark sm\" data-testid=\"provider-mark\" data-provider=\"claude\">\u00013\u0002\u003c/span>\u003c/button>\u003cbutton class=\"choice model\" data-testid=\"agent-model\" data-model=\"\">\u003cspan class=\"provider-wordmark\" data-testid=\"provider-wordmark\" data-provider=\"claude\">Claude\u003c/span>\u003cspan class=\"choice-label\">Default\u003c/span>\u00014\u0002\u003c/button>\u003cbutton class=\"choice\" data-testid=\"agent-effort\" data-effort=\"\">\u00015\u0002\u003cspan class=\"choice-label\">Auto\u003c/span>\u003c/button>\u003cbutton class=\"choice\" data-testid=\"agent-access\" data-access=\"auto\">\u00016\u0002\u003cspan class=\"choice-label\">Auto\u003c/span>\u003c/button>\u003c/div>\u003cspan class=\"composer-spacer\">\u003c/span>\u003cbutton class=\"send\" data-testid=\"agent-send\">\u00017\u0002\u003c/button>\u003c/div>\u003c/div>","width":415,"height":134,"ancestors":[{"tag":"div","cls":"app","attrs":{},"vars":"--side-col:clamp(240px, 440px, 40vw)"},{"tag":"aside","cls":"side","attrs":{},"vars":""},{"tag":"div","cls":"side-body","attrs":{},"vars":""},{"tag":"div","cls":"agent","attrs":{},"vars":""}]},"storyboard":{"html":"\u003cdiv class=\"approval storyboard-card\" data-testid=\"agent-storyboard\" data-id=\"ap-1\">\u003cdiv class=\"approval-text\">\u00018\u0002One take on Electro Dreams: the composer, the agent's plan, the timeline building, the preview flooding full-frame on the drop, the critic's card, the export.\u003c/div>\u003cdiv class=\"beats\">\u003cdiv class=\"beat\" data-testid=\"agent-storyboard-beat\">\u003cdiv class=\"beat-head\">\u003cspan class=\"beat-time\">1. 0 s to 2 s\u003c/span>\u003cb>Hook\u003c/b>\u003c/div>\u003cdiv class=\"beat-line\">\"Edit videos by talking to an agent\" huge on the canvas \u003cspan class=\"muted\">→\u003c/span> The empty composer under it\u003c/div>\u003cdiv class=\"beat-line muted\">Stop the scroll with the claim\u003c/div>\u003cdiv class=\"beat-line small muted\">Kit fonts, composer UI, on Downbeat 0\u003c/div>\u003c/div>\u003cdiv class=\"beat\" data-testid=\"agent-storyboard-beat\">\u003cdiv class=\"beat-head\">\u003cspan class=\"beat-time\">2. 2 s to 6 s\u003c/span>\u003cb>Typing the prompt\u003c/b>\u003c/div>\u003cdiv class=\"beat-line\">The cursor clicks into the composer \u003cspan class=\"muted\">→\u003c/span> Prompt typed; Send pressed at 6.0\u003c/div>\u003cdiv class=\"beat-line muted\">Show you typing this prompt\u003c/div>\u003cdiv class=\"beat-line small muted\">Composer UI, on Click on 2.5, send on 6.0\u003c/div>\u003c/div>\u003cdiv class=\"beat\" data-testid=\"agent-storyboard-beat\">\u003cdiv class=\"beat-head\">\u003cspan class=\"beat-time\">3. 6 s to 12 s\u003c/span>\u003cb>It edits the timeline\u003c/b>\u003c/div>\u003cdiv class=\"beat-line\">The panel morphs into the editor \u003cspan class=\"muted\">→\u003c/span> Camera pushes onto the preview\u003c/div>\u003cdiv class=\"beat-line muted\">The agent putting clips on real tracks\u003c/div>\u003cdiv class=\"beat-line small muted\">DJI 0055, DJI 0063, DJI 0068, on A clip lands on every beat\u003c/div>\u003c/div>\u003cdiv class=\"beat\" data-testid=\"agent-storyboard-beat\">\u003cdiv class=\"beat-head\">\u003cspan class=\"beat-time\">4. 12 s to 18 s\u003c/span>\u003cb>Drop: the film plays\u003c/b>\u003c/div>\u003cdiv class=\"beat-line\">The preview floods full-frame \u003cspan class=\"muted\">→\u003c/span> Shots grow out of each other\u003c/div>\u003cdiv class=\"beat-line muted\">The reveal: the edited film itself\u003c/div>\u003cdiv class=\"beat-line small muted\">DJI 0063, DJI 0050, on Drop 12.0\u003c/div>\u003c/div>\u003c/div>\u003cdiv class=\"approval-sub\">The build waits for your approval.\u003c/div>\u003cdiv class=\"approval-btns\">\u003cbutton class=\"btn ghost\" data-testid=\"agent-storyboard-edit\">\u00019\u0002Edit\u003c/button>\u003cbutton class=\"btn ghost\" data-testid=\"agent-storyboard-change\">Ask for changes\u003c/button>\u003cbutton class=\"btn primary\" data-testid=\"agent-storyboard-approve\">Approve\u003c/button>\u003c/div>\u003c/div>","width":400,"height":557,"ancestors":[{"tag":"div","cls":"app","attrs":{},"vars":"--side-col:clamp(240px, 440px, 40vw)"},{"tag":"aside","cls":"side","attrs":{},"vars":""},{"tag":"div","cls":"side-body","attrs":{},"vars":""},{"tag":"div","cls":"agent","attrs":{},"vars":""},{"tag":"div","cls":"agent-thread","attrs":{},"vars":""},{"tag":"div","cls":"turn-wrap","attrs":{"data-turn":"turn-1","data-status":"running","data-undo":"none"},"vars":""},{"tag":"div","cls":"turn running","attrs":{},"vars":""}],"backdrop":"rgb(17, 17, 17)","radius":"6px"},"editor":{"html":"\u003cdiv class=\"app\" data-testid=\"editor\" style=\"--side-col: clamp(240px, 440px, 40vw);\">\u003cheader class=\"topbar\">\u003cdiv class=\"wordmark\" data-testid=\"wordmark\" data-busy=\"false\">\u003cspan class=\"brand wordmark-name\">\u000110\u0002\u003cspan class=\"wordmark-text\" data-testid=\"wordmark-text\">Uncut\u003c/span>\u003c/span>\u003cspan class=\"wordmark-slash\">\u003c/span>\u003cdiv class=\"project-title\" data-testid=\"project-title\">Launch film\u003c/div>\u003c/div>\u003cdiv class=\"topbar-spacer\">\u003c/div>\u003cdiv class=\"layout-toggles\">\u003cbutton class=\"icon-btn\" data-testid=\"toggle-lib\">\u000111\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"toggle-bottom\">\u000112\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"toggle-side\">\u000113\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"toggle-focus\">\u000114\u0002\u003c/button>\u003c/div>\u003cdiv class=\"saved\" data-testid=\"saved\">\u000115\u0002Saved\u003c/div>\u003cbutton class=\"icon-btn\" data-testid=\"undo\">\u000116\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"redo\" disabled=\"\">\u000117\u0002\u003c/button>\u003cbutton class=\"btn export-btn\" data-testid=\"export-button\" data-running=\"false\">\u000118\u0002Export\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"open-settings\">\u000119\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"close-project\">\u000120\u0002\u003c/button>\u003c/header>\u003cdiv class=\"banners\">\u003c/div>\u003cnav class=\"rail\" data-testid=\"rail\" data-more-up=\"false\" data-more-down=\"true\" data-scrollbars=\"off\" data-order=\"media,transcript,text,elements,audio,sfx,transitions,effects,capture,generate,brand,skills,review\" data-hidden=\"\">\u003cbutton class=\"active\" data-testid=\"rail-media\" data-rail=\"media\">\u000121\u0002\u003cspan>Media\u003c/span>\u003c/button>\u003cbutton data-testid=\"rail-transcript\" data-rail=\"transcript\">\u000122\u0002\u003cspan>Transcript\u003c/span>\u003c/button>\u003cbutton data-testid=\"rail-text\" data-rail=\"text\">\u000123\u0002\u003cspan>Text\u003c/span>\u003c/button>\u003cbutton data-testid=\"rail-elements\" data-rail=\"elements\">\u000124\u0002\u003cspan>Elements\u003c/span>\u003c/button>\u003cbutton data-testid=\"rail-audio\" data-rail=\"audio\">\u000125\u0002\u003cspan>Audio\u003c/span>\u003c/button>\u003cbutton data-testid=\"rail-sfx\" data-rail=\"sfx\">\u000126\u0002\u003cspan>Sounds\u003c/span>\u003c/button>\u003cbutton data-testid=\"rail-transitions\" data-rail=\"transitions\">\u000127\u0002\u003cspan>Transitions\u003c/span>\u003c/button>\u003cbutton data-testid=\"rail-effects\" data-rail=\"effects\">\u000128\u0002\u003cspan>Effects\u003c/span>\u003c/button>\u003cbutton data-testid=\"rail-capture\" data-rail=\"capture\">\u000129\u0002\u003cspan>Capture\u003c/span>\u003c/button>\u003cbutton data-testid=\"rail-generate\" data-rail=\"generate\">\u00016\u0002\u003cspan>Generate\u003c/span>\u003c/button>\u003cbutton data-testid=\"rail-brand\" data-rail=\"brand\">\u000130\u0002\u003cspan>Brand\u003c/span>\u003c/button>\u003cbutton data-testid=\"rail-skills\" data-rail=\"skills\">\u000131\u0002\u003cspan>Skills\u003c/span>\u003c/button>\u003cbutton data-testid=\"rail-review\" data-rail=\"review\">\u000132\u0002\u003cspan>Review\u003c/span>\u003c/button>\u003c/nav>\u003caside class=\"library\" data-testid=\"library\">\u003cdiv class=\"lib-head\">Media\u003cbutton class=\"icon-btn\" data-testid=\"import-plus\">\u000133\u0002\u003c/button>\u003c/div>\u003cdiv class=\"lib-section\">\u003cdiv class=\"lib-label media-bar\">\u003cspan>In this project\u003c/span>\u003cspan class=\"media-bar-tools\">\u003cselect class=\"media-sort\" data-testid=\"media-sort\">\u003coption value=\"date\">Date added\u003c/option>\u003coption value=\"name\">Name\u003c/option>\u003coption value=\"duration\">Length\u003c/option>\u003coption value=\"type\">Type\u003c/option>\u003c/select>\u003cbutton class=\"icon-btn active\" data-testid=\"media-view-grid\">\u000134\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"media-view-list\">\u000135\u0002\u003c/button>\u003c/span>\u003c/div>\u003cdiv class=\"grid2\" data-testid=\"media-grid\" data-view=\"grid\" data-sort=\"date\">\u003cdiv class=\"tile\" data-testid=\"media-tile\" data-id=\"m-typing\" data-used=\"true\">\u003cdiv class=\"thumb\">\u000136\u0002\u003cspan class=\"tile-used\" data-testid=\"media-used\">Used\u003c/span>\u003cspan class=\"dur\" data-testid=\"duration\">00:02\u003c/span>\u003cbutton class=\"tile-add\" data-testid=\"add-to-timeline\">\u000133\u0002\u003c/button>\u003cbutton class=\"tile-chat second\" data-testid=\"media-add-to-chat\">\u00012\u0002\u003c/button>\u003cbutton class=\"tile-analyze\" data-testid=\"analyze\">\u000126\u0002\u003c/button>\u003c/div>\u003cdiv class=\"tile-name\" data-testid=\"tile-name\">Keyboard typing\u003c/div>\u003cdiv class=\"tile-sub\" data-testid=\"tile-meta\">Audio\u003c/div>\u003c/div>\u003cdiv class=\"tile\" data-testid=\"media-tile\" data-id=\"m-whoosh\" data-used=\"true\">\u003cdiv class=\"thumb\">\u000136\u0002\u003cspan class=\"tile-used\" data-testid=\"media-used\">Used\u003c/span>\u003cspan class=\"dur\" data-testid=\"duration\">00:00\u003c/span>\u003cbutton class=\"tile-add\" data-testid=\"add-to-timeline\">\u000133\u0002\u003c/button>\u003cbutton class=\"tile-chat second\" data-testid=\"media-add-to-chat\">\u00012\u0002\u003c/button>\u003cbutton class=\"tile-analyze\" data-testid=\"analyze\">\u000126\u0002\u003c/button>\u003c/div>\u003cdiv class=\"tile-name\" data-testid=\"tile-name\">Airy whoosh\u003c/div>\u003cdiv class=\"tile-sub\" data-testid=\"tile-meta\">Audio\u003c/div>\u003c/div>\u003cdiv class=\"tile\" data-testid=\"media-tile\" data-id=\"m-click\" data-used=\"true\">\u003cdiv class=\"thumb\">\u000136\u0002\u003cspan class=\"tile-used\" data-testid=\"media-used\">Used\u003c/span>\u003cspan class=\"dur\" data-testid=\"duration\">00:00\u003c/span>\u003cbutton class=\"tile-add\" data-testid=\"add-to-timeline\">\u000133\u0002\u003c/button>\u003cbutton class=\"tile-chat second\" data-testid=\"media-add-to-chat\">\u00012\u0002\u003c/button>\u003cbutton class=\"tile-analyze\" data-testid=\"analyze\">\u000126\u0002\u003c/button>\u003c/div>\u003cdiv class=\"tile-name\" data-testid=\"tile-name\">Mouse click\u003c/div>\u003cdiv class=\"tile-sub\" data-testid=\"tile-meta\">Audio\u003c/div>\u003c/div>\u003cdiv class=\"tile\" data-testid=\"media-tile\" data-id=\"m-dji-0068\" data-used=\"true\">\u003cdiv class=\"thumb\">\u000121\u0002\u003cspan class=\"tile-used\" data-testid=\"media-used\">Used\u003c/span>\u003cspan class=\"dur\" data-testid=\"duration\">00:22\u003c/span>\u003cbutton class=\"tile-add\" data-testid=\"add-to-timeline\">\u000133\u0002\u003c/button>\u003cbutton class=\"tile-chat\" data-testid=\"media-add-to-chat\">\u00012\u0002\u003c/button>\u003c/div>\u003cdiv class=\"tile-name\" data-testid=\"tile-name\">DJI 0068\u003c/div>\u003cdiv class=\"tile-sub\" data-testid=\"tile-meta\">3840×2160, 50 fps\u003c/div>\u003c/div>\u003cdiv class=\"tile\" data-testid=\"media-tile\" data-id=\"m-dji-0063\" data-used=\"true\">\u003cdiv class=\"thumb\">\u000121\u0002\u003cspan class=\"tile-used\" data-testid=\"media-used\">Used\u003c/span>\u003cspan class=\"dur\" data-testid=\"duration\">00:48\u003c/span>\u003cbutton class=\"tile-add\" data-testid=\"add-to-timeline\">\u000133\u0002\u003c/button>\u003cbutton class=\"tile-chat\" data-testid=\"media-add-to-chat\">\u00012\u0002\u003c/button>\u003c/div>\u003cdiv class=\"tile-name\" data-testid=\"tile-name\">DJI 0063\u003c/div>\u003cdiv class=\"tile-sub\" data-testid=\"tile-meta\">3840×2160, 50 fps\u003c/div>\u003c/div>\u003cdiv class=\"tile\" data-testid=\"media-tile\" data-id=\"m-dji-0055\" data-used=\"true\">\u003cdiv class=\"thumb\">\u000121\u0002\u003cspan class=\"tile-used\" data-testid=\"media-used\">Used\u003c/span>\u003cspan class=\"dur\" data-testid=\"duration\">00:38\u003c/span>\u003cbutton class=\"tile-add\" data-testid=\"add-to-timeline\">\u000133\u0002\u003c/button>\u003cbutton class=\"tile-chat\" data-testid=\"media-add-to-chat\">\u00012\u0002\u003c/button>\u003c/div>\u003cdiv class=\"tile-name\" data-testid=\"tile-name\">DJI 0055\u003c/div>\u003cdiv class=\"tile-sub\" data-testid=\"tile-meta\">3840×2160, 50 fps\u003c/div>\u003c/div>\u003cdiv class=\"tile\" data-testid=\"media-tile\" data-id=\"m-dji-0050\" data-used=\"true\">\u003cdiv class=\"thumb\">\u000121\u0002\u003cspan class=\"tile-used\" data-testid=\"media-used\">Used\u003c/span>\u003cspan class=\"dur\" data-testid=\"duration\">00:31\u003c/span>\u003cbutton class=\"tile-add\" data-testid=\"add-to-timeline\">\u000133\u0002\u003c/button>\u003cbutton class=\"tile-chat\" data-testid=\"media-add-to-chat\">\u00012\u0002\u003c/button>\u003c/div>\u003cdiv class=\"tile-name\" data-testid=\"tile-name\">DJI 0050\u003c/div>\u003cdiv class=\"tile-sub\" data-testid=\"tile-meta\">3840×2160, 50 fps\u003c/div>\u003c/div>\u003cdiv class=\"tile\" data-testid=\"media-tile\" data-id=\"m-music\" data-used=\"true\">\u003cdiv class=\"thumb\">\u000136\u0002\u003cspan class=\"tile-used\" data-testid=\"media-used\">Used\u003c/span>\u003cspan class=\"dur\" data-testid=\"duration\">00:28\u003c/span>\u003cbutton class=\"tile-add\" data-testid=\"add-to-timeline\">\u000133\u0002\u003c/button>\u003cbutton class=\"tile-chat second\" data-testid=\"media-add-to-chat\">\u00012\u0002\u003c/button>\u003cbutton class=\"tile-analyze\" data-testid=\"analyze\">\u000126\u0002\u003c/button>\u003c/div>\u003cdiv class=\"tile-name\" data-testid=\"tile-name\">electro-dreams.mp3\u003c/div>\u003cdiv class=\"tile-sub\" data-testid=\"tile-meta\">Audio\u003c/div>\u003c/div>\u003c/div>\u003c/div>\u003c/aside>\u003cmain class=\"stage\" data-testid=\"stage\">\u003cdiv class=\"stage-canvas\" data-testid=\"stage-canvas\" data-zoom=\"fit\">\u003cdiv class=\"frame\" data-testid=\"preview-frame\" data-frame=\"0\" data-playing=\"false\" style=\"width: 414px; height: 518px; background: rgb(0, 0, 0);\">\u003c/div>\u003c/div>\u003cdiv class=\"transport\">\u003cspan class=\"timecode\" data-testid=\"timecode\">00:00:00:00\u003cspan class=\"tc-end\"> / 00:00:28:00\u003c/span>\u003c/span>\u003cdiv class=\"transport-mid\">\u003cbutton class=\"icon-btn tp-jump\" data-testid=\"to-start\" disabled=\"\">\u000137\u0002\u003c/button>\u003cbutton class=\"icon-btn tp-step\" data-testid=\"step-back\" disabled=\"\">\u000138\u0002\u003c/button>\u003cbutton class=\"icon-btn play\" data-testid=\"play\">\u000139\u0002\u003c/button>\u003cbutton class=\"icon-btn tp-step\" data-testid=\"step-forward\">\u000140\u0002\u003c/button>\u003cbutton class=\"icon-btn tp-jump\" data-testid=\"to-end\">\u000141\u0002\u003c/button>\u003c/div>\u003cspan class=\"muted small\" data-testid=\"canvas-info\">1080×1350\u003cspan class=\"canvas-fps\">, 60 fps\u003c/span>\u003c/span>\u003cselect class=\"zoom-select\" data-testid=\"preview-zoom\">\u003coption value=\"fit\">Fit\u003c/option>\u003coption value=\"0.5\">50%\u003c/option>\u003coption value=\"1\">100%\u003c/option>\u003coption value=\"2\">200%\u003c/option>\u003c/select>\u003cbutton class=\"icon-btn tp-region\" data-testid=\"preview-region\">\u000142\u0002\u003c/button>\u003cbutton class=\"icon-btn tp-hand\" data-testid=\"preview-hand\">\u000143\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"preview-fullscreen\">\u000144\u0002\u003c/button>\u003c/div>\u003c/main>\u003caside class=\"side\">\u003cdiv class=\"tabs\">\u003cbutton data-testid=\"tab-inspector\">Inspector\u003c/button>\u003cbutton class=\"active\" data-testid=\"tab-agent\">Agent\u003c/button>\u003cbutton data-testid=\"tab-history\">History\u003c/button>\u003c/div>\u003cdiv class=\"side-body\">\u003cdiv class=\"agent\" data-testid=\"agent-panel\">\u003cdiv class=\"plan-strip agent-strip\" data-testid=\"agent-strip\">\u003cbutton class=\"icon-btn agent-new-chat\" data-testid=\"agent-new-chat\">\u000145\u0002\u003c/button>\u003cbutton class=\"icon-btn agent-compact\" data-testid=\"agent-compact\">\u000146\u0002\u003c/button>\u003cbutton class=\"icon-btn agent-add\" data-testid=\"agent-add\">\u000133\u0002\u003c/button>\u003cspan class=\"spacer\">\u003c/span>\u003cdiv class=\"plan-chip-wrap\" data-testid=\"agent-plan\">\u003cbutton class=\"plan-chip-btn\" data-testid=\"plan-chip\">\u000147\u0002Plan\u003cspan class=\"plan-state approved\">Planned\u003c/span>\u003c/button>\u003c/div>\u003c/div>\u003cdiv class=\"agent-thread\" data-testid=\"agent-thread\">\u003cdiv class=\"turn-wrap\" data-testid=\"agent-turn\" data-turn=\"turn-1\" data-status=\"done\" data-undo=\"available\">\u003cdiv class=\"msg-user\" data-testid=\"agent-prompt\">Make a 28 s launch film for Uncut on the Electro Dreams beat, the drone clips as the film being edited.\u003c/div>\u003cdiv class=\"turn done\" data-testid=\"agent-stream\">\u003cdiv class=\"worklog\">\u003cdiv class=\"step\" data-testid=\"agent-step\" data-status=\"done\" data-tool=\"graphic_write\">\u000115\u0002\u003cspan class=\"grow\">Wrote graphic film.html\u003c/span>\u003c/div>\u003c/div>\u003cdiv class=\"edit-row\" data-testid=\"agent-edit-row\">\u003cdiv class=\"step edit-step\" data-testid=\"agent-step\" data-status=\"done\" data-tool=\"edit\">\u000148\u0002\u003cspan class=\"grow\">Placed the clips on Main\u003c/span>\u000149\u0002\u003c/div>\u003c/div>\u003cdiv class=\"card-item critic-row open\" data-testid=\"agent-card\" data-type=\"review\" data-status=\"passed\" data-passed=\"true\">\u003cbutton class=\"card-head critic-head\">\u003cspan class=\"critic-icon passed\">\u00015\u0002\u003c/span>\u003cspan class=\"critic-text\">\u003cspan class=\"critic-title\">\u003cspan class=\"critic-name\">Critic, round 2\u003c/span>\u003cspan class=\"card-outcome critic-status passed\" data-testid=\"critic-status\">Passed\u003c/span>\u003c/span>\u003c/span>\u000150\u0002\u003c/button>\u003cdiv class=\"critic-verdict passed\" data-testid=\"agent-review-verdict\" data-turned=\"false\">\u003cspan class=\"critic-verdict-title\">Passed on round 2\u003c/span>\u003c/div>\u003cdiv class=\"review-by small muted\" data-testid=\"agent-review-by\" data-by=\"critic\">Independent critic\u003c/div>\u003cdiv class=\"scores\" data-testid=\"agent-review-scores\">\u003cdiv class=\"score ok required\" data-testid=\"agent-review-score\" data-score=\"hook\" data-value=\"9\" data-applies=\"required\">\u003cspan class=\"score-name\">Hook in 2 s\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 90%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">9\u003c/span>\u003c/div>\u003cdiv class=\"score ok required\" data-testid=\"agent-review-score\" data-score=\"readability\" data-value=\"8\" data-applies=\"required\">\u003cspan class=\"score-name\">Phone readability\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 80%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">8\u003c/span>\u003c/div>\u003cdiv class=\"score ok required\" data-testid=\"agent-review-score\" data-score=\"motion\" data-value=\"9\" data-applies=\"required\">\u003cspan class=\"score-name\">Motion\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 90%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">9\u003c/span>\u003c/div>\u003cdiv class=\"score ok optional\" data-testid=\"agent-review-score\" data-score=\"variety\" data-value=\"8\" data-applies=\"optional\">\u003cspan class=\"score-name\">Variety\u003cspan class=\"muted\"> (optional)\u003c/span>\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 80%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">8\u003c/span>\u003c/div>\u003cdiv class=\"score ok required\" data-testid=\"agent-review-score\" data-score=\"sound\" data-value=\"9\" data-applies=\"required\">\u003cspan class=\"score-name\">Sound sync\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 90%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">9\u003c/span>\u003c/div>\u003cdiv class=\"score ok optional\" data-testid=\"agent-review-score\" data-score=\"brand\" data-value=\"9\" data-applies=\"optional\">\u003cspan class=\"score-name\">Brand\u003cspan class=\"muted\"> (optional)\u003c/span>\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 90%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">9\u003c/span>\u003c/div>\u003c/div>\u003c/div>\u003cdiv class=\"reply\" data-testid=\"agent-reply\">\u003cp>The film is built on the Electro Dreams beat: it opens on the claim, types your prompt, builds the timeline, floods the preview on the drop and ends on the export.\u003c/p>\u003cbutton type=\"button\" class=\"icon-btn copy-btn reply-copy\" data-testid=\"agent-copy\">\u000151\u0002\u003c/button>\u003c/div>\u003c/div>\u003cdiv class=\"turn-foot\">\u003cdiv class=\"turn-edits\" data-testid=\"agent-edits\">\u003cbutton class=\"turn-edits-label\" data-testid=\"agent-edits-toggle\">\u000148\u00022 edits\u003c/button>\u003cdiv class=\"sr-only\">\u003cdiv class=\"turn-edits-list\">\u003cdiv class=\"turn-edit\" data-testid=\"agent-edit\">\u003cdiv class=\"turn-edit-summary\">Placed the clips on Main\u003c/div>\u003cdiv class=\"turn-edit-line\">Added DJI 0055\u003c/div>\u003cdiv class=\"turn-edit-line\">Added DJI 0063\u003c/div>\u003cdiv class=\"turn-edit-line\">Added DJI 0068\u003c/div>\u003cdiv class=\"turn-edit-line\">Added DJI 0050\u003c/div>\u003c/div>\u003cdiv class=\"turn-edit\" data-testid=\"agent-edit\">\u003cdiv class=\"turn-edit-summary\">Added sound effects\u003c/div>\u003cdiv class=\"turn-edit-line\">Added Keyboard typing\u003c/div>\u003cdiv class=\"turn-edit-line\">Added Mouse click\u003c/div>\u003c/div>\u003c/div>\u003c/div>\u003c/div>\u003cspan class=\"turn-status\">Claude Code\u003c/span>\u003cspan class=\"spacer\">\u003c/span>\u003cbutton class=\"link-btn\" data-testid=\"agent-undo-turn\" data-turn=\"turn-1\">\u000116\u0002Undo\u003cspan class=\"undo-word\"> turn\u003c/span>\u003c/button>\u003c/div>\u003c/div>\u003c/div>\u003cbutton class=\"agent-latest\" data-testid=\"agent-latest\">\u000150\u0002Latest\u003c/button>\u003cdiv class=\"composer\" data-testid=\"composer\">\u003cdiv class=\"composer-ctx\" data-testid=\"agent-context\">\u00010\u0002\u003cspan class=\"ellipsis\">Playhead 00:00:00:00\u003c/span>\u003c/div>\u003cdiv class=\"composer-box\">\u003cdiv class=\"composer-hl\">​\u003c/div>\u003ctextarea id=\"agent-input\" data-testid=\"agent-input\" rows=\"3\" placeholder=\"Ask for an edit; @ to point at media or a clip, / for a skill or a template\">\u003c/textarea>\u003c/div>\u003cdiv class=\"composer-foot\">\u003cbutton class=\"icon-btn composer-at\" data-testid=\"agent-attach\">\u00011\u0002\u003c/button>\u003cbutton class=\"icon-btn composer-at\" data-testid=\"agent-at\">\u00012\u0002\u003c/button>\u003cdiv class=\"composer-choices\">\u003cbutton class=\"choice provider\" data-testid=\"agent-provider\" data-provider=\"claude\">\u003cspan class=\"provider-mark sm\" data-testid=\"provider-mark\" data-provider=\"claude\">\u00013\u0002\u003c/span>\u003c/button>\u003cbutton class=\"choice model\" data-testid=\"agent-model\" data-model=\"\">\u003cspan class=\"provider-wordmark\" data-testid=\"provider-wordmark\" data-provider=\"claude\">Claude\u003c/span>\u003cspan class=\"choice-label\">Default\u003c/span>\u00014\u0002\u003c/button>\u003cbutton class=\"choice\" data-testid=\"agent-effort\" data-effort=\"\">\u00015\u0002\u003cspan class=\"choice-label\">Auto\u003c/span>\u003c/button>\u003cbutton class=\"choice\" data-testid=\"agent-access\" data-access=\"auto\">\u00016\u0002\u003cspan class=\"choice-label\">Auto\u003c/span>\u003c/button>\u003c/div>\u003cspan class=\"composer-spacer\">\u003c/span>\u003cbutton class=\"send\" data-testid=\"agent-send\" disabled=\"\">\u00017\u0002\u003c/button>\u003c/div>\u003c/div>\u003c/div>\u003c/div>\u003c/aside>\u003csection class=\"bottom\">\u003cdiv class=\"bottom-toolbar\">\u003cdiv class=\"seg\" data-testid=\"bottom-tabs\">\u003cbutton class=\"active\" data-testid=\"bottom-timeline\">Timeline\u003c/button>\u003cbutton data-testid=\"bottom-mixer\">Mixer\u003c/button>\u003c/div>\u003cspan class=\"muted small\">5 tracks\u003c/span>\u003cdiv class=\"toolbar-spacer\">\u003c/div>\u003cdiv class=\"tool-picker\" data-testid=\"tool-picker\">\u003cbutton class=\"icon-btn on\" data-testid=\"tool-select\">\u00010\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"tool-blade\">\u000152\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"tool-hand\">\u000143\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"tool-slip\">\u000153\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"tool-roll\">\u000154\u0002\u003c/button>\u003c/div>\u003cdiv class=\"toolbar-sep\">\u003c/div>\u003cbutton class=\"icon-btn\" data-testid=\"split\">\u000155\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"delete-item\" disabled=\"\">\u000156\u0002\u003c/button>\u003cbutton class=\"icon-btn on\" data-testid=\"snap-toggle\">\u000157\u0002\u003c/button>\u003cbutton class=\"icon-btn on\" data-testid=\"skim-toggle\">\u000158\u0002\u003c/button>\u003cbutton class=\"icon-btn on\" data-testid=\"link-overlays\">\u000159\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"follow-agent\">\u000160\u0002\u003c/button>\u003cdiv class=\"toolbar-sep\">\u003c/div>\u003cdiv class=\"seg lane-sizes\" data-testid=\"lane-sizes\">\u003cbutton data-testid=\"lane-size-small\">S\u003c/button>\u003cbutton class=\"active\" data-testid=\"lane-size-medium\">M\u003c/button>\u003cbutton data-testid=\"lane-size-large\">L\u003c/button>\u003c/div>\u003cbutton class=\"icon-btn\" data-testid=\"zoom-out\">\u000161\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"zoom-in\">\u000162\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"zoom-fit\">\u000163\u0002\u003c/button>\u003c/div>\u003cdiv class=\"bottom-body\">\u003cdiv class=\"tl\" data-testid=\"timeline\" data-ppf=\"1.000595238095238\" data-zoom=\"1\" style=\"--tl-view-h: 216px;\">\u003cdiv class=\"tl-heads\" data-testid=\"track-heads\">\u003cdiv class=\"tl-corner\">\u003c/div>\u003cdiv class=\"tl-head\" data-testid=\"track\" data-id=\"t-text\" data-code=\"V3\" data-name=\"Text\" data-kind=\"text\" style=\"height: 40px;\">\u003cdiv class=\"name\">\u003cspan class=\"code\" data-testid=\"track-code\">V3\u003c/span>\u003cspan class=\"ellipsis\" data-testid=\"track-name\">Text\u003c/span>\u003c/div>\u003cbutton class=\"icon-btn\" data-testid=\"track-hide\">\u000164\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"track-lock\">\u000165\u0002\u003c/button>\u003cdiv class=\"tl-resize\" data-testid=\"track-resize\">\u003c/div>\u003c/div>\u003cdiv class=\"tl-head\" data-testid=\"track\" data-id=\"t-gfx\" data-code=\"V2\" data-name=\"Graphics\" data-kind=\"video\" style=\"height: 40px;\">\u003cdiv class=\"name\">\u003cspan class=\"code\" data-testid=\"track-code\">V2\u003c/span>\u003cspan class=\"ellipsis\" data-testid=\"track-name\">Graphics\u003c/span>\u003c/div>\u003cbutton class=\"icon-btn\" data-testid=\"track-hide\">\u000164\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"track-lock\">\u000165\u0002\u003c/button>\u003cdiv class=\"tl-resize\" data-testid=\"track-resize\">\u003c/div>\u003c/div>\u003cdiv class=\"tl-head main\" data-testid=\"track\" data-id=\"t-main\" data-code=\"V1\" data-name=\"Main\" data-kind=\"video\" data-main=\"true\" style=\"height: 52px;\">\u003cdiv class=\"name\">\u003cspan class=\"code\" data-testid=\"track-code\">V1\u003c/span>\u003c/div>\u003cbutton class=\"icon-btn\" data-testid=\"track-hide\">\u000164\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"track-lock\">\u000165\u0002\u003c/button>\u003cdiv class=\"tl-resize\" data-testid=\"track-resize\">\u003c/div>\u003c/div>\u003cdiv class=\"tl-head\" data-testid=\"track\" data-id=\"t-music\" data-code=\"A1\" data-name=\"Audio\" data-kind=\"audio\" style=\"height: 64px;\">\u003cdiv class=\"name\">\u003cspan class=\"code\" data-testid=\"track-code\">A1\u003c/span>\u003c/div>\u003cdiv class=\"track-volume\">\u003cbutton class=\"icon-btn\" data-testid=\"track-volume\">\u000166\u0002\u003c/button>\u003c/div>\u003cbutton class=\"icon-btn\" data-testid=\"track-mute\">\u000167\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"track-lock\">\u000165\u0002\u003c/button>\u003cdiv class=\"tl-resize\" data-testid=\"track-resize\">\u003c/div>\u003c/div>\u003cdiv class=\"tl-head\" data-testid=\"track\" data-id=\"t-sfx\" data-code=\"A2\" data-name=\"Sound effects\" data-kind=\"audio\" style=\"height: 64px;\">\u003cdiv class=\"name\">\u003cspan class=\"code\" data-testid=\"track-code\">A2\u003c/span>\u003cspan class=\"ellipsis\" data-testid=\"track-name\">Sound effects\u003c/span>\u003c/div>\u003cdiv class=\"track-volume\">\u003cbutton class=\"icon-btn\" data-testid=\"track-volume\">\u000166\u0002\u003c/button>\u003c/div>\u003cbutton class=\"icon-btn\" data-testid=\"track-mute\">\u000167\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"track-lock\">\u000165\u0002\u003c/button>\u003cdiv class=\"tl-resize\" data-testid=\"track-resize\">\u003c/div>\u003c/div>\u003c/div>\u003cdiv class=\"tl-lanes tool-select\" data-testid=\"lanes\" data-tool=\"select\" style=\"width: 1881px;\">\u003cdiv class=\"tl-ruler\" data-testid=\"ruler\">\u003cdiv class=\"tick\" style=\"left: 0px;\">\u003cspan>0s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 120.071px;\">\u003cspan>2s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 240.143px;\">\u003cspan>4s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 360.214px;\">\u003cspan>6s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 480.286px;\">\u003cspan>8s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 600.357px;\">\u003cspan>10s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 720.429px;\">\u003cspan>12s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 840.5px;\">\u003cspan>14s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 960.571px;\">\u003cspan>16s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 1080.64px;\">\u003cspan>18s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 1200.71px;\">\u003cspan>20s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 1320.79px;\">\u003cspan>22s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 1440.86px;\">\u003cspan>24s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 1560.93px;\">\u003cspan>26s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 1681px;\">\u003cspan>28s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 1801.07px;\">\u003cspan>30s\u003c/span>\u003c/div>\u003cdiv class=\"playhead\" data-testid=\"playhead\" data-frame=\"0\" style=\"left: 0px;\">\u003cdiv class=\"playhead-handle\">\u003c/div>\u003c/div>\u003c/div>\u003cdiv class=\"tl-lane\" data-testid=\"lane\" data-track=\"t-text\" data-code=\"V3\" style=\"height: 40px; --lane-h: 40px;\">\u003cdiv class=\"clip text\" data-type=\"text\" data-testid=\"timeline-item\" data-item=\"title\" data-start=\"30\" data-duration=\"330\" style=\"left: 30.0179px; width: 328.196px;\">\u003cspan class=\"nm\">Edit videos by talking\u003c/span>\u003cspan class=\"meta\">5.5s\u003c/span>\u003cdiv class=\"edge start\" data-edge=\"start\" data-testid=\"trim-start\">\u003c/div>\u003cdiv class=\"edge end\" data-edge=\"end\" data-testid=\"trim-end\">\u003c/div>\u003c/div>\u003c/div>\u003cdiv class=\"tl-lane\" data-testid=\"lane\" data-track=\"t-gfx\" data-code=\"V2\" style=\"height: 40px; --lane-h: 40px;\">\u003cdiv class=\"clip graphic\" data-type=\"graphic\" data-testid=\"timeline-item\" data-item=\"end\" data-start=\"1320\" data-duration=\"360\" style=\"left: 1320.79px; width: 358.214px;\">\u003cspan class=\"nm\">End card\u003c/span>\u003cspan class=\"el-note\" data-testid=\"elements-none\">One block\u003c/span>\u003cspan class=\"meta\">6.0s\u003c/span>\u003cdiv class=\"edge start\" data-edge=\"start\" data-testid=\"trim-start\">\u003c/div>\u003cdiv class=\"edge end\" data-edge=\"end\" data-testid=\"trim-end\">\u003c/div>\u003c/div>\u003c/div>\u003cdiv class=\"tl-lane main\" data-testid=\"lane\" data-track=\"t-main\" data-code=\"V1\" style=\"height: 52px; --lane-h: 52px;\">\u003cdiv class=\"clip video\" data-type=\"clip\" data-testid=\"timeline-item\" data-item=\"c1\" data-start=\"0\" data-duration=\"420\" style=\"left: 0px; width: 418.25px;\">\u003cdiv class=\"strip filmstrip\" data-testid=\"filmstrip\" data-media=\"m-dji-0055\" data-ready=\"false\">\u003c/div>\u003cspan class=\"nm\">DJI 0055\u003c/span>\u003cspan class=\"meta\">7.0s\u003c/span>\u003cdiv class=\"edge start\" data-edge=\"start\" data-testid=\"trim-start\">\u003c/div>\u003cdiv class=\"edge end\" data-edge=\"end\" data-testid=\"trim-end\">\u003c/div>\u003c/div>\u003cdiv class=\"clip video\" data-type=\"clip\" data-testid=\"timeline-item\" data-item=\"c2\" data-start=\"420\" data-duration=\"420\" style=\"left: 420.25px; width: 418.25px;\">\u003cdiv class=\"strip filmstrip\" data-testid=\"filmstrip\" data-media=\"m-dji-0063\" data-ready=\"false\">\u003c/div>\u003cspan class=\"nm\">DJI 0063\u003c/span>\u003cspan class=\"meta\">7.0s\u003c/span>\u003cdiv class=\"edge start\" data-edge=\"start\" data-testid=\"trim-start\">\u003c/div>\u003cdiv class=\"edge end\" data-edge=\"end\" data-testid=\"trim-end\">\u003c/div>\u003c/div>\u003cdiv class=\"clip video\" data-type=\"clip\" data-testid=\"timeline-item\" data-item=\"c3\" data-start=\"840\" data-duration=\"360\" style=\"left: 840.5px; width: 358.214px;\">\u003cdiv class=\"strip filmstrip\" data-testid=\"filmstrip\" data-media=\"m-dji-0068\" data-ready=\"false\">\u003c/div>\u003cspan class=\"nm\">DJI 0068\u003c/span>\u003cspan class=\"meta\">6.0s\u003c/span>\u003cdiv class=\"edge start\" data-edge=\"start\" data-testid=\"trim-start\">\u003c/div>\u003cdiv class=\"edge end\" data-edge=\"end\" data-testid=\"trim-end\">\u003c/div>\u003c/div>\u003cdiv class=\"clip video\" data-type=\"clip\" data-testid=\"timeline-item\" data-item=\"c4\" data-start=\"1200\" data-duration=\"480\" style=\"left: 1200.71px; width: 478.286px;\">\u003cdiv class=\"strip filmstrip\" data-testid=\"filmstrip\" data-media=\"m-dji-0050\" data-ready=\"false\">\u003c/div>\u003cspan class=\"nm\">DJI 0050\u003c/span>\u003cspan class=\"meta\">8.0s\u003c/span>\u003cdiv class=\"edge start\" data-edge=\"start\" data-testid=\"trim-start\">\u003c/div>\u003cdiv class=\"edge end\" data-edge=\"end\" data-testid=\"trim-end\">\u003c/div>\u003c/div>\u003cdiv class=\"cut-point\" data-testid=\"cut-point\" data-item=\"c2\" data-frame=\"420\" style=\"left: 420.25px;\">\u003c/div>\u003cdiv class=\"cut-point\" data-testid=\"cut-point\" data-item=\"c3\" data-frame=\"840\" style=\"left: 840.5px;\">\u003c/div>\u003cdiv class=\"cut-point\" data-testid=\"cut-point\" data-item=\"c4\" data-frame=\"1200\" style=\"left: 1200.71px;\">\u003c/div>\u003c/div>\u003cdiv class=\"tl-lane\" data-testid=\"lane\" data-track=\"t-music\" data-code=\"A1\" style=\"height: 64px; --lane-h: 64px;\">\u003cdiv class=\"clip audio\" data-type=\"audio\" data-testid=\"timeline-item\" data-item=\"music\" data-start=\"0\" data-duration=\"1680\" style=\"left: 0px; width: 1679px;\">\u003cimg class=\"wave\" style=\";width:1677px;height:53px\" src=\"\u000168\u0002\">\u000169\u0002\u003cspan class=\"nm\">electro-dreams.mp3\u003c/span>\u003cspan class=\"meta\">28.0s\u003c/span>\u003cdiv class=\"edge start\" data-edge=\"start\" data-testid=\"trim-start\">\u003c/div>\u003cdiv class=\"edge end\" data-edge=\"end\" data-testid=\"trim-end\">\u003c/div>\u003cdiv class=\"fade-handle in\" data-fade=\"in\" data-testid=\"fade-in-handle\" style=\"left: 13px;\">\u003c/div>\u003cdiv class=\"fade-handle out\" data-fade=\"out\" data-testid=\"fade-out-handle\" style=\"right: 13px;\">\u003c/div>\u003c/div>\u003c/div>\u003cdiv class=\"tl-lane\" data-testid=\"lane\" data-track=\"t-sfx\" data-code=\"A2\" style=\"height: 64px; --lane-h: 64px;\">\u003cdiv class=\"clip audio\" data-type=\"audio\" data-testid=\"timeline-item\" data-item=\"sx1\" data-start=\"150\" data-duration=\"174\" style=\"left: 150.089px; width: 172.104px;\">\u003cimg class=\"wave\" style=\";width:170.09375px;height:53px\" src=\"\u000170\u0002\">\u000171\u0002\u003cspan class=\"nm\">Keyboard typing\u003c/span>\u003cspan class=\"meta\">2.9s\u003c/span>\u003cdiv class=\"edge start\" data-edge=\"start\" data-testid=\"trim-start\">\u003c/div>\u003cdiv class=\"edge end\" data-edge=\"end\" data-testid=\"trim-end\">\u003c/div>\u003cdiv class=\"fade-handle in\" data-fade=\"in\" data-testid=\"fade-in-handle\" style=\"left: 13px;\">\u003c/div>\u003cdiv class=\"fade-handle out\" data-fade=\"out\" data-testid=\"fade-out-handle\" style=\"right: 13px;\">\u003c/div>\u003c/div>\u003cdiv class=\"clip audio\" data-type=\"audio\" data-testid=\"timeline-item\" data-item=\"sx2\" data-start=\"360\" data-duration=\"18\" style=\"left: 360.214px; width: 16.0107px;\">\u003cimg class=\"wave\" style=\";width:14px;height:53px\" src=\"\u000170\u0002\">\u000172\u0002\u003cspan class=\"nm\">Mouse click\u003c/span>\u003cspan class=\"meta\">0.3s\u003c/span>\u003cdiv class=\"edge start\" data-edge=\"start\" data-testid=\"trim-start\">\u003c/div>\u003cdiv class=\"edge end\" data-edge=\"end\" data-testid=\"trim-end\">\u003c/div>\u003cdiv class=\"fade-handle in\" data-fade=\"in\" data-testid=\"fade-in-handle\" style=\"left: 3.01071px;\">\u003c/div>\u003cdiv class=\"fade-handle out\" data-fade=\"out\" data-testid=\"fade-out-handle\" style=\"right: 3.01071px;\">\u003c/div>\u003c/div>\u003cdiv class=\"clip audio\" data-type=\"audio\" data-testid=\"timeline-item\" data-item=\"sx3\" data-start=\"696\" data-duration=\"48\" style=\"left: 696.414px; width: 46.0286px;\">\u003cimg class=\"wave\" style=\";width:44.015625px;height:53px\" src=\"\u000170\u0002\">\u000173\u0002\u003cspan class=\"nm\">Airy whoosh\u003c/span>\u003cspan class=\"meta\">0.8s\u003c/span>\u003cdiv class=\"edge start\" data-edge=\"start\" data-testid=\"trim-start\">\u003c/div>\u003cdiv class=\"edge end\" data-edge=\"end\" data-testid=\"trim-end\">\u003c/div>\u003cdiv class=\"fade-handle in\" data-fade=\"in\" data-testid=\"fade-in-handle\" style=\"left: 13px;\">\u003c/div>\u003cdiv class=\"fade-handle out\" data-fade=\"out\" data-testid=\"fade-out-handle\" style=\"right: 13px;\">\u003c/div>\u003c/div>\u003cdiv class=\"clip audio\" data-type=\"audio\" data-testid=\"timeline-item\" data-item=\"sx4\" data-start=\"1230\" data-duration=\"18\" style=\"left: 1230.73px; width: 16.0107px;\">\u003cimg class=\"wave\" style=\";width:14px;height:53px\" src=\"\u000170\u0002\">\u000172\u0002\u003cspan class=\"nm\">Mouse click\u003c/span>\u003cspan class=\"meta\">0.3s\u003c/span>\u003cdiv class=\"edge start\" data-edge=\"start\" data-testid=\"trim-start\">\u003c/div>\u003cdiv class=\"edge end\" data-edge=\"end\" data-testid=\"trim-end\">\u003c/div>\u003cdiv class=\"fade-handle in\" data-fade=\"in\" data-testid=\"fade-in-handle\" style=\"left: 3.01071px;\">\u003c/div>\u003cdiv class=\"fade-handle out\" data-fade=\"out\" data-testid=\"fade-out-handle\" style=\"right: 3.01071px;\">\u003c/div>\u003c/div>\u003c/div>\u003c/div>\u003c/div>\u003c/div>\u003c/section>\u003cdiv class=\"resizer v resizer-lib\" data-testid=\"resize-lib\">\u003c/div>\u003cdiv class=\"resizer v resizer-side\" data-testid=\"resize-side\">\u003c/div>\u003cdiv class=\"resizer h resizer-bottom\" data-testid=\"resize-bottom\">\u003c/div>\u003cdiv class=\"agent-cursors\" data-testid=\"agent-cursors\">\u003c/div>\u003c/div>","width":1920,"height":900,"ancestors":[],"backdrop":"rgb(10, 10, 10)","radius":"0px"},"topbar":{"html":"\u003cheader class=\"topbar\">\u003cdiv class=\"wordmark\" data-testid=\"wordmark\" data-busy=\"false\">\u003cspan class=\"brand wordmark-name\">\u000110\u0002\u003cspan class=\"wordmark-text\" data-testid=\"wordmark-text\">Uncut\u003c/span>\u003c/span>\u003cspan class=\"wordmark-slash\">\u003c/span>\u003cdiv class=\"project-title\" data-testid=\"project-title\">Launch film\u003c/div>\u003c/div>\u003cdiv class=\"topbar-spacer\">\u003c/div>\u003cdiv class=\"layout-toggles\">\u003cbutton class=\"icon-btn\" data-testid=\"toggle-lib\">\u000111\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"toggle-bottom\">\u000112\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"toggle-side\">\u000113\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"toggle-focus\">\u000114\u0002\u003c/button>\u003c/div>\u003cdiv class=\"saved\" data-testid=\"saved\">\u000115\u0002Saved\u003c/div>\u003cbutton class=\"icon-btn\" data-testid=\"undo\">\u000116\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"redo\" disabled=\"\">\u000117\u0002\u003c/button>\u003cbutton class=\"btn export-btn\" data-testid=\"export-button\" data-running=\"false\">\u000118\u0002Export\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"open-settings\">\u000119\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"close-project\">\u000120\u0002\u003c/button>\u003c/header>","width":1920,"height":40,"ancestors":[{"tag":"div","cls":"app","attrs":{},"vars":"--side-col:clamp(240px, 440px, 40vw)"}],"backdrop":"rgb(10, 10, 10)","radius":"0px"},"agent":{"html":"\u003caside class=\"side\">\u003cdiv class=\"tabs\">\u003cbutton data-testid=\"tab-inspector\">Inspector\u003c/button>\u003cbutton class=\"active\" data-testid=\"tab-agent\">Agent\u003c/button>\u003cbutton data-testid=\"tab-history\">History\u003c/button>\u003c/div>\u003cdiv class=\"side-body\">\u003cdiv class=\"agent\" data-testid=\"agent-panel\">\u003cdiv class=\"plan-strip agent-strip\" data-testid=\"agent-strip\">\u003cbutton class=\"icon-btn agent-new-chat\" data-testid=\"agent-new-chat\">\u000145\u0002\u003c/button>\u003cbutton class=\"icon-btn agent-compact\" data-testid=\"agent-compact\">\u000146\u0002\u003c/button>\u003cbutton class=\"icon-btn agent-add\" data-testid=\"agent-add\">\u000133\u0002\u003c/button>\u003cspan class=\"spacer\">\u003c/span>\u003cdiv class=\"plan-chip-wrap\" data-testid=\"agent-plan\">\u003cbutton class=\"plan-chip-btn\" data-testid=\"plan-chip\">\u000147\u0002Plan\u003cspan class=\"plan-state approved\">Planned\u003c/span>\u003c/button>\u003c/div>\u003c/div>\u003cdiv class=\"agent-thread\" data-testid=\"agent-thread\">\u003cdiv class=\"turn-wrap\" data-testid=\"agent-turn\" data-turn=\"turn-1\" data-status=\"done\" data-undo=\"available\">\u003cdiv class=\"msg-user\" data-testid=\"agent-prompt\">Make a 28 s launch film for Uncut on the Electro Dreams beat, the drone clips as the film being edited.\u003c/div>\u003cdiv class=\"turn done\" data-testid=\"agent-stream\">\u003cdiv class=\"worklog\">\u003cdiv class=\"step\" data-testid=\"agent-step\" data-status=\"done\" data-tool=\"graphic_write\">\u000115\u0002\u003cspan class=\"grow\">Wrote graphic film.html\u003c/span>\u003c/div>\u003c/div>\u003cdiv class=\"edit-row\" data-testid=\"agent-edit-row\">\u003cdiv class=\"step edit-step\" data-testid=\"agent-step\" data-status=\"done\" data-tool=\"edit\">\u000148\u0002\u003cspan class=\"grow\">Placed the clips on Main\u003c/span>\u000149\u0002\u003c/div>\u003c/div>\u003cdiv class=\"card-item critic-row open\" data-testid=\"agent-card\" data-type=\"review\" data-status=\"passed\" data-passed=\"true\">\u003cbutton class=\"card-head critic-head\">\u003cspan class=\"critic-icon passed\">\u00015\u0002\u003c/span>\u003cspan class=\"critic-text\">\u003cspan class=\"critic-title\">\u003cspan class=\"critic-name\">Critic, round 2\u003c/span>\u003cspan class=\"card-outcome critic-status passed\" data-testid=\"critic-status\">Passed\u003c/span>\u003c/span>\u003c/span>\u000150\u0002\u003c/button>\u003cdiv class=\"critic-verdict passed\" data-testid=\"agent-review-verdict\" data-turned=\"false\">\u003cspan class=\"critic-verdict-title\">Passed on round 2\u003c/span>\u003c/div>\u003cdiv class=\"review-by small muted\" data-testid=\"agent-review-by\" data-by=\"critic\">Independent critic\u003c/div>\u003cdiv class=\"scores\" data-testid=\"agent-review-scores\">\u003cdiv class=\"score ok required\" data-testid=\"agent-review-score\" data-score=\"hook\" data-value=\"9\" data-applies=\"required\">\u003cspan class=\"score-name\">Hook in 2 s\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 90%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">9\u003c/span>\u003c/div>\u003cdiv class=\"score ok required\" data-testid=\"agent-review-score\" data-score=\"readability\" data-value=\"8\" data-applies=\"required\">\u003cspan class=\"score-name\">Phone readability\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 80%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">8\u003c/span>\u003c/div>\u003cdiv class=\"score ok required\" data-testid=\"agent-review-score\" data-score=\"motion\" data-value=\"9\" data-applies=\"required\">\u003cspan class=\"score-name\">Motion\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 90%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">9\u003c/span>\u003c/div>\u003cdiv class=\"score ok optional\" data-testid=\"agent-review-score\" data-score=\"variety\" data-value=\"8\" data-applies=\"optional\">\u003cspan class=\"score-name\">Variety\u003cspan class=\"muted\"> (optional)\u003c/span>\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 80%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">8\u003c/span>\u003c/div>\u003cdiv class=\"score ok required\" data-testid=\"agent-review-score\" data-score=\"sound\" data-value=\"9\" data-applies=\"required\">\u003cspan class=\"score-name\">Sound sync\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 90%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">9\u003c/span>\u003c/div>\u003cdiv class=\"score ok optional\" data-testid=\"agent-review-score\" data-score=\"brand\" data-value=\"9\" data-applies=\"optional\">\u003cspan class=\"score-name\">Brand\u003cspan class=\"muted\"> (optional)\u003c/span>\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 90%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">9\u003c/span>\u003c/div>\u003c/div>\u003c/div>\u003cdiv class=\"reply\" data-testid=\"agent-reply\">\u003cp>The film is built on the Electro Dreams beat: it opens on the claim, types your prompt, builds the timeline, floods the preview on the drop and ends on the export.\u003c/p>\u003cbutton type=\"button\" class=\"icon-btn copy-btn reply-copy\" data-testid=\"agent-copy\">\u000151\u0002\u003c/button>\u003c/div>\u003c/div>\u003cdiv class=\"turn-foot\">\u003cdiv class=\"turn-edits\" data-testid=\"agent-edits\">\u003cbutton class=\"turn-edits-label\" data-testid=\"agent-edits-toggle\">\u000148\u00022 edits\u003c/button>\u003cdiv class=\"sr-only\">\u003cdiv class=\"turn-edits-list\">\u003cdiv class=\"turn-edit\" data-testid=\"agent-edit\">\u003cdiv class=\"turn-edit-summary\">Placed the clips on Main\u003c/div>\u003cdiv class=\"turn-edit-line\">Added DJI 0055\u003c/div>\u003cdiv class=\"turn-edit-line\">Added DJI 0063\u003c/div>\u003cdiv class=\"turn-edit-line\">Added DJI 0068\u003c/div>\u003cdiv class=\"turn-edit-line\">Added DJI 0050\u003c/div>\u003c/div>\u003cdiv class=\"turn-edit\" data-testid=\"agent-edit\">\u003cdiv class=\"turn-edit-summary\">Added sound effects\u003c/div>\u003cdiv class=\"turn-edit-line\">Added Keyboard typing\u003c/div>\u003cdiv class=\"turn-edit-line\">Added Mouse click\u003c/div>\u003c/div>\u003c/div>\u003c/div>\u003c/div>\u003cspan class=\"turn-status\">Claude Code\u003c/span>\u003cspan class=\"spacer\">\u003c/span>\u003cbutton class=\"link-btn\" data-testid=\"agent-undo-turn\" data-turn=\"turn-1\">\u000116\u0002Undo\u003cspan class=\"undo-word\"> turn\u003c/span>\u003c/button>\u003c/div>\u003c/div>\u003c/div>\u003cbutton class=\"agent-latest\" data-testid=\"agent-latest\">\u000150\u0002Latest\u003c/button>\u003cdiv class=\"composer\" data-testid=\"composer\">\u003cdiv class=\"composer-ctx\" data-testid=\"agent-context\">\u00010\u0002\u003cspan class=\"ellipsis\">Playhead 00:00:00:00\u003c/span>\u003c/div>\u003cdiv class=\"composer-box\">\u003cdiv class=\"composer-hl\">​\u003c/div>\u003ctextarea id=\"agent-input\" data-testid=\"agent-input\" rows=\"3\" placeholder=\"Ask for an edit; @ to point at media or a clip, / for a skill or a template\">\u003c/textarea>\u003c/div>\u003cdiv class=\"composer-foot\">\u003cbutton class=\"icon-btn composer-at\" data-testid=\"agent-attach\">\u00011\u0002\u003c/button>\u003cbutton class=\"icon-btn composer-at\" data-testid=\"agent-at\">\u00012\u0002\u003c/button>\u003cdiv class=\"composer-choices\">\u003cbutton class=\"choice provider\" data-testid=\"agent-provider\" data-provider=\"claude\">\u003cspan class=\"provider-mark sm\" data-testid=\"provider-mark\" data-provider=\"claude\">\u00013\u0002\u003c/span>\u003c/button>\u003cbutton class=\"choice model\" data-testid=\"agent-model\" data-model=\"\">\u003cspan class=\"provider-wordmark\" data-testid=\"provider-wordmark\" data-provider=\"claude\">Claude\u003c/span>\u003cspan class=\"choice-label\">Default\u003c/span>\u00014\u0002\u003c/button>\u003cbutton class=\"choice\" data-testid=\"agent-effort\" data-effort=\"\">\u00015\u0002\u003cspan class=\"choice-label\">Auto\u003c/span>\u003c/button>\u003cbutton class=\"choice\" data-testid=\"agent-access\" data-access=\"auto\">\u00016\u0002\u003cspan class=\"choice-label\">Auto\u003c/span>\u003c/button>\u003c/div>\u003cspan class=\"composer-spacer\">\u003c/span>\u003cbutton class=\"send\" data-testid=\"agent-send\" disabled=\"\">\u00017\u0002\u003c/button>\u003c/div>\u003c/div>\u003c/div>\u003c/div>\u003c/aside>","width":440,"height":590,"ancestors":[{"tag":"div","cls":"app","attrs":{},"vars":"--side-col:clamp(240px, 440px, 40vw)"}]},"message":{"html":"\u003cdiv class=\"msg-user\" data-testid=\"agent-prompt\">Make a 28 s launch film for Uncut on the Electro Dreams beat, the drone clips as the film being edited.\u003c/div>","width":352,"height":52,"ancestors":[{"tag":"div","cls":"app","attrs":{},"vars":"--side-col:clamp(240px, 440px, 40vw)"},{"tag":"aside","cls":"side","attrs":{},"vars":""},{"tag":"div","cls":"side-body","attrs":{},"vars":""},{"tag":"div","cls":"agent","attrs":{},"vars":""},{"tag":"div","cls":"agent-thread","attrs":{},"vars":""},{"tag":"div","cls":"turn-wrap","attrs":{"data-turn":"turn-1","data-status":"done","data-undo":"available"},"vars":""}]},"turn":{"html":"\u003cdiv class=\"turn done\" data-testid=\"agent-stream\">\u003cdiv class=\"worklog\">\u003cdiv class=\"step\" data-testid=\"agent-step\" data-status=\"done\" data-tool=\"graphic_write\">\u000115\u0002\u003cspan class=\"grow\">Wrote graphic film.html\u003c/span>\u003c/div>\u003c/div>\u003cdiv class=\"edit-row\" data-testid=\"agent-edit-row\">\u003cdiv class=\"step edit-step\" data-testid=\"agent-step\" data-status=\"done\" data-tool=\"edit\">\u000148\u0002\u003cspan class=\"grow\">Placed the clips on Main\u003c/span>\u000149\u0002\u003c/div>\u003c/div>\u003cdiv class=\"card-item critic-row open\" data-testid=\"agent-card\" data-type=\"review\" data-status=\"passed\" data-passed=\"true\">\u003cbutton class=\"card-head critic-head\">\u003cspan class=\"critic-icon passed\">\u00015\u0002\u003c/span>\u003cspan class=\"critic-text\">\u003cspan class=\"critic-title\">\u003cspan class=\"critic-name\">Critic, round 2\u003c/span>\u003cspan class=\"card-outcome critic-status passed\" data-testid=\"critic-status\">Passed\u003c/span>\u003c/span>\u003c/span>\u000150\u0002\u003c/button>\u003cdiv class=\"critic-verdict passed\" data-testid=\"agent-review-verdict\" data-turned=\"false\">\u003cspan class=\"critic-verdict-title\">Passed on round 2\u003c/span>\u003c/div>\u003cdiv class=\"review-by small muted\" data-testid=\"agent-review-by\" data-by=\"critic\">Independent critic\u003c/div>\u003cdiv class=\"scores\" data-testid=\"agent-review-scores\">\u003cdiv class=\"score ok required\" data-testid=\"agent-review-score\" data-score=\"hook\" data-value=\"9\" data-applies=\"required\">\u003cspan class=\"score-name\">Hook in 2 s\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 90%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">9\u003c/span>\u003c/div>\u003cdiv class=\"score ok required\" data-testid=\"agent-review-score\" data-score=\"readability\" data-value=\"8\" data-applies=\"required\">\u003cspan class=\"score-name\">Phone readability\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 80%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">8\u003c/span>\u003c/div>\u003cdiv class=\"score ok required\" data-testid=\"agent-review-score\" data-score=\"motion\" data-value=\"9\" data-applies=\"required\">\u003cspan class=\"score-name\">Motion\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 90%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">9\u003c/span>\u003c/div>\u003cdiv class=\"score ok optional\" data-testid=\"agent-review-score\" data-score=\"variety\" data-value=\"8\" data-applies=\"optional\">\u003cspan class=\"score-name\">Variety\u003cspan class=\"muted\"> (optional)\u003c/span>\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 80%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">8\u003c/span>\u003c/div>\u003cdiv class=\"score ok required\" data-testid=\"agent-review-score\" data-score=\"sound\" data-value=\"9\" data-applies=\"required\">\u003cspan class=\"score-name\">Sound sync\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 90%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">9\u003c/span>\u003c/div>\u003cdiv class=\"score ok optional\" data-testid=\"agent-review-score\" data-score=\"brand\" data-value=\"9\" data-applies=\"optional\">\u003cspan class=\"score-name\">Brand\u003cspan class=\"muted\"> (optional)\u003c/span>\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 90%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">9\u003c/span>\u003c/div>\u003c/div>\u003c/div>\u003cdiv class=\"reply\" data-testid=\"agent-reply\">\u003cp>The film is built on the Electro Dreams beat: it opens on the claim, types your prompt, builds the timeline, floods the preview on the drop and ends on the export.\u003c/p>\u003cbutton type=\"button\" class=\"icon-btn copy-btn reply-copy\" data-testid=\"agent-copy\">\u000151\u0002\u003c/button>\u003c/div>\u003c/div>","width":400,"height":386,"ancestors":[{"tag":"div","cls":"app","attrs":{},"vars":"--side-col:clamp(240px, 440px, 40vw)"},{"tag":"aside","cls":"side","attrs":{},"vars":""},{"tag":"div","cls":"side-body","attrs":{},"vars":""},{"tag":"div","cls":"agent","attrs":{},"vars":""},{"tag":"div","cls":"agent-thread","attrs":{},"vars":""},{"tag":"div","cls":"turn-wrap","attrs":{"data-turn":"turn-1","data-status":"done","data-undo":"available"},"vars":""}],"backdrop":"rgb(17, 17, 17)","radius":"0px"},"review":{"html":"\u003cdiv class=\"card-item critic-row open\" data-testid=\"agent-card\" data-type=\"review\" data-status=\"passed\" data-passed=\"true\">\u003cbutton class=\"card-head critic-head\">\u003cspan class=\"critic-icon passed\">\u00015\u0002\u003c/span>\u003cspan class=\"critic-text\">\u003cspan class=\"critic-title\">\u003cspan class=\"critic-name\">Critic, round 2\u003c/span>\u003cspan class=\"card-outcome critic-status passed\" data-testid=\"critic-status\">Passed\u003c/span>\u003c/span>\u003c/span>\u000150\u0002\u003c/button>\u003cdiv class=\"critic-verdict passed\" data-testid=\"agent-review-verdict\" data-turned=\"false\">\u003cspan class=\"critic-verdict-title\">Passed on round 2\u003c/span>\u003c/div>\u003cdiv class=\"review-by small muted\" data-testid=\"agent-review-by\" data-by=\"critic\">Independent critic\u003c/div>\u003cdiv class=\"scores\" data-testid=\"agent-review-scores\">\u003cdiv class=\"score ok required\" data-testid=\"agent-review-score\" data-score=\"hook\" data-value=\"9\" data-applies=\"required\">\u003cspan class=\"score-name\">Hook in 2 s\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 90%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">9\u003c/span>\u003c/div>\u003cdiv class=\"score ok required\" data-testid=\"agent-review-score\" data-score=\"readability\" data-value=\"8\" data-applies=\"required\">\u003cspan class=\"score-name\">Phone readability\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 80%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">8\u003c/span>\u003c/div>\u003cdiv class=\"score ok required\" data-testid=\"agent-review-score\" data-score=\"motion\" data-value=\"9\" data-applies=\"required\">\u003cspan class=\"score-name\">Motion\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 90%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">9\u003c/span>\u003c/div>\u003cdiv class=\"score ok optional\" data-testid=\"agent-review-score\" data-score=\"variety\" data-value=\"8\" data-applies=\"optional\">\u003cspan class=\"score-name\">Variety\u003cspan class=\"muted\"> (optional)\u003c/span>\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 80%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">8\u003c/span>\u003c/div>\u003cdiv class=\"score ok required\" data-testid=\"agent-review-score\" data-score=\"sound\" data-value=\"9\" data-applies=\"required\">\u003cspan class=\"score-name\">Sound sync\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 90%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">9\u003c/span>\u003c/div>\u003cdiv class=\"score ok optional\" data-testid=\"agent-review-score\" data-score=\"brand\" data-value=\"9\" data-applies=\"optional\">\u003cspan class=\"score-name\">Brand\u003cspan class=\"muted\"> (optional)\u003c/span>\u003c/span>\u003cspan class=\"score-bar\">\u003cspan style=\"width: 90%;\">\u003c/span>\u003c/span>\u003cspan class=\"score-value\">9\u003c/span>\u003c/div>\u003c/div>\u003c/div>","width":400,"height":261,"ancestors":[{"tag":"div","cls":"app","attrs":{},"vars":"--side-col:clamp(240px, 440px, 40vw)"},{"tag":"aside","cls":"side","attrs":{},"vars":""},{"tag":"div","cls":"side-body","attrs":{},"vars":""},{"tag":"div","cls":"agent","attrs":{},"vars":""},{"tag":"div","cls":"agent-thread","attrs":{},"vars":""},{"tag":"div","cls":"turn-wrap","attrs":{"data-turn":"turn-1","data-status":"done","data-undo":"available"},"vars":""},{"tag":"div","cls":"turn done","attrs":{},"vars":""}]},"timeline":{"html":"\u003csection class=\"bottom\">\u003cdiv class=\"bottom-toolbar\">\u003cdiv class=\"seg\" data-testid=\"bottom-tabs\">\u003cbutton class=\"active\" data-testid=\"bottom-timeline\">Timeline\u003c/button>\u003cbutton data-testid=\"bottom-mixer\">Mixer\u003c/button>\u003c/div>\u003cspan class=\"muted small\">5 tracks\u003c/span>\u003cdiv class=\"toolbar-spacer\">\u003c/div>\u003cdiv class=\"tool-picker\" data-testid=\"tool-picker\">\u003cbutton class=\"icon-btn on\" data-testid=\"tool-select\">\u00010\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"tool-blade\">\u000152\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"tool-hand\">\u000143\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"tool-slip\">\u000153\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"tool-roll\">\u000154\u0002\u003c/button>\u003c/div>\u003cdiv class=\"toolbar-sep\">\u003c/div>\u003cbutton class=\"icon-btn\" data-testid=\"split\">\u000155\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"delete-item\" disabled=\"\">\u000156\u0002\u003c/button>\u003cbutton class=\"icon-btn on\" data-testid=\"snap-toggle\">\u000157\u0002\u003c/button>\u003cbutton class=\"icon-btn on\" data-testid=\"skim-toggle\">\u000158\u0002\u003c/button>\u003cbutton class=\"icon-btn on\" data-testid=\"link-overlays\">\u000159\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"follow-agent\">\u000160\u0002\u003c/button>\u003cdiv class=\"toolbar-sep\">\u003c/div>\u003cdiv class=\"seg lane-sizes\" data-testid=\"lane-sizes\">\u003cbutton data-testid=\"lane-size-small\">S\u003c/button>\u003cbutton class=\"active\" data-testid=\"lane-size-medium\">M\u003c/button>\u003cbutton data-testid=\"lane-size-large\">L\u003c/button>\u003c/div>\u003cbutton class=\"icon-btn\" data-testid=\"zoom-out\">\u000161\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"zoom-in\">\u000162\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"zoom-fit\">\u000163\u0002\u003c/button>\u003c/div>\u003cdiv class=\"bottom-body\">\u003cdiv class=\"tl\" data-testid=\"timeline\" data-ppf=\"1.000595238095238\" data-zoom=\"1\" style=\"--tl-view-h: 216px;\">\u003cdiv class=\"tl-heads\" data-testid=\"track-heads\">\u003cdiv class=\"tl-corner\">\u003c/div>\u003cdiv class=\"tl-head\" data-testid=\"track\" data-id=\"t-text\" data-code=\"V3\" data-name=\"Text\" data-kind=\"text\" style=\"height: 40px;\">\u003cdiv class=\"name\">\u003cspan class=\"code\" data-testid=\"track-code\">V3\u003c/span>\u003cspan class=\"ellipsis\" data-testid=\"track-name\">Text\u003c/span>\u003c/div>\u003cbutton class=\"icon-btn\" data-testid=\"track-hide\">\u000164\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"track-lock\">\u000165\u0002\u003c/button>\u003cdiv class=\"tl-resize\" data-testid=\"track-resize\">\u003c/div>\u003c/div>\u003cdiv class=\"tl-head\" data-testid=\"track\" data-id=\"t-gfx\" data-code=\"V2\" data-name=\"Graphics\" data-kind=\"video\" style=\"height: 40px;\">\u003cdiv class=\"name\">\u003cspan class=\"code\" data-testid=\"track-code\">V2\u003c/span>\u003cspan class=\"ellipsis\" data-testid=\"track-name\">Graphics\u003c/span>\u003c/div>\u003cbutton class=\"icon-btn\" data-testid=\"track-hide\">\u000164\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"track-lock\">\u000165\u0002\u003c/button>\u003cdiv class=\"tl-resize\" data-testid=\"track-resize\">\u003c/div>\u003c/div>\u003cdiv class=\"tl-head main\" data-testid=\"track\" data-id=\"t-main\" data-code=\"V1\" data-name=\"Main\" data-kind=\"video\" data-main=\"true\" style=\"height: 52px;\">\u003cdiv class=\"name\">\u003cspan class=\"code\" data-testid=\"track-code\">V1\u003c/span>\u003c/div>\u003cbutton class=\"icon-btn\" data-testid=\"track-hide\">\u000164\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"track-lock\">\u000165\u0002\u003c/button>\u003cdiv class=\"tl-resize\" data-testid=\"track-resize\">\u003c/div>\u003c/div>\u003cdiv class=\"tl-head\" data-testid=\"track\" data-id=\"t-music\" data-code=\"A1\" data-name=\"Audio\" data-kind=\"audio\" style=\"height: 64px;\">\u003cdiv class=\"name\">\u003cspan class=\"code\" data-testid=\"track-code\">A1\u003c/span>\u003c/div>\u003cdiv class=\"track-volume\">\u003cbutton class=\"icon-btn\" data-testid=\"track-volume\">\u000166\u0002\u003c/button>\u003c/div>\u003cbutton class=\"icon-btn\" data-testid=\"track-mute\">\u000167\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"track-lock\">\u000165\u0002\u003c/button>\u003cdiv class=\"tl-resize\" data-testid=\"track-resize\">\u003c/div>\u003c/div>\u003cdiv class=\"tl-head\" data-testid=\"track\" data-id=\"t-sfx\" data-code=\"A2\" data-name=\"Sound effects\" data-kind=\"audio\" style=\"height: 64px;\">\u003cdiv class=\"name\">\u003cspan class=\"code\" data-testid=\"track-code\">A2\u003c/span>\u003cspan class=\"ellipsis\" data-testid=\"track-name\">Sound effects\u003c/span>\u003c/div>\u003cdiv class=\"track-volume\">\u003cbutton class=\"icon-btn\" data-testid=\"track-volume\">\u000166\u0002\u003c/button>\u003c/div>\u003cbutton class=\"icon-btn\" data-testid=\"track-mute\">\u000167\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"track-lock\">\u000165\u0002\u003c/button>\u003cdiv class=\"tl-resize\" data-testid=\"track-resize\">\u003c/div>\u003c/div>\u003c/div>\u003cdiv class=\"tl-lanes tool-select\" data-testid=\"lanes\" data-tool=\"select\" style=\"width: 1881px;\">\u003cdiv class=\"tl-ruler\" data-testid=\"ruler\">\u003cdiv class=\"tick\" style=\"left: 0px;\">\u003cspan>0s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 120.071px;\">\u003cspan>2s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 240.143px;\">\u003cspan>4s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 360.214px;\">\u003cspan>6s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 480.286px;\">\u003cspan>8s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 600.357px;\">\u003cspan>10s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 720.429px;\">\u003cspan>12s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 840.5px;\">\u003cspan>14s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 960.571px;\">\u003cspan>16s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 1080.64px;\">\u003cspan>18s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 1200.71px;\">\u003cspan>20s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 1320.79px;\">\u003cspan>22s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 1440.86px;\">\u003cspan>24s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 1560.93px;\">\u003cspan>26s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 1681px;\">\u003cspan>28s\u003c/span>\u003c/div>\u003cdiv class=\"tick\" style=\"left: 1801.07px;\">\u003cspan>30s\u003c/span>\u003c/div>\u003cdiv class=\"playhead\" data-testid=\"playhead\" data-frame=\"0\" style=\"left: 0px;\">\u003cdiv class=\"playhead-handle\">\u003c/div>\u003c/div>\u003c/div>\u003cdiv class=\"tl-lane\" data-testid=\"lane\" data-track=\"t-text\" data-code=\"V3\" style=\"height: 40px; --lane-h: 40px;\">\u003cdiv class=\"clip text\" data-type=\"text\" data-testid=\"timeline-item\" data-item=\"title\" data-start=\"30\" data-duration=\"330\" style=\"left: 30.0179px; width: 328.196px;\">\u003cspan class=\"nm\">Edit videos by talking\u003c/span>\u003cspan class=\"meta\">5.5s\u003c/span>\u003cdiv class=\"edge start\" data-edge=\"start\" data-testid=\"trim-start\">\u003c/div>\u003cdiv class=\"edge end\" data-edge=\"end\" data-testid=\"trim-end\">\u003c/div>\u003c/div>\u003c/div>\u003cdiv class=\"tl-lane\" data-testid=\"lane\" data-track=\"t-gfx\" data-code=\"V2\" style=\"height: 40px; --lane-h: 40px;\">\u003cdiv class=\"clip graphic\" data-type=\"graphic\" data-testid=\"timeline-item\" data-item=\"end\" data-start=\"1320\" data-duration=\"360\" style=\"left: 1320.79px; width: 358.214px;\">\u003cspan class=\"nm\">End card\u003c/span>\u003cspan class=\"el-note\" data-testid=\"elements-none\">One block\u003c/span>\u003cspan class=\"meta\">6.0s\u003c/span>\u003cdiv class=\"edge start\" data-edge=\"start\" data-testid=\"trim-start\">\u003c/div>\u003cdiv class=\"edge end\" data-edge=\"end\" data-testid=\"trim-end\">\u003c/div>\u003c/div>\u003c/div>\u003cdiv class=\"tl-lane main\" data-testid=\"lane\" data-track=\"t-main\" data-code=\"V1\" style=\"height: 52px; --lane-h: 52px;\">\u003cdiv class=\"clip video\" data-type=\"clip\" data-testid=\"timeline-item\" data-item=\"c1\" data-start=\"0\" data-duration=\"420\" style=\"left: 0px; width: 418.25px;\">\u003cdiv class=\"strip filmstrip\" data-testid=\"filmstrip\" data-media=\"m-dji-0055\" data-ready=\"false\">\u003c/div>\u003cspan class=\"nm\">DJI 0055\u003c/span>\u003cspan class=\"meta\">7.0s\u003c/span>\u003cdiv class=\"edge start\" data-edge=\"start\" data-testid=\"trim-start\">\u003c/div>\u003cdiv class=\"edge end\" data-edge=\"end\" data-testid=\"trim-end\">\u003c/div>\u003c/div>\u003cdiv class=\"clip video\" data-type=\"clip\" data-testid=\"timeline-item\" data-item=\"c2\" data-start=\"420\" data-duration=\"420\" style=\"left: 420.25px; width: 418.25px;\">\u003cdiv class=\"strip filmstrip\" data-testid=\"filmstrip\" data-media=\"m-dji-0063\" data-ready=\"false\">\u003c/div>\u003cspan class=\"nm\">DJI 0063\u003c/span>\u003cspan class=\"meta\">7.0s\u003c/span>\u003cdiv class=\"edge start\" data-edge=\"start\" data-testid=\"trim-start\">\u003c/div>\u003cdiv class=\"edge end\" data-edge=\"end\" data-testid=\"trim-end\">\u003c/div>\u003c/div>\u003cdiv class=\"clip video\" data-type=\"clip\" data-testid=\"timeline-item\" data-item=\"c3\" data-start=\"840\" data-duration=\"360\" style=\"left: 840.5px; width: 358.214px;\">\u003cdiv class=\"strip filmstrip\" data-testid=\"filmstrip\" data-media=\"m-dji-0068\" data-ready=\"false\">\u003c/div>\u003cspan class=\"nm\">DJI 0068\u003c/span>\u003cspan class=\"meta\">6.0s\u003c/span>\u003cdiv class=\"edge start\" data-edge=\"start\" data-testid=\"trim-start\">\u003c/div>\u003cdiv class=\"edge end\" data-edge=\"end\" data-testid=\"trim-end\">\u003c/div>\u003c/div>\u003cdiv class=\"clip video\" data-type=\"clip\" data-testid=\"timeline-item\" data-item=\"c4\" data-start=\"1200\" data-duration=\"480\" style=\"left: 1200.71px; width: 478.286px;\">\u003cdiv class=\"strip filmstrip\" data-testid=\"filmstrip\" data-media=\"m-dji-0050\" data-ready=\"false\">\u003c/div>\u003cspan class=\"nm\">DJI 0050\u003c/span>\u003cspan class=\"meta\">8.0s\u003c/span>\u003cdiv class=\"edge start\" data-edge=\"start\" data-testid=\"trim-start\">\u003c/div>\u003cdiv class=\"edge end\" data-edge=\"end\" data-testid=\"trim-end\">\u003c/div>\u003c/div>\u003cdiv class=\"cut-point\" data-testid=\"cut-point\" data-item=\"c2\" data-frame=\"420\" style=\"left: 420.25px;\">\u003c/div>\u003cdiv class=\"cut-point\" data-testid=\"cut-point\" data-item=\"c3\" data-frame=\"840\" style=\"left: 840.5px;\">\u003c/div>\u003cdiv class=\"cut-point\" data-testid=\"cut-point\" data-item=\"c4\" data-frame=\"1200\" style=\"left: 1200.71px;\">\u003c/div>\u003c/div>\u003cdiv class=\"tl-lane\" data-testid=\"lane\" data-track=\"t-music\" data-code=\"A1\" style=\"height: 64px; --lane-h: 64px;\">\u003cdiv class=\"clip audio\" data-type=\"audio\" data-testid=\"timeline-item\" data-item=\"music\" data-start=\"0\" data-duration=\"1680\" style=\"left: 0px; width: 1679px;\">\u003cimg class=\"wave\" style=\";width:1677px;height:53px\" src=\"\u000168\u0002\">\u000169\u0002\u003cspan class=\"nm\">electro-dreams.mp3\u003c/span>\u003cspan class=\"meta\">28.0s\u003c/span>\u003cdiv class=\"edge start\" data-edge=\"start\" data-testid=\"trim-start\">\u003c/div>\u003cdiv class=\"edge end\" data-edge=\"end\" data-testid=\"trim-end\">\u003c/div>\u003cdiv class=\"fade-handle in\" data-fade=\"in\" data-testid=\"fade-in-handle\" style=\"left: 13px;\">\u003c/div>\u003cdiv class=\"fade-handle out\" data-fade=\"out\" data-testid=\"fade-out-handle\" style=\"right: 13px;\">\u003c/div>\u003c/div>\u003c/div>\u003cdiv class=\"tl-lane\" data-testid=\"lane\" data-track=\"t-sfx\" data-code=\"A2\" style=\"height: 64px; --lane-h: 64px;\">\u003cdiv class=\"clip audio\" data-type=\"audio\" data-testid=\"timeline-item\" data-item=\"sx1\" data-start=\"150\" data-duration=\"174\" style=\"left: 150.089px; width: 172.104px;\">\u003cimg class=\"wave\" style=\";width:170.09375px;height:53px\" src=\"\u000170\u0002\">\u000171\u0002\u003cspan class=\"nm\">Keyboard typing\u003c/span>\u003cspan class=\"meta\">2.9s\u003c/span>\u003cdiv class=\"edge start\" data-edge=\"start\" data-testid=\"trim-start\">\u003c/div>\u003cdiv class=\"edge end\" data-edge=\"end\" data-testid=\"trim-end\">\u003c/div>\u003cdiv class=\"fade-handle in\" data-fade=\"in\" data-testid=\"fade-in-handle\" style=\"left: 13px;\">\u003c/div>\u003cdiv class=\"fade-handle out\" data-fade=\"out\" data-testid=\"fade-out-handle\" style=\"right: 13px;\">\u003c/div>\u003c/div>\u003cdiv class=\"clip audio\" data-type=\"audio\" data-testid=\"timeline-item\" data-item=\"sx2\" data-start=\"360\" data-duration=\"18\" style=\"left: 360.214px; width: 16.0107px;\">\u003cimg class=\"wave\" style=\";width:14px;height:53px\" src=\"\u000170\u0002\">\u000172\u0002\u003cspan class=\"nm\">Mouse click\u003c/span>\u003cspan class=\"meta\">0.3s\u003c/span>\u003cdiv class=\"edge start\" data-edge=\"start\" data-testid=\"trim-start\">\u003c/div>\u003cdiv class=\"edge end\" data-edge=\"end\" data-testid=\"trim-end\">\u003c/div>\u003cdiv class=\"fade-handle in\" data-fade=\"in\" data-testid=\"fade-in-handle\" style=\"left: 3.01071px;\">\u003c/div>\u003cdiv class=\"fade-handle out\" data-fade=\"out\" data-testid=\"fade-out-handle\" style=\"right: 3.01071px;\">\u003c/div>\u003c/div>\u003cdiv class=\"clip audio\" data-type=\"audio\" data-testid=\"timeline-item\" data-item=\"sx3\" data-start=\"696\" data-duration=\"48\" style=\"left: 696.414px; width: 46.0286px;\">\u003cimg class=\"wave\" style=\";width:44.015625px;height:53px\" src=\"\u000170\u0002\">\u000173\u0002\u003cspan class=\"nm\">Airy whoosh\u003c/span>\u003cspan class=\"meta\">0.8s\u003c/span>\u003cdiv class=\"edge start\" data-edge=\"start\" data-testid=\"trim-start\">\u003c/div>\u003cdiv class=\"edge end\" data-edge=\"end\" data-testid=\"trim-end\">\u003c/div>\u003cdiv class=\"fade-handle in\" data-fade=\"in\" data-testid=\"fade-in-handle\" style=\"left: 13px;\">\u003c/div>\u003cdiv class=\"fade-handle out\" data-fade=\"out\" data-testid=\"fade-out-handle\" style=\"right: 13px;\">\u003c/div>\u003c/div>\u003cdiv class=\"clip audio\" data-type=\"audio\" data-testid=\"timeline-item\" data-item=\"sx4\" data-start=\"1230\" data-duration=\"18\" style=\"left: 1230.73px; width: 16.0107px;\">\u003cimg class=\"wave\" style=\";width:14px;height:53px\" src=\"\u000170\u0002\">\u000172\u0002\u003cspan class=\"nm\">Mouse click\u003c/span>\u003cspan class=\"meta\">0.3s\u003c/span>\u003cdiv class=\"edge start\" data-edge=\"start\" data-testid=\"trim-start\">\u003c/div>\u003cdiv class=\"edge end\" data-edge=\"end\" data-testid=\"trim-end\">\u003c/div>\u003cdiv class=\"fade-handle in\" data-fade=\"in\" data-testid=\"fade-in-handle\" style=\"left: 3.01071px;\">\u003c/div>\u003cdiv class=\"fade-handle out\" data-fade=\"out\" data-testid=\"fade-out-handle\" style=\"right: 3.01071px;\">\u003c/div>\u003c/div>\u003c/div>\u003c/div>\u003c/div>\u003c/div>\u003c/section>","width":1920,"height":270,"ancestors":[{"tag":"div","cls":"app","attrs":{},"vars":"--side-col:clamp(240px, 440px, 40vw)"}],"pxPerSecond":59.75,"laneLeft":184},"preview":{"html":"\u003cmain class=\"stage\" data-testid=\"stage\">\u003cdiv class=\"stage-canvas\" data-testid=\"stage-canvas\" data-zoom=\"fit\">\u003cdiv class=\"frame\" data-testid=\"preview-frame\" data-frame=\"0\" data-playing=\"false\" style=\"width: 414px; height: 518px; background: rgb(0, 0, 0);\">\u003c/div>\u003c/div>\u003cdiv class=\"transport\">\u003cspan class=\"timecode\" data-testid=\"timecode\">00:00:00:00\u003cspan class=\"tc-end\"> / 00:00:28:00\u003c/span>\u003c/span>\u003cdiv class=\"transport-mid\">\u003cbutton class=\"icon-btn tp-jump\" data-testid=\"to-start\" disabled=\"\">\u000137\u0002\u003c/button>\u003cbutton class=\"icon-btn tp-step\" data-testid=\"step-back\" disabled=\"\">\u000138\u0002\u003c/button>\u003cbutton class=\"icon-btn play\" data-testid=\"play\">\u000139\u0002\u003c/button>\u003cbutton class=\"icon-btn tp-step\" data-testid=\"step-forward\">\u000140\u0002\u003c/button>\u003cbutton class=\"icon-btn tp-jump\" data-testid=\"to-end\">\u000141\u0002\u003c/button>\u003c/div>\u003cspan class=\"muted small\" data-testid=\"canvas-info\">1080×1350\u003cspan class=\"canvas-fps\">, 60 fps\u003c/span>\u003c/span>\u003cselect class=\"zoom-select\" data-testid=\"preview-zoom\">\u003coption value=\"fit\">Fit\u003c/option>\u003coption value=\"0.5\">50%\u003c/option>\u003coption value=\"1\">100%\u003c/option>\u003coption value=\"2\">200%\u003c/option>\u003c/select>\u003cbutton class=\"icon-btn tp-region\" data-testid=\"preview-region\">\u000142\u0002\u003c/button>\u003cbutton class=\"icon-btn tp-hand\" data-testid=\"preview-hand\">\u000143\u0002\u003c/button>\u003cbutton class=\"icon-btn\" data-testid=\"preview-fullscreen\">\u000144\u0002\u003c/button>\u003c/div>\u003c/main>","width":1152,"height":590,"ancestors":[{"tag":"div","cls":"app","attrs":{},"vars":"--side-col:clamp(240px, 440px, 40vw)"}],"backdrop":"rgb(10, 10, 10)","radius":"0px"},"export":{"html":"\u003cdiv class=\"modal wiz\">\u003cdiv class=\"wiz-panel\">\u003cdiv class=\"export-head\">\u003ch1>Export video\u003c/h1>\u003cbutton class=\"icon-btn\" data-testid=\"export-close\">\u000120\u0002\u003c/button>\u003c/div>\u003cform data-testid=\"export-form\">\u003cdiv class=\"wiz-cards\">\u003cbutton type=\"button\" class=\"wiz-card\" data-testid=\"quality-draft\" data-active=\"false\" data-codec=\"h264\">Draft\u003cspan>720×900, 60 fps\u003c/span>\u003cspan data-testid=\"quality-codec-draft\">H.264, hardware\u003c/span>\u003cspan>Fast, for a quick look\u003c/span>\u003c/button>\u003cbutton type=\"button\" class=\"wiz-card active\" data-testid=\"quality-standard\" data-active=\"true\" data-codec=\"h264\">Standard\u003cspan>1080×1350, 60 fps\u003c/span>\u003cspan data-testid=\"quality-codec-standard\">H.264, hardware\u003c/span>\u003cspan>For sharing anywhere\u003c/span>\u003c/button>\u003cbutton type=\"button\" class=\"wiz-card\" data-testid=\"quality-high\" data-active=\"false\" data-codec=\"h264\">High\u003cspan>1080×1350, 60 fps\u003c/span>\u003cspan data-testid=\"quality-codec-high\">H.264, software\u003c/span>\u003cspan>Full size, the best copy\u003c/span>\u003c/button>\u003c/div>\u003cbutton type=\"button\" class=\"export-advanced-toggle\" data-testid=\"export-advanced\">\u000174\u0002Advanced\u003c/button>\u003cdiv class=\"wiz-list form-fields export-fields\">\u003clabel class=\"wiz-field\">\u003cspan>File\u003c/span>\u003cinput data-testid=\"export-name\" value=\"Launch film.mp4\">\u003c/label>\u003cdiv class=\"wiz-field\">\u003cspan>Folder\u003c/span>\u003cb class=\"ellipsis\" data-testid=\"export-folder\">~/Movies\u003c/b>\u003cbutton type=\"button\" class=\"btn ghost\" data-testid=\"export-change\">Change…\u003c/button>\u003c/div>\u003c/div>\u003cdiv class=\"group-label export-label\">Range\u003c/div>\u003cdiv class=\"seg export-range\" data-testid=\"export-range\">\u003cbutton type=\"button\" class=\"active\" data-testid=\"export-range-all\">Whole timeline\u003c/button>\u003cbutton type=\"button\" data-testid=\"export-range-marks\" disabled=\"\">In to Out\u003c/button>\u003cbutton type=\"button\" data-testid=\"export-range-selection\" disabled=\"\">Selected clips\u003c/button>\u003cbutton type=\"button\" data-testid=\"export-range-custom\">Custom\u003c/button>\u003c/div>\u003cp class=\"wiz-meta\" data-testid=\"export-range-text\" data-from=\"0\" data-to=\"1680\">00:00:00:00 to 00:00:28:00, 28.0 s\u003c/p>\u003cdiv class=\"group-label export-label\">Loudness\u003c/div>\u003cdiv class=\"wiz-cards four\">\u003cbutton type=\"button\" class=\"wiz-card active\" data-testid=\"loudness-normal\" data-active=\"true\">Normal\u003cspan>−14 LUFS\u003c/span>\u003c/button>\u003cbutton type=\"button\" class=\"wiz-card\" data-testid=\"loudness-quiet\" data-active=\"false\">Quieter\u003cspan>−16 LUFS\u003c/span>\u003c/button>\u003cbutton type=\"button\" class=\"wiz-card\" data-testid=\"loudness-broadcast\" data-active=\"false\">Broadcast\u003cspan>−23 LUFS\u003c/span>\u003c/button>\u003cbutton type=\"button\" class=\"wiz-card\" data-testid=\"loudness-off\" data-active=\"false\">As mixed\u003cspan>No change\u003c/span>\u003c/button>\u003c/div>\u003cp class=\"wiz-meta\" data-testid=\"loudness-hint\">Evens out the volume so it plays as loud as other videos on YouTube, Instagram and TikTok. Peaks stay under −1 dBTP (the master limiter).\u003c/p>\u003cdiv class=\"group-label export-label\">Share\u003c/div>\u003cdiv class=\"export-subs\" data-testid=\"export-review\">\u003clabel class=\"export-sub-row\">\u003cinput data-testid=\"export-review-page\" type=\"checkbox\">\u003cspan>Review page\u003c/span>\u003cspan class=\"muted\">A folder with one page and the video, H.264\u003c/span>\u003c/label>\u003c/div>\u003cdiv class=\"group-label export-label\">Motion\u003c/div>\u003cdiv class=\"export-subs\" data-testid=\"export-motion\">\u003clabel class=\"export-sub-row\">\u003cinput data-testid=\"export-motion-blur\" type=\"checkbox\" checked=\"\">\u003cspan>Motion blur\u003c/span>\u003cspan class=\"muted\">Graphics: 4 sub-frames a frame, a 90° shutter. The preview shows them sharp.\u003c/span>\u003c/label>\u003c/div>\u003cdiv class=\"group-label export-label\">Other editors\u003c/div>\u003cdiv class=\"export-subs\" data-testid=\"export-timeline\">\u003cdiv class=\"export-sub-row\">\u003cspan class=\"muted\">Timeline file\u003c/span>\u003cdiv class=\"seg\" data-testid=\"export-timeline-format\">\u003cbutton type=\"button\" class=\"active\" data-testid=\"export-timeline-fcpxml\" data-active=\"true\">FCPXML\u003c/button>\u003cbutton type=\"button\" data-testid=\"export-timeline-edl\" data-active=\"false\">EDL\u003c/button>\u003c/div>\u003cbutton type=\"button\" class=\"btn\" data-testid=\"export-timeline-save\">Save timeline\u003c/button>\u003c/div>\u003c/div>\u003cdiv class=\"wiz-foot\">\u003cp class=\"export-note\">Opens in Finder when it's done.\u003c/p>\u003cbutton type=\"button\" class=\"btn ghost\">Cancel\u003c/button>\u003cbutton type=\"submit\" class=\"btn primary\" data-testid=\"export-start\">Export\u003c/button>\u003c/div>\u003c/form>\u003c/div>\u003c/div>","width":640,"height":894,"ancestors":[{"tag":"div","cls":"app","attrs":{},"vars":"--side-col:clamp(240px, 440px, 40vw)"},{"tag":"div","cls":"modal-layer","attrs":{},"vars":""}]},"exportProgress":{"html":"\u003cdiv class=\"modal wiz\">\u003cdiv class=\"wiz-panel\">\u003cdiv class=\"export-head\">\u003ch1>Export video\u003c/h1>\u003cbutton class=\"icon-btn\" data-testid=\"export-close\">\u000120\u0002\u003c/button>\u003c/div>\u003cdiv data-testid=\"export-job\" data-phase=\"rendering\" data-progress=\"0.42\" data-output=\"/Users/you/Movies/Launch film.mp4\">\u003cp class=\"wiz-lead\" data-testid=\"export-job-where\">\u003cb class=\"mono\">Launch film.mp4\u003c/b> in \u003cb data-testid=\"export-job-folder\">Movies\u003c/b>, 1080×1350, 60 fps, H.264, 28.0 s, motion blur\u003c/p>\u003cdiv class=\"export-status\" data-testid=\"export-status\">Rendering… 42%\u003cspan class=\"muted\">About 38 s left\u003c/span>\u003c/div>\u003cdiv class=\"export-bar\" data-testid=\"export-progress\">\u003cdiv style=\"width: 42%;\">\u003c/div>\u003c/div>\u003cdiv class=\"wiz-foot\">\u003cbutton class=\"btn ghost\">Hide\u003c/button>\u003cbutton class=\"btn\" data-testid=\"export-cancel\">Cancel export\u003c/button>\u003c/div>\u003c/div>\u003c/div>\u003c/div>","width":640,"height":205,"ancestors":[{"tag":"div","cls":"app","attrs":{},"vars":"--side-col:clamp(240px, 440px, 40vw)"},{"tag":"div","cls":"modal-layer","attrs":{},"vars":""}]},"inspector":{"html":"\u003caside class=\"side\">\u003cdiv class=\"tabs\">\u003cbutton class=\"active\" data-testid=\"tab-inspector\">Inspector\u003c/button>\u003cbutton data-testid=\"tab-agent\">Agent\u003c/button>\u003cbutton data-testid=\"tab-history\">History\u003c/button>\u003c/div>\u003cdiv class=\"side-body\">\u003cdiv data-testid=\"inspector-item\" data-item=\"c2\">\u003cdiv class=\"insp-title\">\u000121\u0002\u003cspan class=\"ellipsis grow\">DJI 0063\u003c/span>\u003cbutton class=\"small-btn insp-chat\" data-testid=\"insp-add-to-chat\">\u00012\u0002Add to chat\u003c/button>\u003c/div>\u003cdiv class=\"insp-sub\">Clip on Main\u003c/div>\u003csection class=\"psec\" data-testid=\"insp-sec-transform\" data-section=\"transform\" data-open=\"true\">\u003cdiv class=\"psec-head\">\u003cbutton class=\"psec-title\" data-testid=\"insp-sec-transform-toggle\">\u000150\u0002Transform\u003c/button>\u003c/div>\u003cdiv class=\"psec-body\">\u003cdiv data-testid=\"clip-box-editor\">\u003cdiv class=\"group\">\u003cdiv class=\"group-label\">Position &amp; size\u003c/div>\u003cdiv class=\"field-row key-row\">\u003clabel class=\"field num-field\" data-scrub=\"insp-box-x\">\u003cspan class=\"k\">X\u003c/span>\u003cinput class=\"v\" data-testid=\"insp-box-x\" inputmode=\"decimal\" type=\"text\" value=\"0\">\u003c/label>\u003cbutton class=\"icon-btn key-btn none\" data-testid=\"insp-key\" data-prop=\"x\" data-state=\"none\" disabled=\"\">\u000175\u0002\u003c/button>\u003clabel class=\"field num-field\" data-scrub=\"insp-box-y\">\u003cspan class=\"k\">Y\u003c/span>\u003cinput class=\"v\" data-testid=\"insp-box-y\" inputmode=\"decimal\" type=\"text\" value=\"0\">\u003c/label>\u003cbutton class=\"icon-btn key-btn none\" data-testid=\"insp-key\" data-prop=\"y\" data-state=\"none\" disabled=\"\">\u000175\u0002\u003c/button>\u003c/div>\u003cdiv class=\"field-row\">\u003clabel class=\"field num-field\" data-scrub=\"insp-box-w\">\u003cspan class=\"k\">W\u003c/span>\u003cinput class=\"v\" data-testid=\"insp-box-w\" inputmode=\"decimal\" type=\"text\" value=\"1080\">\u003c/label>\u003clabel class=\"field num-field\" data-scrub=\"insp-box-h\">\u003cspan class=\"k\">H\u003c/span>\u003cinput class=\"v\" data-testid=\"insp-box-h\" inputmode=\"decimal\" type=\"text\" value=\"1350\">\u003c/label>\u003c/div>\u003cdiv class=\"seg fit\">\u003cbutton class=\"active\" data-testid=\"insp-fit\" data-fit=\"contain\">Contain\u003c/button>\u003cbutton data-testid=\"insp-fit\" data-fit=\"cover\">Cover\u003c/button>\u003cbutton data-testid=\"insp-fit\" data-fit=\"fill\">Fill\u003c/button>\u003c/div>\u003c/div>\u003cdiv class=\"group\">\u003cdiv class=\"group-label\">Scale and opacity\u003c/div>\u003cdiv class=\"slider-row key-row\">\u003cinput class=\"slider\" data-testid=\"insp-scale\" min=\"10\" max=\"400\" type=\"range\" value=\"100\">\u003clabel class=\"field num-field\" data-scrub=\"insp-scale-num\">\u003cspan class=\"k\">Scale %\u003c/span>\u003cinput class=\"v\" data-testid=\"insp-scale-num\" inputmode=\"decimal\" type=\"text\" value=\"100\">\u003c/label>\u003cbutton class=\"icon-btn key-btn none\" data-testid=\"insp-key\" data-prop=\"scale\" data-state=\"none\" disabled=\"\">\u000175\u0002\u003c/button>\u003c/div>\u003cdiv class=\"slider-row key-row\">\u003cinput class=\"slider\" data-testid=\"insp-opacity\" min=\"0\" max=\"100\" type=\"range\" value=\"100\">\u003clabel class=\"field num-field\" data-scrub=\"insp-opacity-num\">\u003cspan class=\"k\">Opacity %\u003c/span>\u003cinput class=\"v\" data-testid=\"insp-opacity-num\" inputmode=\"decimal\" type=\"text\" value=\"100\">\u003c/label>\u003cbutton class=\"icon-btn key-btn none\" data-testid=\"insp-key\" data-prop=\"opacity\" data-state=\"none\" disabled=\"\">\u000175\u0002\u003c/button>\u003c/div>\u003cdiv class=\"field-row\">\u003clabel class=\"field num-field\" data-scrub=\"insp-radius\">\u003cspan class=\"k\">Radius\u003c/span>\u003cinput class=\"v\" data-testid=\"insp-radius\" inputmode=\"decimal\" type=\"text\" value=\"0\">\u003c/label>\u003c/div>\u003c/div>\u003cdiv class=\"group\">\u003clabel class=\"check-row\">\u003cinput data-testid=\"insp-loop\" type=\"checkbox\">Loop the footage when the clip is longer\u003c/label>\u003clabel class=\"check-row\">\u003cinput data-testid=\"insp-hold\" type=\"checkbox\">Hold the last frame when the clip is longer\u003c/label>\u003cbutton class=\"btn\" data-testid=\"insp-box-reset\" disabled=\"\">\u000176\u0002Reset position and size\u003c/button>\u003c/div>\u003c/div>\u003cdiv class=\"group\" data-testid=\"insp-reframe\">\u003cbutton class=\"small-btn\" data-testid=\"insp-reframe-run\">Auto reframe\u003c/button>\u003c/div>\u003c/div>\u003c/section>\u003cdiv data-testid=\"effects-editor\">\u003csection class=\"psec\" data-testid=\"insp-filter\" data-section=\"filter\" data-open=\"true\">\u003cdiv class=\"psec-head\">\u003cbutton class=\"psec-title\" data-testid=\"insp-filter-toggle\">\u000150\u0002Filter\u003c/button>\u003cdiv class=\"psec-actions\">\u003cspan class=\"fx-power\">\u003cbutton class=\"ptoggle on\" data-testid=\"insp-filter-power\">\u003cspan>\u003c/span>\u003c/button>\u003c/span>\u003cbutton class=\"icon-btn\" data-testid=\"insp-filter-remove\">\u000120\u0002\u003c/button>\u003c/div>\u003c/div>\u003cdiv class=\"psec-body\">\u003cdiv class=\"prop\" data-testid=\"insp-filter-intensity\">\u003cspan class=\"prop-k\">Warm\u003c/span>\u003cdiv class=\"prop-v\">\u003cdiv class=\"slider-num\">\u003cinput class=\"slider\" data-testid=\"insp-filter-amount-slider\" min=\"0\" max=\"100\" step=\"1\" type=\"range\" value=\"100\">\u003clabel class=\"nfield\">\u003cinput data-testid=\"insp-filter-amount\" inputmode=\"decimal\" type=\"text\" value=\"100\">\u003cspan class=\"nfield-u\">%\u003c/span>\u003c/label>\u003c/div>\u003c/div>\u003cspan class=\"prop-reset-gap\">\u003c/span>\u003c/div>\u003c/div>\u003c/section>\u003csection class=\"psec\" data-testid=\"insp-adjust\" data-section=\"adjust\" data-open=\"false\">\u003cdiv class=\"psec-head\">\u003cbutton class=\"psec-title\" data-testid=\"insp-adjust-toggle\">\u000174\u0002Adjust\u003c/button>\u003c/div>\u003cdiv class=\"psec-body\" hidden=\"\">\u003cdiv class=\"prop\" data-testid=\"insp-adjust-exposure\">\u003cspan class=\"prop-k\">Exposure\u003c/span>\u003cdiv class=\"prop-v\">\u003cdiv class=\"slider-num\">\u003cinput class=\"slider\" data-testid=\"insp-adjust-exposure-value-slider\" min=\"-2\" max=\"2\" step=\"0.05\" type=\"range\" value=\"0\">\u003clabel class=\"nfield\">\u003cinput data-testid=\"insp-adjust-exposure-value\" inputmode=\"decimal\" type=\"text\" value=\"0\">\u003cspan class=\"nfield-u\">EV\u003c/span>\u003c/label>\u003c/div>\u003c/div>\u003cspan class=\"prop-reset-gap\">\u003c/span>\u003c/div>\u003cdiv class=\"prop\" data-testid=\"insp-adjust-contrast\">\u003cspan class=\"prop-k\">Contrast\u003c/span>\u003cdiv class=\"prop-v\">\u003cdiv class=\"slider-num\">\u003cinput class=\"slider\" data-testid=\"insp-adjust-contrast-value-slider\" min=\"-100\" max=\"100\" step=\"1\" type=\"range\" value=\"0\">\u003clabel class=\"nfield\">\u003cinput data-testid=\"insp-adjust-contrast-value\" inputmode=\"decimal\" type=\"text\" value=\"0\">\u003c/label>\u003c/div>\u003c/div>\u003cspan class=\"prop-reset-gap\">\u003c/span>\u003c/div>\u003cdiv class=\"prop\" data-testid=\"insp-adjust-saturation\">\u003cspan class=\"prop-k\">Saturation\u003c/span>\u003cdiv class=\"prop-v\">\u003cdiv class=\"slider-num\">\u003cinput class=\"slider\" data-testid=\"insp-adjust-saturation-value-slider\" min=\"-100\" max=\"100\" step=\"1\" type=\"range\" value=\"0\">\u003clabel class=\"nfield\">\u003cinput data-testid=\"insp-adjust-saturation-value\" inputmode=\"decimal\" type=\"text\" value=\"0\">\u003c/label>\u003c/div>\u003c/div>\u003cspan class=\"prop-reset-gap\">\u003c/span>\u003c/div>\u003cdiv class=\"prop\" data-testid=\"insp-adjust-temperature\">\u003cspan class=\"prop-k\">Temperature\u003c/span>\u003cdiv class=\"prop-v\">\u003cdiv class=\"slider-num\">\u003cinput class=\"slider\" data-testid=\"insp-adjust-temperature-value-slider\" min=\"-100\" max=\"100\" step=\"1\" type=\"range\" value=\"0\">\u003clabel class=\"nfield\">\u003cinput data-testid=\"insp-adjust-temperature-value\" inputmode=\"decimal\" type=\"text\" value=\"0\">\u003c/label>\u003c/div>\u003c/div>\u003cspan class=\"prop-reset-gap\">\u003c/span>\u003c/div>\u003cdiv class=\"prop\" data-testid=\"insp-adjust-tint\">\u003cspan class=\"prop-k\">Tint\u003c/span>\u003cdiv class=\"prop-v\">\u003cdiv class=\"slider-num\">\u003cinput class=\"slider\" data-testid=\"insp-adjust-tint-value-slider\" min=\"-100\" max=\"100\" step=\"1\" type=\"range\" value=\"0\">\u003clabel class=\"nfield\">\u003cinput data-testid=\"insp-adjust-tint-value\" inputmode=\"decimal\" type=\"text\" value=\"0\">\u003c/label>\u003c/div>\u003c/div>\u003cspan class=\"prop-reset-gap\">\u003c/span>\u003c/div>\u003cdiv class=\"prop\" data-testid=\"insp-adjust-highlights\">\u003cspan class=\"prop-k\">Highlights\u003c/span>\u003cdiv class=\"prop-v\">\u003cdiv class=\"slider-num\">\u003cinput class=\"slider\" data-testid=\"insp-adjust-highlights-value-slider\" min=\"-100\" max=\"100\" step=\"1\" type=\"range\" value=\"0\">\u003clabel class=\"nfield\">\u003cinput data-testid=\"insp-adjust-highlights-value\" inputmode=\"decimal\" type=\"text\" value=\"0\">\u003c/label>\u003c/div>\u003c/div>\u003cspan class=\"prop-reset-gap\">\u003c/span>\u003c/div>\u003cdiv class=\"prop\" data-testid=\"insp-adjust-shadows\">\u003cspan class=\"prop-k\">Shadows\u003c/span>\u003cdiv class=\"prop-v\">\u003cdiv class=\"slider-num\">\u003cinput class=\"slider\" data-testid=\"insp-adjust-shadows-value-slider\" min=\"-100\" max=\"100\" step=\"1\" type=\"range\" value=\"0\">\u003clabel class=\"nfield\">\u003cinput data-testid=\"insp-adjust-shadows-value\" inputmode=\"decimal\" type=\"text\" value=\"0\">\u003c/label>\u003c/div>\u003c/div>\u003cspan class=\"prop-reset-gap\">\u003c/span>\u003c/div>\u003cdiv class=\"prop\" data-testid=\"insp-adjust-vibrance\">\u003cspan class=\"prop-k\">Vibrance\u003c/span>\u003cdiv class=\"prop-v\">\u003cdiv class=\"slider-num\">\u003cinput class=\"slider\" data-testid=\"insp-adjust-vibrance-value-slider\" min=\"-100\" max=\"100\" step=\"1\" type=\"range\" value=\"0\">\u003clabel class=\"nfield\">\u003cinput data-testid=\"insp-adjust-vibrance-value\" inputmode=\"decimal\" type=\"text\" value=\"0\">\u003c/label>\u003c/div>\u003c/div>\u003cspan class=\"prop-reset-gap\">\u003c/span>\u003c/div>\u003c/div>\u003c/section>\u003csection class=\"psec\" data-testid=\"insp-effects\" data-section=\"effects\" data-open=\"true\">\u003cdiv class=\"psec-head\">\u003cbutton class=\"psec-title\" data-testid=\"insp-effects-toggle\">\u000150\u0002Effects\u003c/button>\u003c/div>\u003cdiv class=\"psec-body\">\u003cdiv class=\"fx-entry\" data-testid=\"insp-effect\" data-module=\"effect.vignette\" data-off=\"false\">\u003cdiv class=\"fx-entry-head\">\u003cspan class=\"grow\">Vignette\u003c/span>\u003cbutton class=\"icon-btn\" data-testid=\"insp-effect-add-to-chat\">\u00012\u0002\u003c/button>\u003cspan class=\"fx-power\">\u003cbutton class=\"ptoggle on\" data-testid=\"insp-effect-power\">\u003cspan>\u003c/span>\u003c/button>\u003c/span>\u003cbutton class=\"icon-btn\" data-testid=\"insp-effect-remove\">\u000120\u0002\u003c/button>\u003c/div>\u003cdiv class=\"prop\" data-testid=\"insp-effect-amount\">\u003cspan class=\"prop-k\">Amount\u003c/span>\u003cdiv class=\"prop-v\">\u003cdiv class=\"slider-num\">\u003cinput class=\"slider\" data-testid=\"insp-effect-amount-value-slider\" min=\"0\" max=\"1\" step=\"0.01\" type=\"range\" value=\"0.5\">\u003clabel class=\"nfield\">\u003cinput data-testid=\"insp-effect-amount-value\" inputmode=\"decimal\" type=\"text\" value=\"0.5\">\u003c/label>\u003c/div>\u003c/div>\u003cspan class=\"prop-reset-gap\">\u003c/span>\u003c/div>\u003cdiv class=\"prop\" data-testid=\"insp-effect-size\">\u003cspan class=\"prop-k\">Size\u003c/span>\u003cdiv class=\"prop-v\">\u003cdiv class=\"slider-num\">\u003cinput class=\"slider\" data-testid=\"insp-effect-size-value-slider\" min=\"0\" max=\"1\" step=\"0.01\" type=\"range\" value=\"0.5\">\u003clabel class=\"nfield\">\u003cinput data-testid=\"insp-effect-size-value\" inputmode=\"decimal\" type=\"text\" value=\"0.5\">\u003c/label>\u003c/div>\u003c/div>\u003cspan class=\"prop-reset-gap\">\u003c/span>\u003c/div>\u003c/div>\u003c/div>\u003c/section>\u003c/div>\u003csection class=\"psec\" data-testid=\"insp-sec-speed\" data-section=\"speed\" data-open=\"true\">\u003cdiv class=\"psec-head\">\u003cbutton class=\"psec-title\" data-testid=\"insp-sec-speed-toggle\">\u000150\u0002Speed\u003c/button>\u003c/div>\u003cdiv class=\"psec-body\">\u003cdiv data-testid=\"speed-editor\">\u003cdiv class=\"group\">\u003cdiv class=\"speed-row\">\u003cbutton class=\"small-btn\" data-testid=\"insp-speed-0.25\">0.25×\u003c/button>\u003cbutton class=\"small-btn\" data-testid=\"insp-speed-0.5\">0.5×\u003c/button>\u003cbutton class=\"small-btn\" data-testid=\"insp-speed-0.75\">0.75×\u003c/button>\u003cbutton class=\"small-btn active\" data-testid=\"insp-speed-1\">1×\u003c/button>\u003cbutton class=\"small-btn\" data-testid=\"insp-speed-1.25\">1.25×\u003c/button>\u003cbutton class=\"small-btn\" data-testid=\"insp-speed-1.5\">1.5×\u003c/button>\u003cbutton class=\"small-btn\" data-testid=\"insp-speed-2\">2×\u003c/button>\u003cbutton class=\"small-btn\" data-testid=\"insp-speed-3\">3×\u003c/button>\u003cbutton class=\"small-btn\" data-testid=\"insp-speed-4\">4×\u003c/button>\u003c/div>\u003cdiv class=\"field-row\">\u003clabel class=\"field num-field\" data-scrub=\"insp-speed-custom\">\u003cspan class=\"k\">×\u003c/span>\u003cinput class=\"v\" data-testid=\"insp-speed-custom\" inputmode=\"decimal\" type=\"text\" value=\"1\">\u003c/label>\u003c/div>\u003clabel class=\"check-row\">\u003cinput data-testid=\"insp-keep-pitch\" type=\"checkbox\" checked=\"\">Keep pitch\u003c/label>\u003c/div>\u003cdiv class=\"group\" data-testid=\"speed-ramp-editor\">\u003cdiv class=\"speed-row\">\u003cbutton class=\"small-btn active\" data-testid=\"insp-ramp-none\" disabled=\"\">No ramp\u003c/button>\u003cbutton class=\"small-btn\" data-testid=\"insp-ramp-montage\">Montage\u003c/button>\u003cbutton class=\"small-btn\" data-testid=\"insp-ramp-hero\">Hero\u003c/button>\u003cbutton class=\"small-btn\" data-testid=\"insp-ramp-bullet\">Bullet\u003c/button>\u003cbutton class=\"small-btn\" data-testid=\"insp-ramp-flashIn\">Flash in\u003c/button>\u003cbutton class=\"small-btn\" data-testid=\"insp-ramp-flashOut\">Flash out\u003c/button>\u003c/div>\u003cdiv class=\"speed-row\">\u003cbutton class=\"small-btn\" data-testid=\"insp-ramp-add\" disabled=\"\">Add a speed key at the playhead\u003c/button>\u003c/div>\u003clabel class=\"check-row\">\u003cinput data-testid=\"insp-reverse\" type=\"checkbox\">Play backwards\u003c/label>\u003c/div>\u003c/div>\u003c/div>\u003c/section>\u003csection class=\"psec\" data-testid=\"insp-sec-advanced\" data-section=\"advanced\" data-open=\"false\">\u003cdiv class=\"psec-head\">\u003cbutton class=\"psec-title\" data-testid=\"insp-sec-advanced-toggle\">\u000174\u0002Advanced\u003c/button>\u003c/div>\u003cdiv class=\"psec-body\" hidden=\"\">\u003cdiv class=\"group\">\u003cdiv class=\"group-label\">Name\u003c/div>\u003clabel class=\"field num-field\">\u003cspan class=\"k\">Item\u003c/span>\u003cinput class=\"v\" data-testid=\"insp-name\" placeholder=\"DJI 0063\" type=\"text\" value=\"\">\u003c/label>\u003clabel class=\"field num-field\">\u003cspan class=\"k\">Media\u003c/span>\u003cinput class=\"v\" data-testid=\"insp-media-name\" type=\"text\" value=\"DJI 0063\">\u003c/label>\u003c/div>\u003cdiv class=\"group\">\u003cdiv class=\"kv-row\">\u003cspan class=\"muted\">Type\u003c/span>\u003cspan class=\"mono small\" data-testid=\"insp-type\">Clip\u003c/span>\u003c/div>\u003cdiv class=\"kv-row\">\u003cspan class=\"muted\">Track\u003c/span>\u003cspan class=\"mono small\" data-testid=\"insp-track\">Main\u003c/span>\u003c/div>\u003cdiv class=\"kv-row\">\u003cspan class=\"muted\">Start\u003c/span>\u003cspan class=\"mono small\" data-testid=\"insp-start\">00:00:07:00\u003c/span>\u003c/div>\u003cdiv class=\"kv-row\">\u003cspan class=\"muted\">Duration\u003c/span>\u003cspan class=\"mono small\" data-testid=\"insp-duration\">7.00s\u003c/span>\u003c/div>\u003cdiv class=\"kv-row\">\u003cspan class=\"muted\">Media\u003c/span>\u003cspan class=\"mono small\" data-testid=\"insp-media\">DJI 0063\u003c/span>\u003c/div>\u003cdiv class=\"kv-row\">\u003cspan class=\"muted\">Source in\u003c/span>\u003cspan class=\"mono small\" data-testid=\"insp-in\">00:00:09:42\u003c/span>\u003c/div>\u003cdiv class=\"kv-row\">\u003cspan class=\"muted\">Source out\u003c/span>\u003cspan class=\"mono small\" data-testid=\"insp-out\">00:00:16:42\u003c/span>\u003c/div>\u003c/div>\u003c/div>\u003c/section>\u003c/div>\u003c/div>\u003c/aside>","width":440,"height":590,"ancestors":[{"tag":"div","cls":"app","attrs":{},"vars":"--side-col:clamp(240px, 440px, 40vw)"}]},"effects":{"html":"\u003caside class=\"library\" data-testid=\"effects-library\" data-source=\"sample\">\u003cdiv class=\"lib-head\">Effects\u003c/div>\u003cdiv class=\"lib-section\">\u003cdiv class=\"music-filters\">\u003cdiv class=\"tr-search\">\u003cinput class=\"field input\" data-testid=\"effects-search\" placeholder=\"Search filters and effects\" value=\"\">\u003c/div>\u003cdiv class=\"muted small\" data-testid=\"effects-target\">On DJI 0063\u003c/div>\u003cbutton class=\"btn\" data-testid=\"import-lut\">Import LUT (.cube)\u003c/button>\u003c/div>\u003cdiv class=\"lib-label\">Filters\u003c/div>\u003cdiv class=\"grid2 fx-grid\" data-testid=\"filters-grid\">\u003cdiv class=\"tile fx-tile\" data-testid=\"filter-tile\" data-look=\"none\">\u003cdiv class=\"thumb fx-thumb fx-none\" data-testid=\"filter-thumb\">\u000177\u0002\u003c/div>\u003cdiv class=\"tile-name\">None\u003c/div>\u003c/div>\u003cdiv class=\"tile fx-tile\" data-testid=\"filter-tile\" data-look=\"natural\">\u003cdiv class=\"thumb fx-thumb\" data-testid=\"filter-thumb\">\u003cimg style=\";width:110px;height:61.875px\" src=\"\u000178\u0002\">\u003c/div>\u003cdiv class=\"tile-name\">Natural\u003c/div>\u003c/div>\u003cdiv class=\"tile fx-tile active\" data-testid=\"filter-tile\" data-look=\"warm\" data-active=\"true\">\u003cdiv class=\"thumb fx-thumb\" data-testid=\"filter-thumb\">\u003cimg style=\";width:110px;height:61.875px\" src=\"\u000179\u0002\">\u003c/div>\u003cdiv class=\"tile-name\">Warm\u003c/div>\u003c/div>\u003cdiv class=\"tile fx-tile\" data-testid=\"filter-tile\" data-look=\"cool\">\u003cdiv class=\"thumb fx-thumb\" data-testid=\"filter-thumb\">\u003cimg style=\";width:110px;height:61.875px\" src=\"\u000180\u0002\">\u003c/div>\u003cdiv class=\"tile-name\">Cool\u003c/div>\u003c/div>\u003cdiv class=\"tile fx-tile\" data-testid=\"filter-tile\" data-look=\"vintage\">\u003cdiv class=\"thumb fx-thumb\" data-testid=\"filter-thumb\">\u003cimg style=\";width:110px;height:61.875px\" src=\"\u000181\u0002\">\u003c/div>\u003cdiv class=\"tile-name\">Vintage\u003c/div>\u003c/div>\u003cdiv class=\"tile fx-tile\" data-testid=\"filter-tile\" data-look=\"film\">\u003cdiv class=\"thumb fx-thumb\" data-testid=\"filter-thumb\">\u003cimg style=\";width:110px;height:61.875px\" src=\"\u000182\u0002\">\u003c/div>\u003cdiv class=\"tile-name\">Film\u003c/div>\u003c/div>\u003cdiv class=\"tile fx-tile\" data-testid=\"filter-tile\" data-look=\"teal-orange\">\u003cdiv class=\"thumb fx-thumb\" data-testid=\"filter-thumb\">\u003cimg style=\";width:110px;height:61.875px\" src=\"\u000183\u0002\">\u003c/div>\u003cdiv class=\"tile-name\">Teal &amp; Orange\u003c/div>\u003c/div>\u003cdiv class=\"tile fx-tile\" data-testid=\"filter-tile\" data-look=\"bw\">\u003cdiv class=\"thumb fx-thumb\" data-testid=\"filter-thumb\">\u003cimg style=\";width:110px;height:61.875px\" src=\"\u000184\u0002\">\u003c/div>\u003cdiv class=\"tile-name\">B&amp;W\u003c/div>\u003c/div>\u003cdiv class=\"tile fx-tile\" data-testid=\"filter-tile\" data-look=\"noir\">\u003cdiv class=\"thumb fx-thumb\" data-testid=\"filter-thumb\">\u003cimg style=\";width:110px;height:61.875px\" src=\"\u000185\u0002\">\u003c/div>\u003cdiv class=\"tile-name\">Noir\u003c/div>\u003c/div>\u003cdiv class=\"tile fx-tile\" data-testid=\"filter-tile\" data-look=\"fade\">\u003cdiv class=\"thumb fx-thumb\" data-testid=\"filter-thumb\">\u003cimg style=\";width:110px;height:61.875px\" src=\"\u000186\u0002\">\u003c/div>\u003cdiv class=\"tile-name\">Fade\u003c/div>\u003c/div>\u003cdiv class=\"tile fx-tile\" data-testid=\"filter-tile\" data-look=\"vivid\">\u003cdiv class=\"thumb fx-thumb\" data-testid=\"filter-thumb\">\u003cimg style=\";width:110px;height:61.875px\" src=\"\u000187\u0002\">\u003c/div>\u003cdiv class=\"tile-name\">Vivid\u003c/div>\u003c/div>\u003cdiv class=\"tile fx-tile\" data-testid=\"filter-tile\" data-look=\"moody\">\u003cdiv class=\"thumb fx-thumb\" data-testid=\"filter-thumb\">\u003cimg style=\";width:110px;height:61.875px\" src=\"\u000188\u0002\">\u003c/div>\u003cdiv class=\"tile-name\">Moody\u003c/div>\u003c/div>\u003cdiv class=\"tile fx-tile\" data-testid=\"filter-tile\" data-look=\"sepia\">\u003cdiv class=\"thumb fx-thumb\" data-testid=\"filter-thumb\">\u003cimg style=\";width:110px;height:61.875px\" src=\"\u000189\u0002\">\u003c/div>\u003cdiv class=\"tile-name\">Sepia\u003c/div>\u003c/div>\u003cdiv class=\"tile fx-tile\" data-testid=\"filter-tile\" data-look=\"cinematic\">\u003cdiv class=\"thumb fx-thumb\" data-testid=\"filter-thumb\">\u003cimg style=\";width:110px;height:61.875px\" src=\"\u000190\u0002\">\u003c/div>\u003cdiv class=\"tile-name\">Cinematic\u003c/div>\u003c/div>\u003cdiv class=\"tile fx-tile\" data-testid=\"filter-tile\" data-look=\"pastel\">\u003cdiv class=\"thumb fx-thumb\" data-testid=\"filter-thumb\">\u003cimg style=\";width:110px;height:61.875px\" src=\"\u000191\u0002\">\u003c/div>\u003cdiv class=\"tile-name\">Pastel\u003c/div>\u003c/div>\u003cdiv class=\"tile fx-tile\" data-testid=\"filter-tile\" data-look=\"golden\">\u003cdiv class=\"thumb fx-thumb\" data-testid=\"filter-thumb\">\u003cimg style=\";width:110px;height:61.875px\" src=\"\u000192\u0002\">\u003c/div>\u003cdiv class=\"tile-name\">Golden hour\u003c/div>\u003c/div>\u003cdiv class=\"tile fx-tile\" data-testid=\"filter-tile\" data-look=\"arctic\">\u003cdiv class=\"thumb fx-thumb\" data-testid=\"filter-thumb\">\u003cimg style=\";width:110px;height:61.875px\" src=\"\u000193\u0002\">\u003c/div>\u003cdiv class=\"tile-name\">Arctic\u003c/div>\u003c/div>\u003c/div>\u003c/div>\u003c/aside>","width":272,"height":590,"ancestors":[{"tag":"div","cls":"app","attrs":{},"vars":"--side-col:clamp(240px, 440px, 40vw)"}]},"menu":{"html":"\u003cdiv class=\"ctx-menu\" data-testid=\"context-menu\" style=\"\">\u003cdiv data-testid=\"menu-add-to-chat\" class=\"ctx-item active\">\u003cspan class=\"ctx-check\">\u003c/span>\u003cspan class=\"ctx-label\">Add to chat\u003c/span>\u003cspan class=\"ctx-key\">⌘L\u003c/span>\u003c/div>\u003cdiv class=\"ctx-sep\">\u003c/div>\u003cdiv data-testid=\"menu-split\" class=\"ctx-item disabled\">\u003cspan class=\"ctx-check\">\u003c/span>\u003cspan class=\"ctx-label\">Split\u003c/span>\u003cspan class=\"ctx-key\">S\u003c/span>\u003c/div>\u003cdiv class=\"ctx-sep\">\u003c/div>\u003cdiv data-testid=\"menu-copy\" class=\"ctx-item\">\u003cspan class=\"ctx-check\">\u003c/span>\u003cspan class=\"ctx-label\">Copy\u003c/span>\u003cspan class=\"ctx-key\">⌘C\u003c/span>\u003c/div>\u003cdiv data-testid=\"menu-paste\" class=\"ctx-item disabled\">\u003cspan class=\"ctx-check\">\u003c/span>\u003cspan class=\"ctx-label\">Paste\u003c/span>\u003cspan class=\"ctx-key\">⌘V\u003c/span>\u003c/div>\u003cdiv data-testid=\"menu-duplicate\" class=\"ctx-item\">\u003cspan class=\"ctx-check\">\u003c/span>\u003cspan class=\"ctx-label\">Duplicate\u003c/span>\u003cspan class=\"ctx-key\">⌘D\u003c/span>\u003c/div>\u003cdiv class=\"ctx-sep\">\u003c/div>\u003cdiv data-testid=\"menu-delete\" class=\"ctx-item danger\">\u003cspan class=\"ctx-check\">\u003c/span>\u003cspan class=\"ctx-label\">Delete\u003c/span>\u003cspan class=\"ctx-key\">⌫\u003c/span>\u003c/div>\u003cdiv data-testid=\"menu-ripple-delete\" class=\"ctx-item danger\">\u003cspan class=\"ctx-check\">\u003c/span>\u003cspan class=\"ctx-label\">Ripple delete\u003c/span>\u003cspan class=\"ctx-key\">⇧⌫\u003c/span>\u003c/div>\u003cdiv class=\"ctx-sep\">\u003c/div>\u003cdiv data-testid=\"menu-speed\" class=\"ctx-item\">\u003cspan class=\"ctx-check\">\u003c/span>\u003cspan class=\"ctx-label\">Speed\u003c/span>\u000194\u0002\u003c/div>\u003cdiv data-testid=\"menu-rename\" class=\"ctx-item\">\u003cspan class=\"ctx-check\">\u003c/span>\u003cspan class=\"ctx-label\">Rename\u003c/span>\u003c/div>\u003cdiv data-testid=\"menu-replace-media\" class=\"ctx-item\">\u003cspan class=\"ctx-check\">\u003c/span>\u003cspan class=\"ctx-label\">Replace media\u003c/span>\u000194\u0002\u003c/div>\u003cdiv data-testid=\"menu-show-in-media\" class=\"ctx-item\">\u003cspan class=\"ctx-check\">\u003c/span>\u003cspan class=\"ctx-label\">Show in Media\u003c/span>\u003c/div>\u003cdiv data-testid=\"menu-reveal\" class=\"ctx-item\">\u003cspan class=\"ctx-check\">\u003c/span>\u003cspan class=\"ctx-label\">Reveal in Finder\u003c/span>\u003c/div>\u003cdiv class=\"ctx-sep\">\u003c/div>\u003cdiv data-testid=\"menu-lock\" class=\"ctx-item\">\u003cspan class=\"ctx-check\">\u003c/span>\u003cspan class=\"ctx-label\">Lock\u003c/span>\u003c/div>\u003cdiv class=\"ctx-sep\">\u003c/div>\u003cdiv data-testid=\"menu-nest\" class=\"ctx-item disabled\">\u003cspan class=\"ctx-check\">\u003c/span>\u003cspan class=\"ctx-label\">Nest into a sequence\u003c/span>\u003c/div>\u003c/div>","width":220,"height":400,"ancestors":[{"tag":"div","cls":"app","attrs":{},"vars":"--side-col:clamp(240px, 440px, 40vw)"}]}},"pool":["\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-mouse-pointer2\">\u003cpath d=\"M4.037 4.688a.495.495 0 0 1 .651-.651l16 6.5a.5.5 0 0 1-.063.947l-6.124 1.58a2 2 0 0 0-1.438 1.435l-1.579 6.126a.5.5 0 0 1-.947.063z\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-paperclip\">\u003cpath d=\"m21.44 11.05-9.19 9.19a6 6 0 0 1-8.49-8.49l8.57-8.57A4 4 0 1 1 18 8.84l-8.59 8.57a2 2 0 0 1-2.83-2.83l8.49-8.48\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-at-sign\">\u003ccircle cx=\"12\" cy=\"12\" r=\"4\">\u003c/circle>\u003cpath d=\"M16 8v5a3 3 0 0 0 6 0v-1a10 10 0 1 0-4 8\">\u003c/path>\u003c/svg>","\u003csvg class=\"provider-logo\" preserveAspectRatio=\"xMidYMid\" viewBox=\"0 0 256 257\" fill=\"#d97757\">\u003cpath d=\"m50.228 170.321 50.357-28.257.843-2.463-.843-1.361h-2.462l-8.426-.518-28.775-.778-24.952-1.037-24.175-1.296-6.092-1.297L0 125.796l.583-3.759 5.12-3.434 7.324.648 16.202 1.101 24.304 1.685 17.629 1.037 26.118 2.722h4.148l.583-1.685-1.426-1.037-1.101-1.037-25.147-17.045-27.22-18.017-14.258-10.37-7.713-5.25-3.888-4.925-1.685-10.758 7-7.713 9.397.649 2.398.648 9.527 7.323 20.35 15.75L94.817 91.9l3.889 3.24 1.555-1.102.195-.777-1.75-2.917-14.453-26.118-15.425-26.572-6.87-11.018-1.814-6.61c-.648-2.723-1.102-4.991-1.102-7.778l7.972-10.823L71.42 0 82.05 1.426l4.472 3.888 6.61 15.101 10.694 23.786 16.591 32.34 4.861 9.592 2.592 8.879.973 2.722h1.685v-1.556l1.36-18.211 2.528-22.36 2.463-28.776.843-8.1 4.018-9.722 7.971-5.25 6.222 2.981 5.12 7.324-.713 4.73-3.046 19.768-5.962 30.98-3.889 20.739h2.268l2.593-2.593 10.499-13.934 17.628-22.036 7.778-8.749 9.073-9.657 5.833-4.601h11.018l8.1 12.055-3.628 12.443-11.342 14.388-9.398 12.184-13.48 18.147-8.426 14.518.778 1.166 2.01-.194 30.46-6.481 16.462-2.982 19.637-3.37 8.88 4.148.971 4.213-3.5 8.62-20.998 5.184-24.628 4.926-36.682 8.685-.454.324.519.648 16.526 1.555 7.065.389h17.304l32.21 2.398 8.426 5.574 5.055 6.805-.843 5.184-12.962 6.611-17.498-4.148-40.83-9.721-14-3.5h-1.944v1.167l11.666 11.406 21.387 19.314 26.767 24.887 1.36 6.157-3.434 4.86-3.63-.518-23.526-17.693-9.073-7.972-20.545-17.304h-1.36v1.814l4.73 6.935 25.017 37.59 1.296 11.536-1.814 3.76-6.481 2.268-7.13-1.297-14.647-20.544-15.1-23.138-12.185-20.739-1.49.843-7.194 77.448-3.37 3.953-7.778 2.981-6.48-4.925-3.436-7.972 3.435-15.749 4.148-20.544 3.37-16.333 3.046-20.285 1.815-6.74-.13-.454-1.49.194-15.295 20.999-23.267 31.433-18.406 19.702-4.407 1.75-7.648-3.954.713-7.064 4.277-6.286 25.47-32.405 15.36-20.092 9.917-11.6-.065-1.686h-.583L44.07 198.125l-12.055 1.555-5.185-4.86.648-7.972 2.463-2.593 20.35-13.999-.064.065Z\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-chevron-down choice-caret\">\u003cpath d=\"m6 9 6 6 6-6\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-gauge\">\u003cpath d=\"m12 14 4-4\">\u003c/path>\u003cpath d=\"M3.34 19a10 10 0 1 1 17.32 0\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-sparkles\">\u003cpath d=\"M9.937 15.5A2 2 0 0 0 8.5 14.063l-6.135-1.582a.5.5 0 0 1 0-.962L8.5 9.936A2 2 0 0 0 9.937 8.5l1.582-6.135a.5.5 0 0 1 .963 0L14.063 8.5A2 2 0 0 0 15.5 9.937l6.135 1.581a.5.5 0 0 1 0 .964L15.5 14.063a2 2 0 0 0-1.437 1.437l-1.582 6.135a.5.5 0 0 1-.963 0z\">\u003c/path>\u003cpath d=\"M20 3v4\">\u003c/path>\u003cpath d=\"M22 5h-4\">\u003c/path>\u003cpath d=\"M4 17v2\">\u003c/path>\u003cpath d=\"M5 18H3\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-arrow-up\">\u003cpath d=\"m5 12 7-7 7 7\">\u003c/path>\u003cpath d=\"M12 19V5\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-clapperboard\">\u003cpath d=\"M20.2 6 3 11l-.9-2.4c-.3-1.1.3-2.2 1.3-2.5l13.5-4c1.1-.3 2.2.3 2.5 1.3Z\">\u003c/path>\u003cpath d=\"m6.2 5.3 3.1 3.9\">\u003c/path>\u003cpath d=\"m12.4 3.4 3.1 4\">\u003c/path>\u003cpath d=\"M3 11h18v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-pencil\">\u003cpath d=\"M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z\">\u003c/path>\u003cpath d=\"m15 5 4 4\">\u003c/path>\u003c/svg>","\u003csvg class=\"wordmark-mark\" viewBox=\"280 230 464 562\">\u003cdefs>\u003cmask id=\"_r_0_\" maskUnits=\"userSpaceOnUse\" x=\"0\" y=\"0\" width=\"1024\" height=\"1024\">\u003crect width=\"1024\" height=\"1024\" fill=\"#fff\">\u003c/rect>\u003cpath d=\"M270 506 L466 403\" stroke=\"#000\" stroke-width=\"26\">\u003c/path>\u003c/mask>\u003c/defs>\u003cpath d=\"M368 318 V560 A144 144 0 0 0 656 560 V318\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"128\" stroke-linecap=\"round\" mask=\"url(#_r_0_)\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-panel-left\">\u003crect width=\"18\" height=\"18\" x=\"3\" y=\"3\" rx=\"2\">\u003c/rect>\u003cpath d=\"M9 3v18\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-panel-bottom\">\u003crect width=\"18\" height=\"18\" x=\"3\" y=\"3\" rx=\"2\">\u003c/rect>\u003cpath d=\"M3 15h18\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-panel-right\">\u003crect width=\"18\" height=\"18\" x=\"3\" y=\"3\" rx=\"2\">\u003c/rect>\u003cpath d=\"M15 3v18\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-focus\">\u003ccircle cx=\"12\" cy=\"12\" r=\"3\">\u003c/circle>\u003cpath d=\"M3 7V5a2 2 0 0 1 2-2h2\">\u003c/path>\u003cpath d=\"M17 3h2a2 2 0 0 1 2 2v2\">\u003c/path>\u003cpath d=\"M21 17v2a2 2 0 0 1-2 2h-2\">\u003c/path>\u003cpath d=\"M7 21H5a2 2 0 0 1-2-2v-2\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-check\">\u003cpath d=\"M20 6 9 17l-5-5\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-undo2\">\u003cpath d=\"M9 14 4 9l5-5\">\u003c/path>\u003cpath d=\"M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5a5.5 5.5 0 0 1-5.5 5.5H11\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-redo2\">\u003cpath d=\"m15 14 5-5-5-5\">\u003c/path>\u003cpath d=\"M20 9H9.5A5.5 5.5 0 0 0 4 14.5A5.5 5.5 0 0 0 9.5 20H13\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-share\">\u003cpath d=\"M4 12v8a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-8\">\u003c/path>\u003cpolyline points=\"16 6 12 2 8 6\">\u003c/polyline>\u003cline x1=\"12\" x2=\"12\" y1=\"2\" y2=\"15\">\u003c/line>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-settings\">\u003cpath d=\"M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z\">\u003c/path>\u003ccircle cx=\"12\" cy=\"12\" r=\"3\">\u003c/circle>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-x\">\u003cpath d=\"M18 6 6 18\">\u003c/path>\u003cpath d=\"m6 6 12 12\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-film\">\u003crect width=\"18\" height=\"18\" x=\"3\" y=\"3\" rx=\"2\">\u003c/rect>\u003cpath d=\"M7 3v18\">\u003c/path>\u003cpath d=\"M3 7.5h4\">\u003c/path>\u003cpath d=\"M3 12h18\">\u003c/path>\u003cpath d=\"M3 16.5h4\">\u003c/path>\u003cpath d=\"M17 3v18\">\u003c/path>\u003cpath d=\"M17 7.5h4\">\u003c/path>\u003cpath d=\"M17 16.5h4\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-scroll-text\">\u003cpath d=\"M15 12h-5\">\u003c/path>\u003cpath d=\"M15 8h-5\">\u003c/path>\u003cpath d=\"M19 17V5a2 2 0 0 0-2-2H4\">\u003c/path>\u003cpath d=\"M8 21h12a2 2 0 0 0 2-2v-1a1 1 0 0 0-1-1H11a1 1 0 0 0-1 1v1a2 2 0 1 1-4 0V5a2 2 0 1 0-4 0v2a1 1 0 0 0 1 1h3\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-type\">\u003cpolyline points=\"4 7 4 4 20 4 20 7\">\u003c/polyline>\u003cline x1=\"9\" x2=\"15\" y1=\"20\" y2=\"20\">\u003c/line>\u003cline x1=\"12\" x2=\"12\" y1=\"4\" y2=\"20\">\u003c/line>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-shapes\">\u003cpath d=\"M8.3 10a.7.7 0 0 1-.626-1.079L11.4 3a.7.7 0 0 1 1.198-.043L16.3 8.9a.7.7 0 0 1-.572 1.1Z\">\u003c/path>\u003crect x=\"3\" y=\"14\" width=\"7\" height=\"7\" rx=\"1\">\u003c/rect>\u003ccircle cx=\"17.5\" cy=\"17.5\" r=\"3.5\">\u003c/circle>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-music\">\u003cpath d=\"M9 18V5l12-2v13\">\u003c/path>\u003ccircle cx=\"6\" cy=\"18\" r=\"3\">\u003c/circle>\u003ccircle cx=\"18\" cy=\"16\" r=\"3\">\u003c/circle>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-audio-waveform\">\u003cpath d=\"M2 13a2 2 0 0 0 2-2V7a2 2 0 0 1 4 0v13a2 2 0 0 0 4 0V4a2 2 0 0 1 4 0v13a2 2 0 0 0 4 0v-4a2 2 0 0 1 2-2\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-blend\">\u003ccircle cx=\"9\" cy=\"9\" r=\"7\">\u003c/circle>\u003ccircle cx=\"15\" cy=\"15\" r=\"7\">\u003c/circle>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-palette\">\u003ccircle cx=\"13.5\" cy=\"6.5\" r=\".5\" fill=\"currentColor\">\u003c/circle>\u003ccircle cx=\"17.5\" cy=\"10.5\" r=\".5\" fill=\"currentColor\">\u003c/circle>\u003ccircle cx=\"8.5\" cy=\"7.5\" r=\".5\" fill=\"currentColor\">\u003c/circle>\u003ccircle cx=\"6.5\" cy=\"12.5\" r=\".5\" fill=\"currentColor\">\u003c/circle>\u003cpath d=\"M12 2C6.5 2 2 6.5 2 12s4.5 10 10 10c.926 0 1.648-.746 1.648-1.688 0-.437-.18-.835-.437-1.125-.29-.289-.438-.652-.438-1.125a1.64 1.64 0 0 1 1.668-1.668h1.996c3.051 0 5.555-2.503 5.555-5.554C21.965 6.012 17.461 2 12 2z\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-circle-dot\">\u003ccircle cx=\"12\" cy=\"12\" r=\"10\">\u003c/circle>\u003ccircle cx=\"12\" cy=\"12\" r=\"1\">\u003c/circle>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-swatch-book\">\u003cpath d=\"M11 17a4 4 0 0 1-8 0V5a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2Z\">\u003c/path>\u003cpath d=\"M16.7 13H19a2 2 0 0 1 2 2v4a2 2 0 0 1-2 2H7\">\u003c/path>\u003cpath d=\"M 7 17h.01\">\u003c/path>\u003cpath d=\"m11 8 2.3-2.3a2.4 2.4 0 0 1 3.404.004L18.6 7.6a2.4 2.4 0 0 1 .026 3.434L9.9 19.8\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-book-open\">\u003cpath d=\"M12 7v14\">\u003c/path>\u003cpath d=\"M3 18a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h5a4 4 0 0 1 4 4 4 4 0 0 1 4-4h5a1 1 0 0 1 1 1v13a1 1 0 0 1-1 1h-6a3 3 0 0 0-3 3 3 3 0 0 0-3-3z\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-message-square-text\">\u003cpath d=\"M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z\">\u003c/path>\u003cpath d=\"M13 8H7\">\u003c/path>\u003cpath d=\"M17 12H7\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-plus\">\u003cpath d=\"M5 12h14\">\u003c/path>\u003cpath d=\"M12 5v14\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-layout-grid\">\u003crect width=\"7\" height=\"7\" x=\"3\" y=\"3\" rx=\"1\">\u003c/rect>\u003crect width=\"7\" height=\"7\" x=\"14\" y=\"3\" rx=\"1\">\u003c/rect>\u003crect width=\"7\" height=\"7\" x=\"14\" y=\"14\" rx=\"1\">\u003c/rect>\u003crect width=\"7\" height=\"7\" x=\"3\" y=\"14\" rx=\"1\">\u003c/rect>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-list\">\u003cpath d=\"M3 12h.01\">\u003c/path>\u003cpath d=\"M3 18h.01\">\u003c/path>\u003cpath d=\"M3 6h.01\">\u003c/path>\u003cpath d=\"M8 12h13\">\u003c/path>\u003cpath d=\"M8 18h13\">\u003c/path>\u003cpath d=\"M8 6h13\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-audio-lines\">\u003cpath d=\"M2 10v3\">\u003c/path>\u003cpath d=\"M6 6v11\">\u003c/path>\u003cpath d=\"M10 3v18\">\u003c/path>\u003cpath d=\"M14 8v7\">\u003c/path>\u003cpath d=\"M18 5v13\">\u003c/path>\u003cpath d=\"M22 10v3\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-skip-back\">\u003cpolygon points=\"19 20 9 12 19 4 19 20\">\u003c/polygon>\u003cline x1=\"5\" x2=\"5\" y1=\"19\" y2=\"5\">\u003c/line>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-step-back\">\u003cline x1=\"18\" x2=\"18\" y1=\"20\" y2=\"4\">\u003c/line>\u003cpolygon points=\"14,20 4,12 14,4\">\u003c/polygon>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-play\">\u003cpolygon points=\"6 3 20 12 6 21 6 3\">\u003c/polygon>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-step-forward\">\u003cline x1=\"6\" x2=\"6\" y1=\"4\" y2=\"20\">\u003c/line>\u003cpolygon points=\"10,4 20,12 10,20\">\u003c/polygon>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-skip-forward\">\u003cpolygon points=\"5 4 15 12 5 20 5 4\">\u003c/polygon>\u003cline x1=\"19\" x2=\"19\" y1=\"5\" y2=\"19\">\u003c/line>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-square-dashed-mouse-pointer\">\u003cpath d=\"M12.034 12.681a.498.498 0 0 1 .647-.647l9 3.5a.5.5 0 0 1-.033.943l-3.444 1.068a1 1 0 0 0-.66.66l-1.067 3.443a.5.5 0 0 1-.943.033z\">\u003c/path>\u003cpath d=\"M5 3a2 2 0 0 0-2 2\">\u003c/path>\u003cpath d=\"M19 3a2 2 0 0 1 2 2\">\u003c/path>\u003cpath d=\"M5 21a2 2 0 0 1-2-2\">\u003c/path>\u003cpath d=\"M9 3h1\">\u003c/path>\u003cpath d=\"M9 21h2\">\u003c/path>\u003cpath d=\"M14 3h1\">\u003c/path>\u003cpath d=\"M3 9v1\">\u003c/path>\u003cpath d=\"M21 9v2\">\u003c/path>\u003cpath d=\"M3 14v1\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-hand\">\u003cpath d=\"M18 11V6a2 2 0 0 0-2-2a2 2 0 0 0-2 2\">\u003c/path>\u003cpath d=\"M14 10V4a2 2 0 0 0-2-2a2 2 0 0 0-2 2v2\">\u003c/path>\u003cpath d=\"M10 10.5V6a2 2 0 0 0-2-2a2 2 0 0 0-2 2v8\">\u003c/path>\u003cpath d=\"M18 8a2 2 0 1 1 4 0v6a8 8 0 0 1-8 8h-2c-2.8 0-4.5-.86-5.99-2.34l-3.6-3.6a2 2 0 0 1 2.83-2.82L7 15\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-maximize\">\u003cpath d=\"M8 3H5a2 2 0 0 0-2 2v3\">\u003c/path>\u003cpath d=\"M21 8V5a2 2 0 0 0-2-2h-3\">\u003c/path>\u003cpath d=\"M3 16v3a2 2 0 0 0 2 2h3\">\u003c/path>\u003cpath d=\"M16 21h3a2 2 0 0 0 2-2v-3\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-square-pen\">\u003cpath d=\"M12 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7\">\u003c/path>\u003cpath d=\"M18.375 2.625a1 1 0 0 1 3 3l-9.013 9.014a2 2 0 0 1-.853.505l-2.873.84a.5.5 0 0 1-.62-.62l.84-2.873a2 2 0 0 1 .506-.852z\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-fold-vertical\">\u003cpath d=\"M12 22v-6\">\u003c/path>\u003cpath d=\"M12 8V2\">\u003c/path>\u003cpath d=\"M4 12H2\">\u003c/path>\u003cpath d=\"M10 12H8\">\u003c/path>\u003cpath d=\"M16 12h-2\">\u003c/path>\u003cpath d=\"M22 12h-2\">\u003c/path>\u003cpath d=\"m15 19-3-3-3 3\">\u003c/path>\u003cpath d=\"m15 5-3 3-3-3\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-clipboard-list\">\u003crect width=\"8\" height=\"4\" x=\"8\" y=\"2\" rx=\"1\" ry=\"1\">\u003c/rect>\u003cpath d=\"M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2\">\u003c/path>\u003cpath d=\"M12 11h4\">\u003c/path>\u003cpath d=\"M12 16h4\">\u003c/path>\u003cpath d=\"M8 11h.01\">\u003c/path>\u003cpath d=\"M8 16h.01\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-pencil-line\">\u003cpath d=\"M12 20h9\">\u003c/path>\u003cpath d=\"M16.376 3.622a1 1 0 0 1 3.002 3.002L7.368 18.635a2 2 0 0 1-.855.506l-2.872.838a.5.5 0 0 1-.62-.62l.838-2.872a2 2 0 0 1 .506-.854z\">\u003c/path>\u003cpath d=\"m15 5 3 3\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-chevron-right step-chev\">\u003cpath d=\"m9 18 6-6-6-6\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-chevron-down\">\u003cpath d=\"m6 9 6 6 6-6\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-copy\">\u003crect width=\"14\" height=\"14\" x=\"8\" y=\"8\" rx=\"2\" ry=\"2\">\u003c/rect>\u003cpath d=\"M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-slice\">\u003cpath d=\"M11 16.586V19a1 1 0 0 1-1 1H2L18.37 3.63a1 1 0 1 1 3 3l-9.663 9.663a1 1 0 0 1-1.414 0L8 14\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-move-horizontal\">\u003cpath d=\"m18 8 4 4-4 4\">\u003c/path>\u003cpath d=\"M2 12h20\">\u003c/path>\u003cpath d=\"m6 8-4 4 4 4\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-columns2\">\u003crect width=\"18\" height=\"18\" x=\"3\" y=\"3\" rx=\"2\">\u003c/rect>\u003cpath d=\"M12 3v18\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-scissors\">\u003ccircle cx=\"6\" cy=\"6\" r=\"3\">\u003c/circle>\u003cpath d=\"M8.12 8.12 12 12\">\u003c/path>\u003cpath d=\"M20 4 8.12 15.88\">\u003c/path>\u003ccircle cx=\"6\" cy=\"18\" r=\"3\">\u003c/circle>\u003cpath d=\"M14.8 14.8 20 20\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-trash2\">\u003cpath d=\"M3 6h18\">\u003c/path>\u003cpath d=\"M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6\">\u003c/path>\u003cpath d=\"M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2\">\u003c/path>\u003cline x1=\"10\" x2=\"10\" y1=\"11\" y2=\"17\">\u003c/line>\u003cline x1=\"14\" x2=\"14\" y1=\"11\" y2=\"17\">\u003c/line>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-magnet\">\u003cpath d=\"m6 15-4-4 6.75-6.77a7.79 7.79 0 0 1 11 11L13 22l-4-4 6.39-6.36a2.14 2.14 0 0 0-3-3L6 15\">\u003c/path>\u003cpath d=\"m5 8 4 4\">\u003c/path>\u003cpath d=\"m12 15 4 4\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-scan-line\">\u003cpath d=\"M3 7V5a2 2 0 0 1 2-2h2\">\u003c/path>\u003cpath d=\"M17 3h2a2 2 0 0 1 2 2v2\">\u003c/path>\u003cpath d=\"M21 17v2a2 2 0 0 1-2 2h-2\">\u003c/path>\u003cpath d=\"M7 21H5a2 2 0 0 1-2-2v-2\">\u003c/path>\u003cpath d=\"M7 12h10\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-link2\">\u003cpath d=\"M9 17H7A5 5 0 0 1 7 7h2\">\u003c/path>\u003cpath d=\"M15 7h2a5 5 0 1 1 0 10h-2\">\u003c/path>\u003cline x1=\"8\" x2=\"16\" y1=\"12\" y2=\"12\">\u003c/line>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-locate-fixed\">\u003cline x1=\"2\" x2=\"5\" y1=\"12\" y2=\"12\">\u003c/line>\u003cline x1=\"19\" x2=\"22\" y1=\"12\" y2=\"12\">\u003c/line>\u003cline x1=\"12\" x2=\"12\" y1=\"2\" y2=\"5\">\u003c/line>\u003cline x1=\"12\" x2=\"12\" y1=\"19\" y2=\"22\">\u003c/line>\u003ccircle cx=\"12\" cy=\"12\" r=\"7\">\u003c/circle>\u003ccircle cx=\"12\" cy=\"12\" r=\"3\">\u003c/circle>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-zoom-out\">\u003ccircle cx=\"11\" cy=\"11\" r=\"8\">\u003c/circle>\u003cline x1=\"21\" x2=\"16.65\" y1=\"21\" y2=\"16.65\">\u003c/line>\u003cline x1=\"8\" x2=\"14\" y1=\"11\" y2=\"11\">\u003c/line>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-zoom-in\">\u003ccircle cx=\"11\" cy=\"11\" r=\"8\">\u003c/circle>\u003cline x1=\"21\" x2=\"16.65\" y1=\"21\" y2=\"16.65\">\u003c/line>\u003cline x1=\"11\" x2=\"11\" y1=\"8\" y2=\"14\">\u003c/line>\u003cline x1=\"8\" x2=\"14\" y1=\"11\" y2=\"11\">\u003c/line>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-chevrons-left-right\">\u003cpath d=\"m9 7-5 5 5 5\">\u003c/path>\u003cpath d=\"m15 7 5 5-5 5\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-eye\">\u003cpath d=\"M2.062 12.348a1 1 0 0 1 0-.696 10.75 10.75 0 0 1 19.876 0 1 1 0 0 1 0 .696 10.75 10.75 0 0 1-19.876 0\">\u003c/path>\u003ccircle cx=\"12\" cy=\"12\" r=\"3\">\u003c/circle>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-lock-open\">\u003crect width=\"18\" height=\"11\" x=\"3\" y=\"11\" rx=\"2\" ry=\"2\">\u003c/rect>\u003cpath d=\"M7 11V7a5 5 0 0 1 9.9-1\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-sliders-horizontal\">\u003cline x1=\"21\" x2=\"14\" y1=\"4\" y2=\"4\">\u003c/line>\u003cline x1=\"10\" x2=\"3\" y1=\"4\" y2=\"4\">\u003c/line>\u003cline x1=\"21\" x2=\"12\" y1=\"12\" y2=\"12\">\u003c/line>\u003cline x1=\"8\" x2=\"3\" y1=\"12\" y2=\"12\">\u003c/line>\u003cline x1=\"21\" x2=\"16\" y1=\"20\" y2=\"20\">\u003c/line>\u003cline x1=\"12\" x2=\"3\" y1=\"20\" y2=\"20\">\u003c/line>\u003cline x1=\"14\" x2=\"14\" y1=\"2\" y2=\"6\">\u003c/line>\u003cline x1=\"8\" x2=\"8\" y1=\"10\" y2=\"14\">\u003c/line>\u003cline x1=\"16\" x2=\"16\" y1=\"18\" y2=\"22\">\u003c/line>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-volume2\">\u003cpath d=\"M11 4.702a.705.705 0 0 0-1.203-.498L6.413 7.587A1.4 1.4 0 0 1 5.416 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.416a1.4 1.4 0 0 1 .997.413l3.383 3.384A.705.705 0 0 0 11 19.298z\">\u003c/path>\u003cpath d=\"M16 9a5 5 0 0 1 0 6\">\u003c/path>\u003cpath d=\"M19.364 18.364a9 9 0 0 0 0-12.728\">\u003c/path>\u003c/svg>","data:image/png;base64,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","\u003csvg class=\"envelope\" data-testid=\"envelope\" data-keys=\"0\" viewBox=\"0 0 1679 100\" preserveAspectRatio=\"none\">\u003cpath class=\"env-line\" d=\"M0.0,25.00L1681.0,25.00\">\u003c/path>\u003c/svg>","data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAASwAAACWCAYAAABkW7XSAAAF2UlEQVR4AezU227bOhAFUOP8/0efvDhokNiWRJGcyyoKtLElcmbtYP/38IcAAQJJBBRWkqCMSYDA46Gw/BYQIJBGQGGliWp8UCcQyC6gsLInaH4CjQQUVqOwrUogu4DCyp6g+Qn8JVD0M4VVNFhrEagooLAqpmonAkUFFFbRYK1FoKKAwvorVZ8RIBBSQGGFjMVQBAj8JaCw/lLxGQECIQUUVshYDLVOwE2ZBBRWprTMSqC5gMJq/gtgfQKZBBRWprTMSqC5wGBhNdezPgECSwUU1lJulxEgMCKgsEb0vEuAwFIBhbWUO/VlhiewXUBhbY/AAAQIHBVQWEelPEeAwHYBhbU9AgMQiCcQdSKFFTUZcxEg8EtAYf0i8QEBAlEFFFbUZMxFgMAvAYX1i2T8AycQIDBHQGHNcXUqAQITBBTWBFRHEiAwR0BhzXF1ahcBey4VUFhLuV1GgMCIgMIa0fMuAQJLBRTWUm6XESAwIrC3sEYm9y4BAu0EFFa7yC1MIK+AwsqbnckJtBNQWO0i37WwewmMCyiscUMnECCwSEBhLYJ2DQEC4wIKa9zQCQQI/BSY9pPCmkbrYAIE7hZQWHeLOo8AgWkCCmsarYMJELhbQGHdLTp+nhMIEHghoLBewPiYAIF4AgorXiYmIkDghYDCegHjYwIrBNxxTkBhnfPyNAECGwUU1kZ8VxMgcE5AYZ3z8jQBAhsFUhfWRjdXEyCwQUBhbUB3JQEC1wQU1jU3bxEgsEFAYW1Ad+UFAa8Q+BJQWF8I/hIgkENAYeXIyZQECHwJKKwvBH8JEIgk8HoWhfXaxjcECAQTUFjBAjEOAQKvBRTWaxvfECAQTEBhBQtkfBwnEKgroLDqZmszAuUEFFa5SC1EoK6Awqqbrc3qC7TbUGG1i9zCBPIKKKy82ZmcQDsBhdUucgsTyCvQubDypmZyAk0FFFbT4K1NIKOAwsqYmpkJNBVQWE2D77a2fWsIKKwaOdqCQAsBhdUiZksSqCGgsGrkaAsCLQQOFVYLCUsSIBBeQGGFj8iABAg8BRTWU8K/BAiEF1BY4SNaPKDrCAQWUFiBwzEaAQI/BRTWTw8/ESAQWEBhBQ7HaATmCuQ7XWHly8zEBNoKKKy20VucQD4BhZUvMxMTaCugsC5H70UCBFYLKKzV4u4jQOCygMK6TOdFAgRWCyis1eLuyyhg5iACCitIEMYgQOCzgML6bOQJAgSCCCisIEEYgwCBzwIrCuvzFJ4gQIDAAQGFdQDJIwQIxBBQWDFyMAUBAgcEFNYBJI8cF/AkgZkCCmumrrMJELhVQGHdyukwAgRmCiismbrOJlBZYMNuCmsDuisJELgmoLCuuXmLAIENAgprA7orCRC4JqCwrrmNv+UEAgROCyis02ReIEBgl4DC2iXvXgIETgsorNNkXiBwVsDzdwkorLsknUOAwHQBhTWd2AUECNwloLDuknQOAQLTBRIU1nQDFxAgkERAYSUJypgECDweCstvAQECaQQUVpqoWgxqSQJvBRTWWx5fEiAQSUBhRUrDLAQIvBVQWG95fEmAwCyBK+cqrCtq3iFAYIuAwtrC7lICBK4IKKwrat4hQGCLgMLawj5+qRMIdBRQWB1TtzOBpAIKK2lwxibQUUBhdUzdzrkETPstoLC+KfyHAIHoAgorekLmI0DgW0BhfVP4DwEC0QXqF1b0BMxHgMBhAYV1mMqDBAjsFlBYuxNwPwEChwUU1mEqD8YXMGF1AYVVPWH7ESgkoLAKhWkVAtUFFFb1hO1HoJDAP4VVaCurECBQUkBhlYzVUgRqCiismrnaikBJAYVVMtaPS3mAQEoBhZUyNkMT6CmgsHrmbmsCKQUUVsrYDE3guEClJxVWpTTtQqC4gMIqHrD1CFQSUFiV0rQLgeICCutDwL4mQCCOgMKKk4VJCBD4IKCwPgD5mgCBOAIKK04WJtkt4P7wAgorfEQGJEDgKaCwnhL+JUAgvIDCCh+RAQkQeAr8DwAA//+Cw3OPAAAABklEQVQDAOx/AS0pote3AAAAAElFTkSuQmCC","\u003csvg class=\"envelope\" data-testid=\"envelope\" data-keys=\"0\" viewBox=\"0 0 172.10357142857143 100\" preserveAspectRatio=\"none\">\u003cpath class=\"env-line\" d=\"M0.0,25.00L174.1,25.00\">\u003c/path>\u003c/svg>","\u003csvg class=\"envelope\" data-testid=\"envelope\" data-keys=\"0\" viewBox=\"0 0 16.010714285714286 100\" preserveAspectRatio=\"none\">\u003cpath class=\"env-line\" d=\"M0.0,25.00L18.0,25.00\">\u003c/path>\u003c/svg>","\u003csvg class=\"envelope\" data-testid=\"envelope\" data-keys=\"0\" viewBox=\"0 0 46.028571428571425 100\" preserveAspectRatio=\"none\">\u003cpath class=\"env-line\" d=\"M0.0,25.00L48.0,25.00\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-chevron-right\">\u003cpath d=\"m9 18 6-6-6-6\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-diamond\">\u003cpath d=\"M2.7 10.3a2.41 2.41 0 0 0 0 3.41l7.59 7.59a2.41 2.41 0 0 0 3.41 0l7.59-7.59a2.41 2.41 0 0 0 0-3.41l-7.59-7.59a2.41 2.41 0 0 0-3.41 0Z\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-rotate-ccw\">\u003cpath d=\"M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8\">\u003c/path>\u003cpath d=\"M3 3v5h5\">\u003c/path>\u003c/svg>","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-ban\">\u003ccircle cx=\"12\" cy=\"12\" r=\"10\">\u003c/circle>\u003cpath d=\"m4.9 4.9 14.2 14.2\">\u003c/path>\u003c/svg>","data:image/jpeg;base64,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","data:image/jpeg;base64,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","data:image/jpeg;base64,/9j/4AAQSkZJRgABAQAAAQABAAD/4gHYSUNDX1BST0ZJTEUAAQEAAAHIAAAAAAQwAABtbnRyUkdCIFhZWiAH4AABAAEAAAAAAABhY3NwAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAQAA9tYAAQAAAADTLQAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAlkZXNjAAAA8AAAACRyWFlaAAABFAAAABRnWFlaAAABKAAAABRiWFlaAAABPAAAABR3dHB0AAABUAAAABRyVFJDAAABZAAAAChnVFJDAAABZAAAAChiVFJDAAABZAAAAChjcHJ0AAABjAAAADxtbHVjAAAAAAAAAAEAAAAMZW5VUwAAAAgAAAAcAHMAUgBHAEJYWVogAAAAAAAAb6IAADj1AAADkFhZWiAAAAAAAABimQAAt4UAABjaWFlaIAAAAAAAACSgAAAPhAAAts9YWVogAAAAAAAA9tYAAQAAAADTLXBhcmEAAAAAAAQAAAACZmYAAPKnAAANWQAAE9AAAApbAAAAAAAAAABtbHVjAAAAAAAAAAEAAAAMZW5VUwAAACAAAAAcAEcAbwBvAGcAbABlACAASQBuAGMALgAgADIAMAAxADb/2wBDAAkGBwgHBgkIBwgKCgkLDRYPDQwMDRsUFRAWIB0iIiAdHx8kKDQsJCYxJx8fLT0tMTU3Ojo6Iys/RD84QzQ5Ojf/2wBDAQoKCg0MDRoPDxo3JR8lNzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzf/wAARCAA+AG4DASIAAhEBAxEB/8QAGwAAAgMBAQEAAAAAAAAAAAAAAAUDBAYHAgH/xAA1EAABAgUDAgQDBgcBAAAAAAABAgMABAURYRITFAYxISJBcVGBkQcVMlOhsRZDUlSS0eGi/8QAGgEAAgMBAQAAAAAAAAAAAAAAAAMCBAUBBv/EACgRAAICAQIFBAIDAAAAAAAAAAECAAMRBBQSEyGh4QUxMlFBUmGBsf/aAAwDAQACEQMRAD8AqcfEHHxDXYxBx8Rf30r7SKuPiDj4hrx8QcfEG+htIq4+IOPiGvHxBx8Qb6G0irj4g4+Ia7GINjEG+htIq4+IOPiGvHxBx8Qb6G0irj4g4+Ia8fEHHxBvobSKuPiDj4hrx8QbGIN9DaRtx8QcfEM9jEVqhMS1OYL024ltI7A91H4AeseUF1h6CbpWsDJlXj4g4+IzbvWL3L1MyyOMPAIUfMc39IfUyv02oWRubDp8NDvhf2PYw1ueoyREpdp3OAZNx8QcfEM9iDYxCuc8fwJFnHxBx8RbnpiVkGt2ceQ0n0v3PsPWMdVurHXtTdOQWW/zFfjPt6CGVm1/aJtspqHWaZMsVGyUknAgMsQbEEHMYikdRVWkPqdk5tfnN1oc8yV+4P7942sr11Tqqxt1VjiTIHldT5kHHxF/n7w5q7AMgyumrqZsEYnrj4g4+IYNJbebDjK0uIV4hSTcGPexiKvOeXuFIs4+IOPiGS20oSVLISkdyTYCEc71NSpVehK1TB9SyLgfM2/SJLZa3sJBjUnVjiWeouqZSmamJTTMTY8CAfKj3Pxx+0c8n56ZqEwX5t1Tiz2v2A+AHoI87+Y9sFx95DTKStxZslI9TG6npqVj5dvM89ZrHtOCJWgjWfwpN8fVyWt7+ixt9f8AkZx8uS7y2XklDiDZST6GOpp67Pi+f6nLOZXguuJcpXUVRplksvbjI/lO+ZNsfD5Q8nOunVyqUykolp8jzLUrUE+w/wB/rGU38wb+YD6bWxyT28wXWWKMCfJuafnHi9NOrdcPdSjeIom38wb+YZsR+3bzFm8n3EhgibfzBv5g2Q/bt5nOcfqSU+pTlOc1yb62z6pBulXuOxjRHrqc4oQJRkP+rtzb/H/sZnfzBv5iDenIxyT28xi6uxBhZLUKpO1FeqcmFuC9wm9kj2A8IqRNv5g38xIaEDoG7eZA3knJEWb+YadMz7MrXJV2YWEthRBUewuCAf1jM7pg3TFhjxKVP5k0HCwYfid4uNOq4ta945d1RUGZuuTLsssLbuEhQ7GwAMZ/7xm+Px+S9sflbh0/TtEG6YrUUcpi2Za1Oo5yhcYjLfzDWlIbel1KWgKIWRcjAjMbpixL1KZlkFDLmlJN7aQfH5w24M6YU4Ml6dbVp7+O1cjH8H/Zv+lZGUma9sTEu243xlq0qTcXCk+P6w86vpFNlOnpp+XkWG3Eluy0oAIutIP7xy6S6jqkjNcqVmdD2go1baT5SQSLEW9BFif6wrlQlFys5O7jK7ak7SBexBHiE37gRmtpNSb0cP0GM9T9x2q1NFrOUXGfboPqaThy35Df+MJpNCHJZCykEm/j84Vff9R/uP8Awn/UV2qlMtNhDblkjsNIjf0l6VOTYMjExtLU1RJfrOsfZdSadUpirpn5JiYDQY0BxAOm+u9voPpEn2yUim0jpNuYpsixKvGbSjcaQEm2hZtf5COaUbq+t0Rb66ZObCpgJ3TtIVq03t+IG3c9o+1/rGudRSSZKsTvIl0rDgRsoR5gCL3SkHsTFa88drOvQGW8r9TMy07MmYaCn3CkrFwVd/GH2/mE6WmUqCkt2INx4mJt0xCvKjrI28LHoJ//2Q==","data:image/jpeg;base64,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","data:image/jpeg;base64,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","data:image/jpeg;base64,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","data:image/jpeg;base64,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","data:image/jpeg;base64,/9j/4AAQSkZJRgABAQAAAQABAAD/4gHYSUNDX1BST0ZJTEUAAQEAAAHIAAAAAAQwAABtbnRyUkdCIFhZWiAH4AABAAEAAAAAAABhY3NwAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAQAA9tYAAQAAAADTLQAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAlkZXNjAAAA8AAAACRyWFlaAAABFAAAABRnWFlaAAABKAAAABRiWFlaAAABPAAAABR3dHB0AAABUAAAABRyVFJDAAABZAAAAChnVFJDAAABZAAAAChiVFJDAAABZAAAAChjcHJ0AAABjAAAADxtbHVjAAAAAAAAAAEAAAAMZW5VUwAAAAgAAAAcAHMAUgBHAEJYWVogAAAAAAAAb6IAADj1AAADkFhZWiAAAAAAAABimQAAt4UAABjaWFlaIAAAAAAAACSgAAAPhAAAts9YWVogAAAAAAAA9tYAAQAAAADTLXBhcmEAAAAAAAQAAAACZmYAAPKnAAANWQAAE9AAAApbAAAAAAAAAABtbHVjAAAAAAAAAAEAAAAMZW5VUwAAACAAAAAcAEcAbwBvAGcAbABlACAASQBuAGMALgAgADIAMAAxADb/2wBDAAkGBwgHBgkIBwgKCgkLDRYPDQwMDRsUFRAWIB0iIiAdHx8kKDQsJCYxJx8fLT0tMTU3Ojo6Iys/RD84QzQ5Ojf/2wBDAQoKCg0MDRoPDxo3JR8lNzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzf/wAARCAA+AG4DASIAAhEBAxEB/8QAGwAAAgMBAQEAAAAAAAAAAAAAAAYEBQcDAgj/xAA4EAABAgQDBwIDBQkBAAAAAAABAgMABAUREhRhBgcTFSExUXGBMkGRIiNUcpIWQlNigqGjsdHh/8QAFAEBAAAAAAAAAAAAAAAAAAAAAP/EABQRAQAAAAAAAAAAAAAAAAAAAAD/2gAMAwEAAhEDEQA/AKDIaQZDSGrl+kHL9IBVyGkGQ0hq5fpBy/SAVchpBkNIauX6Qcv0gFXIaQZDSGrl+kHL9IBVyGkGQ0hq5fpBy/SAVchpBkNIauX6Qcv0gFXIaQZDSGrl+kHL9IBoyWkGS0i/y48RArVQp9Dk1TdTmEMtj4QfiWfCR8zAV+S0gyWkIEzvUmuZlcrT2sgLgNOE41a4h2Olj794dNntt6DW8LfHykyTbgzNk3Oiux/3pAS8lpBktIvxLgi4EGXHiAoMlpBktIsavP06jS2Yqc03Lt/LEeqj4A7n2jLNpt5kzN45ehNGVZPTjuAFxXoOyf7n0gNDEgT0Cb+ggMjY2KbHURjFB2xr1BmVvSM+4oOHE428eIhZvckg/PUWOsafRN6tIqzQZrjBp8yB0dTdbSvcdRfwQRrAW+S0gyWkXctwJplL8q6280sXSttQUkjQiOmXHiAoMlpBktIvXGm2m1OOqShCRcqUbAe8KFX3hbOU10NNvOTqv3jKpCkp/qJAPteA77a7xadQMcpT8E7URcFIP3bR/mI7nQe9oxWs1ifrc6qcqcwp509BfoEjwkdgIj5o+Y7SnHnZpqWlUKcedUEoQnuSYCFBGkjdlU8lxDUJfN/wcJw/r/8AIRJwTEjNOys2hTT7SilaFdwYC22d24rtAwty00XpYWGXmPtoAHyHzT7EQ21PfBMO05CKbTUy84oEOOOLxpR+UWF/ftrGa5o+YM0fMB7qVRnKpNKmqhMuTD6u63FX6eB4GgiLHfNHzBmj5gOEEd80fMGaPmAl0WvVShP8alzjjBJupAN0L/Mk9DDure/VDTw0mnSonLWMxiJT64PPv7RnuaPmDNHzATa1tDVq44V1SeefF7hsmyEnt0SOg+kVcd80fMGaPmArOLDBsFVJam7W0+anlhDCVqSpZ7JxJKQTpciFbFBigPrDEnDjxDDa979LR897wqrK1Pa2emZFwOMXSgODsspSASPIuO8LnM58SeSE7M5S9+BxVcO/5b2iNigJPFidIJQ4yVKSCcVuvtFRijq1NvMpKW12BN+wMBpO6ul0+pbWOS1Qk2ZhkSS1hDqAoYgtAvb3MPG8jZmhU/Y2fmpKkybD6FMhLjbQBF3UA9fQkRh1G2mq9EnjO0ub4EwWy0V8JCvskgkWUCO4EWNW3g7UViQckKjU+NLOlJWjLtJvhUFDqEg9wIBt5TTvwTH6BCDLhK2UqIBJvHr9qaz+M/xI/wCRWImnUJCUqsBoIDX9ylEpVYdriapT5eaDIl+HxmwrDfiXt62H0ifvw2fo9G2RlpmlU2VlH1TyEFxlsJJSW3Da/qB9IynZ/bCvbOKmFUaeyxmcPF+5bXiw3w/Ek2+I9vMdNott9otpZJElW6hmZdDgdSjgNosoAgG6Ug9lH6wC6h5zGm61WuPnEvixEASDe0esUB//2Q==","data:image/jpeg;base64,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","data:image/jpeg;base64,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","data:image/jpeg;base64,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","data:image/jpeg;base64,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","data:image/jpeg;base64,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","data:image/jpeg;base64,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","data:image/jpeg;base64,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","data:image/jpeg;base64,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","\u003csvg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" class=\"lucide lucide-chevron-right ctx-more\">\u003cpath d=\"m9 18 6-6-6-6\">\u003c/path>\u003c/svg>"]};

const SLOTS = {
  composer: {
    box: ".composer-box",
    input: ".composer-box > textarea",
    text: ".composer-hl",
    context: ".composer-ctx",
    send: ".send",
    attach: ".composer-at",
    model: ".choice.model",
  },
  message: { text: ".msg-user" },
  turn: { reply: ".reply", steps: ".worklog", step: ".worklog .step", edit: ".edit-row", review: ".card-item" },
  storyboard: { summary: ".approval-text", beats: ".beats", beat: ".beat", approve: ".btn.primary", edit: ".approval-btns .btn.ghost" },
  review: { head: ".card-head", status: ".card-outcome", scores: ".scores", score: ".score", bar: ".score-bar > span" },
  timeline: {
    toolbar: ".bottom-toolbar",
    ruler: ".tl-ruler",
    lanes: ".tl-lanes",
    heads: ".tl-heads",
    playhead: ".playhead",
    clip: ".clip",
    lane: ".tl-lane",
    main: ".tl-lane.main",
  },
  preview: { frame: ".frame", transport: ".transport", timecode: ".timecode", play: ".icon-btn.play" },
  inspector: {
    title: ".insp-title",
    filter: '[data-testid="insp-filter"]',
    amount: '[data-testid="insp-filter-intensity"]',
    effects: '[data-testid="insp-effects"]',
    effect: '[data-testid="insp-effect"]',
    transform: '[data-testid="insp-sec-transform"]',
  },
  effects: {
    search: ".tr-search",
    target: '[data-testid="effects-target"]',
    filters: '[data-testid="filters-grid"]',
    tile: '[data-testid="filter-tile"]',
    none: '[data-look="none"]',
    natural: '[data-look="natural"]',
    warm: '[data-look="warm"]',
    cool: '[data-look="cool"]',
    vintage: '[data-look="vintage"]',
    film: '[data-look="film"]',
    bw: '[data-look="bw"]',
    vivid: '[data-look="vivid"]',
  },
  export: {
    close: ".export-head .icon-btn",
    draft: '[data-testid="quality-draft"]',
    standard: '[data-testid="quality-standard"]',
    high: '[data-testid="quality-high"]',
    file: '[data-testid="export-name"]',
    motionBlur: 'input[type="checkbox"]',
    cancel: ".wiz-foot .btn.ghost",
    export: ".wiz-foot .btn.primary",
  },
  exportProgress: {
    job: '[data-testid="export-job"]',
    progress: ".export-status",
    bar: ".export-bar",
    fill: ".export-bar > div",
    cancel: '[data-testid="export-cancel"]',
  },
  topbar: { export: ".export-btn", saved: ".saved", title: ".project-title" },
  agent: { tabs: ".tabs", thread: ".agent-thread", composer: ".composer", send: ".send", plan: ".plan-chip-btn" },
  menu: { item: ".ctx-item", addToChat: '[data-testid="menu-add-to-chat"]', label: ".ctx-label", key: ".ctx-key", sep: ".ctx-sep" },
  editor: {
    topbar: ".topbar",
    export: ".export-btn",
    rail: ".rail",
    library: ".library",
    preview: ".stage",
    frame: ".frame",
    side: ".side",
    composer: ".composer",
    send: ".send",
    thread: ".agent-thread",
    timeline: ".bottom",
    playhead: ".playhead",
  },
};

function parts() {
  return Object.keys(DATA.parts);
}

function slots(name) {
  part(name);
  return Object.keys(SLOTS[name] || {});
}

function size(name) {
  const p = part(name);
  return { width: p.width, height: p.height };
}

function part(name) {
  const p = Object.hasOwn(DATA.parts, name) ? DATA.parts[name] : undefined;
  if (!p) throw new Error(`uncutUI: no part "${name}" (parts: ${parts().join(", ")})`);
  return p;
}

function css() {
  return DATA.css;
}

function ensureCss(doc) {
  if (doc.querySelector("style[data-uncut-ui]")) return;
  const style = doc.createElement("style");
  style.setAttribute("data-uncut-ui", "");

  style.textContent = `${DATA.css}\n[data-uncut-fly-hidden],[data-uncut-fly-hidden] *{visibility:hidden !important}`;
  (doc.head || doc.documentElement).appendChild(style);
}

const SHELL =
  "display:block;position:relative;width:100%;height:100%;margin:0;padding:0;border:0;background:none;box-shadow:none;outline:0;overflow:visible;transform:none;opacity:1;filter:none;backdrop-filter:none;inset:auto;min-width:0;min-height:0;max-width:none;max-height:none;";

function mount(host , name , props) {
  const p = part(name);
  const o = props || {};
  const doc = host.ownerDocument;
  ensureCss(doc);

  const stable = { ...o, scale: undefined, blur: undefined, dim: undefined, time: undefined };
  if (name === "editor") for (const k of EDITOR_LIVE_PROPS) stable[k] = undefined;
  const key = `${name}\n${keyOf(stable)}`;
  let wrap = host.firstElementChild ;
  if (!wrap || wrap.__uiKey !== key) {
    const width = num(o.width, p.width);
    const height = num(o.height, p.height);
    wrap = doc.createElement("div") ;
    wrap.className = "uncut-ui";
    wrap.__uiKey = key;
    wrap.__uiName = name;
    wrap.setAttribute("data-part", name);
    let at = wrap;
    for (const a of p.ancestors) {
      const shell = doc.createElement(a.tag);
      if (a.cls) shell.className = a.cls;
      for (const k of Object.keys(a.attrs)) shell.setAttribute(k, a.attrs[k] );
      shell.setAttribute("style", SHELL + a.vars);
      at.appendChild(shell);
      at = shell;
    }
    const tpl = doc.createElement("template");
    tpl.innerHTML = expand(p.html);
    const root = tpl.content.firstElementChild ;
    root.style.width = `${width}px`;
    root.style.height = `${height}px`;
    root.style.margin = "0";
    root.style.position = root.style.position || "relative";
    at.appendChild(root);
    const back = typeof o.background === "string" ? o.background : p.backdrop;
    wrap.style.cssText = `position:relative;width:${width}px;height:${height}px;transform-origin:0 0${back ? `;background:${back};border-radius:${p.radius || "0"}` : ""}`;
    neutral(root);
    applyProps(name, root, name === "editor" ? { media: o.media } : o);
    host.replaceChildren(wrap);

    for (const el of wrap.querySelectorAll("[data-ui-scroll]")) el.scrollTop = Number(el.getAttribute("data-ui-scroll"));
  }
  const scale = num(o.scale, 1);
  wrap.style.transform = `scale(${scale})`;

  const blur = Math.max(0, num(o.blur, 0));
  const dim = Math.max(0, Math.min(1, num(o.dim, 0)));
  wrap.style.filter =
    `${blur > 0.05 ? `blur(${(blur / Math.max(scale, 0.01)).toFixed(2)}px) ` : ""}${dim > 0.001 ? `brightness(${(1 - dim).toFixed(3)})` : ""}`.trim() || "none";
  const root = rootOf(wrap);
  if (name === "editor") liveEditor(root, o);
  placeElements(name, root, o);
  spin(root, o.time);
  return root;
}

function spin(root , time) {
  const turn = typeof time === "number" && Number.isFinite(time) ? ((time / 0.9) % 1) * 360 : 0;
  for (const el of root.querySelectorAll(".spin")) {
    const st = (el).style;
    st.animation = "none";
    st.transformOrigin = "50% 50%";
    st.transform = `rotate(${turn.toFixed(2)}deg)`;
  }
}

const EDITOR_LIVE_PROPS = [
  "side",
  "library",
  "composer",
  "turn",
  "message",
  "review",
  "inspector",
  "effects",
  "timeline",
  "preview",
  "topbar",
  "export",
  "exportProgress",
  "text",
  "press",
  "highlight",
  "hide",
  "remove",
];

function liveEditor(root , o) {
  const doc = root.ownerDocument;
  if (!root.__pristine) {
    root.__pristine = new Map();
    root.__liveKeys = new Map();
    for (const sel of [".side", ".library", ".bottom", ".stage", ".topbar"]) {
      const el = root.querySelector(sel) ;
      if (el) root.__pristine.set(sel, el.cloneNode(true));
    }
  }
  const sub = (k) => (o[k] && typeof o[k] === "object" ? (o[k]) : undefined);
  const fresh = (name) => {
    const tpl = doc.createElement("template");
    tpl.innerHTML = expand(part(name).html);
    const el = tpl.content.firstElementChild ;
    neutral(el);
    return el;
  };
  const clips = (sub("timeline")?.clips) ?? [];
  const length = clips.reduce((m, c) => Math.max(m, num(c.start, 0) + num(c.duration, 0)), 0);
  const common = keyOf({ text: o.text, press: o.press, highlight: o.highlight, hide: o.hide, remove: o.remove });

  const pristine = (sel) => root.__pristine .get(sel) .cloneNode(true) ;
  const units = [
    {
      sel: ".side",
      spec: [o.side, o.composer, o.turn, o.message, o.review, o.inspector],
      base: () => (o.side === "inspector" ? fresh("inspector") : pristine(".side")),
      apply: (el) => (o.side === "inspector" ? applyProps("inspector", el, sub("inspector") || {}) : nested(el, o, ["composer", "turn", "message", "review"])),
    },
    {
      sel: ".library",
      spec: [o.library, o.effects],
      base: () => (o.library === "effects" ? fresh("effects") : pristine(".library")),
      apply: (el) => {
        if (o.library === "effects") applyProps("effects", el, sub("effects") || {});
        for (const b of root.querySelectorAll(".rail [data-rail]"))
          b.classList.toggle("active", b.getAttribute("data-rail") === (o.library === "effects" ? "effects" : "media"));
      },
    },
    { sel: ".bottom", spec: [o.timeline], base: () => pristine(".bottom"), apply: (el) => applyProps("timeline", el, sub("timeline") || {}) },
    {
      sel: ".stage",
      spec: [o.preview, length],
      base: () => pristine(".stage"),
      apply: (el) => applyProps("preview", el, { duration: length, ...sub("preview") }),
    },
    { sel: ".topbar", spec: [o.topbar], base: () => pristine(".topbar"), apply: (el) => applyProps("topbar", el, sub("topbar") || {}) },
  ];
  let changed = false;
  for (const u of units) {
    if (!root.__pristine.has(u.sel)) continue;
    const key = `${keyOf({ s: u.spec })}\n${common}`;
    if (root.__liveKeys .get(u.sel) === key) continue;
    const next = u.base();
    const cur = root.querySelector(u.sel);
    if (cur) {
      cur.replaceWith(next);
      u.apply(next);
    }
    root.__liveKeys .set(u.sel, key);
    changed = true;
  }

  const dialog = sub("exportProgress") ? "exportProgress" : sub("export") ? "export" : "";
  const dkey = `${dialog}\n${keyOf({ d: dialog ? o[dialog] : null })}\n${common}`;
  if (root.__liveKeys .get("modal") !== dkey) {
    root.querySelector(":scope > .modal-layer")?.remove();
    if (dialog) {
      const layer = doc.createElement("div");
      const anc = part(dialog).ancestors.at(-1);
      layer.className = anc?.cls || "modal-layer";
      if (anc?.vars) layer.setAttribute("style", anc.vars);
      const el = fresh(dialog);
      layer.appendChild(el);
      root.appendChild(layer);
      applyProps(dialog, el, { duration: length, ...sub(dialog) });
    }
    root.__liveKeys .set("modal", dkey);
    changed = true;
  }
  if (changed) applyProps("", root, { text: o.text, press: o.press, highlight: o.highlight, hide: o.hide, remove: o.remove });
}

function rootOf(wrap) {
  let at = wrap;
  while (at.firstElementChild) {
    const next = at.firstElementChild;
    if (next.getAttribute("style")?.startsWith(SHELL)) at = next;
    else return next ;
  }
  return at ;
}

function keyOf(o) {
  return JSON.stringify(o, (k, v) => (k && typeof v === "object" && v !== null && "nodeType" in v ? "[element]" : v));
}

function num(v , fallback) {
  return typeof v === "number" && Number.isFinite(v) ? v : fallback;
}

function find(root , slot , name) {
  const owner = name || partName(root);
  const sel = (owner && SLOTS[owner]?.[slot]) || slot;
  if (root.matches(sel)) return root ;
  return root.querySelector(sel) ;
}

function findAll(root , slot , name) {
  const owner = name || partName(root);
  const sel = (owner && SLOTS[owner]?.[slot]) || slot;
  return [...(root.matches(sel) ? [root] : []), ...root.querySelectorAll(sel)] ;
}

function partName(el) {
  const wrap = el.closest(".uncut-ui") ;
  return wrap?.__uiName;
}

function list(v) {
  return v === undefined || v === null ? [] : Array.isArray(v) ? v.map(String) : [String(v)];
}

function setText(el , text) {
  if (el && text !== undefined && text !== null) el.textContent = String(text);
}

function setLead(el , text) {
  if (!el) return;
  const node = [...el.childNodes].find((n) => n.nodeType === 3);
  if (node) node.textContent = text;
  else el.insertBefore(el.ownerDocument.createTextNode(text), el.firstChild);
}

function blankReview(card) {
  card.removeAttribute("data-passed");
  setText(card.querySelector(".card-head .grow"), "Review");
  setText(card.querySelector(".critic-name"), "Critic");
  for (const el of card.querySelectorAll(".critic-line, .critic-time, .critic-verdict, .critic-rounds")) el.remove();
  const out = card.querySelector(".card-outcome");
  if (out) Object.assign(out, { className: "card-outcome", textContent: "Reviewing" });
  for (const row of card.querySelectorAll(".score")) {
    row.removeAttribute("data-value");
    row.classList.remove("low", "ok");
    const bar = row.querySelector(".score-bar > span") ;
    if (bar) bar.style.width = "0%";
    setText(row.querySelector(".score-value"), "");
  }
}

function neutral(root) {
  for (const card of findAll(root, '.card-item[data-type="review"]')) blankReview(card);
  for (const el of findAll(root, ".plan-state")) el.remove();
  for (const el of findAll(root, ".turn-status")) {
    el.textContent = "";
    el.removeAttribute("title");
  }
  for (const el of findAll(root, ".export-status .muted")) el.textContent = "";

  for (const el of findAll(root, ".export-status")) setLead(el, "Rendering…");
  for (const el of root.querySelectorAll             (".export-bar > div")) el.style.width = "0%";

  for (const el of findAll(root, '[data-testid="export-job-where"]')) el.remove();

  for (const el of root.querySelectorAll(
    '.turn .worklog .step, .turn .reply, .turn-edits, .turn .card-item, .turn .edit-row, [data-testid="media-tile"], .tl-lane .clip',
  ))
    el.remove();

  for (const el of findAll(root, ".msg-user")) el.textContent = "";
  for (const el of findAll(root, ".composer-hl")) el.textContent = "\u200b";
  for (const el of findAll(root, ".composer-box > textarea")) el.textContent = "";
  for (const el of findAll(root, ".composer .send")) el.setAttribute("disabled", "");

  for (const el of findAll(root, ".project-title")) el.textContent = "";
  for (const el of root.querySelectorAll(".timecode .tc-end")) el.textContent = ` / ${timecode(0)}`;
  for (const el of findAll(root, '[data-testid="canvas-info"]')) el.textContent = "";
  for (const el of root.querySelectorAll('.insp-title .grow, [data-testid="insp-media"], [data-testid="insp-duration"]')) el.textContent = "";
  for (const el of root.querySelectorAll('[data-testid="insp-name"], [data-testid="insp-media-name"]')) {
    el.removeAttribute("placeholder");
    el.setAttribute("value", "");
  }
  for (const el of findAll(root, '[data-testid="effects-target"]')) el.textContent = "";
  for (const el of findAll(root, '[data-testid="export-range-text"]')) el.textContent = "";

  for (const el of root.querySelectorAll('[data-testid="insp-start"], [data-testid="insp-in"], [data-testid="insp-out"]')) el.textContent = "";
  for (const el of findAll(root, '[data-testid="export-name"]')) el.setAttribute("value", "");

  for (const el of findAll(root, ".approval-text")) setLead(el, "");
  for (const el of root.querySelectorAll(".beats .beat-time, .beats .beat-head b, .beats .beat-line")) el.textContent = "";
}

function applyProps(name , root , o) {
  const at = (slot) => find(root, slot, name);

  const own = PART_PROPS[name];
  if (own) own(root, o, name);
  const text = o.text ;
  if (text && typeof text === "object") for (const k of Object.keys(text)) setText(at(k), text[k]);
  const press = o.press ;
  if (press && typeof press === "object")
    for (const k of Object.keys(press)) {
      const el = at(k);
      if (el) {
        el.style.transform = `scale(${num(press[k], 1)})`;
        el.style.transformOrigin = "50% 50%";
      }
    }
  for (const k of list(o.highlight)) {
    const el = at(k);
    if (el) {
      el.style.boxShadow = "0 0 0 2px var(--select), 0 0 0 6px rgb(109 140 255 / 22%)";
      el.style.borderRadius = el.style.borderRadius || getRadius(el);
    }
  }
  for (const k of list(o.hide)) for (const el of findAll(root, k, name)) el.style.visibility = "hidden";
  for (const k of list(o.remove)) for (const el of findAll(root, k, name)) if (el !== root) el.remove();
}

function getRadius(el) {
  const view = el.ownerDocument.defaultView;
  return (view && view.getComputedStyle(el).borderRadius) || "6px";
}

function placeElements(name , root , o) {
  const frame = name === "preview" || name === "editor" ? find(root, "frame", name) : null;
  const pic = name === "editor" ? (o.preview)?.frame : o.frame;
  if (frame && pic && typeof pic === "object" && "nodeType" in pic) {
    if ((pic).parentNode !== frame) {
      const el = pic ;
      el.style.width = el.style.width || "100%";
      el.style.height = el.style.height || "100%";
      el.style.display = el.style.display || "block";
      frame.replaceChildren(el);
    }
  } else if (frame && name === "editor") {
    if (pic !== false && pic !== null) stageFootage(frame, o);
    else frame.querySelector(":scope > canvas[data-uncut-footage]")?.remove();
  }
}

function footageAt(o) {
  const tl = o.timeline ;
  const pv = o.preview ;
  const clips = (tl && Array.isArray(tl.clips) ? tl.clips : []) ;
  const ph = num(tl?.playhead, num(pv?.time, 0));
  const picture = (tr) =>
    typeof tr === "number" ? tr === 1 || tr === 2 : !(typeof tr === "string" && /audio|sound|music|sfx|text|caption|subtitle/i.test(tr));
  const shots = clips.filter((c) => c && (typeof c.media === "string" || typeof c.image === "string") && picture(c.track));
  const end = (c) => num(c.start, 0) + Math.max(0.05, num(c.duration, 1));

  const hit = shots.findLast((c) => ph >= num(c.start, 0) && ph < end(c)) ?? shots.findLast((c) => ph > 0 && ph === end(c));
  if (!hit) return undefined;
  const at = Math.max(0, num(hit.in, 0) + Math.min(ph, num(hit.start, 0) + Math.max(0.05, num(hit.duration, 1))) - num(hit.start, 0));
  return typeof hit.media === "string" ? { media: hit.media, at } : { image: hit.image , at };
}

function hold(doc , p) {
  const media = (doc.defaultView)?.__uncutMedia;
  if (media && typeof media.hold === "function") media.hold(p);
}

function stageFootage(frame , o) {
  const doc = frame.ownerDocument;
  const f = footageAt(o);
  let cv = frame.querySelector(":scope > canvas[data-uncut-footage]") ;
  if (!f) {
    if (cv) cv.remove();
    return;
  }
  const w = Math.max(2, Math.round(frame.clientWidth || frame.offsetWidth || 320));
  const h = Math.max(2, Math.round(frame.clientHeight || frame.offsetHeight || 180));
  if (!cv) {
    cv = doc.createElement("canvas") ;
    cv.setAttribute("data-uncut-footage", "");
    cv.style.cssText = "display:block;width:100%;height:100%";
    frame.replaceChildren(cv);
  }

  const k = Math.min(2, 1920 / Math.max(w, h));
  const cw = Math.max(2, Math.round(w * k));
  const ch = Math.max(2, Math.round(h * k));
  const want = `${f.media ?? f.image}|${f.media ? f.at : 0}|${cw}x${ch}`;
  if (cv.__want === want) return;
  cv.__want = want;
  const target = cv;
  const draw = (img) => {
    if (target.__want !== want) return;
    target.width = cw;
    target.height = ch;
    const ctx = target.getContext("2d");
    if (!ctx) return;
    const s = Math.max(cw / img.width, ch / img.height);
    ctx.fillStyle = "#000";
    ctx.fillRect(0, 0, cw, ch);
    ctx.drawImage(img, (cw - img.width * s) / 2, (ch - img.height * s) / 2, img.width * s, img.height * s);
    target.setAttribute("data-uncut-footage", "");
  };

  const clear = () => {
    if (target.__want !== want) return;
    target.width = cw;
    target.height = ch;
    target.setAttribute("data-uncut-footage", "failed");
  };
  const api = (doc.defaultView)?.uncut;
  let job ;
  if (f.media) {
    if (!api || typeof api.frame !== "function") {
      clear();
      return;
    }
    job = api.frame(f.media, f.at, { width: Math.min(1920, cw) }).then(draw, (e) => {
      clear();
      console.error(`uncutUI: the preview's clip ${f.media} at ${f.at} s couldn't be loaded: ${e instanceof Error ? e.message : String(e)}`);
    });
  } else {
    const img = doc.createElement("img");
    img.src = picture(f.image );
    job = img.decode().then(
      () => draw(img),
      () => clear(),
    );
  }
  hold(doc, job);
}

function timecode(seconds , fps) {
  const f = fps || 60;
  const total = Math.max(0, Math.round(seconds * f));
  const pad = (n) => String(n).padStart(2, "0");
  return `${pad(Math.floor(total / f / 3600))}:${pad(Math.floor(total / f / 60) % 60)}:${pad(Math.floor(total / f) % 60)}:${pad(total % f)}`;
}

const PART_PROPS = {
  composer(root, o) {
    if (o.text !== undefined && typeof o.text !== "object") {
      const value = String(o.text);
      const input = find(root, "input", "composer");
      const hl = find(root, "text", "composer");
      if (input) input.textContent = value;
      if (hl) {
        hl.textContent = `${value}\u200b`;
        chipify(hl, o.chips);
      }
      const send = find(root, "send", "composer");
      if (send) value.trim() ? send.removeAttribute("disabled") : send.setAttribute("disabled", "");
    }
    if (o.placeholder !== undefined) find(root, "input", "composer")?.setAttribute("placeholder", String(o.placeholder));
    if (o.caret) {
      const hl = find(root, "text", "composer");
      if (hl) {
        const caret = root.ownerDocument.createElement("span");
        caret.className = "uncut-ui-caret";
        const zw = hl.lastChild;
        if (zw && zw.nodeType === 3 && zw.textContent?.endsWith("\u200b")) zw.textContent = zw.textContent.slice(0, -1);
        hl.appendChild(caret);
        hl.appendChild(root.ownerDocument.createTextNode("\u200b"));
      }
    }
    if (o.context !== undefined) setText(find(root, "context", "composer")?.querySelector("span") ?? null, o.context);
  },
  message(root, o) {
    if (typeof o.text === "string") {
      root.textContent = o.text;
      chipify(root, o.chips);
    }
  },
  menu(root, o) {

    if (o.active !== undefined) {
      for (const el of findAll(root, ".ctx-item")) el.classList.remove("active");
      const id = String(o.active);
      const row = root.querySelector(`[data-testid="menu-${id}"]`) || (id ? find(root, id, "menu") : null);
      row?.classList.add("active");
    }
  },
  turn(root, o) {
    if (typeof o.reply === "string") addCaptured(root, "turn", ".reply", (el) => setText(el.querySelector("p"), o.reply));
    if (typeof o.edit === "string") addCaptured(root, "turn", ".edit-row", (el) => setText(el.querySelector(".grow"), o.edit), ".worklog");

    if (o.review)
      addCaptured(
        root,
        "turn",
        ".card-item",
        (el) => {
          blankReview(el);
          if (typeof o.review === "object") applyProps("review", el, o.review);
        },
        ".edit-row, .worklog",
      );
    if (Array.isArray(o.steps)) fillList(root.querySelector(".worklog"), ".step", o.steps.map(String), (el, s) => setText(el.querySelector(".grow"), s));

    if (typeof o.done === "number")
      [...root.querySelectorAll(".worklog .step")].forEach((el, i) => {
        const running = i >= (o.done);
        el.setAttribute("data-status", running ? "running" : "done");
        const icon = el.querySelector("svg");
        if (running && icon) icon.outerHTML = SPINNER_SVG;
      });
    if (typeof o.status === "string") setText(root.querySelector(".turn-status"), o.status);
  },
  inspector(root, o) {
    if (typeof o.title === "string") {
      setText(find(root, "title", "inspector")?.querySelector(".grow") ?? null, o.title);
      setText(root.querySelector('[data-testid="insp-media"]'), o.title);
    }
    if (typeof o.filter === "string") setText(find(root, "amount", "inspector")?.querySelector(".prop-k") ?? null, o.filter);
    if (typeof o.amount === "number")
      for (const el of find(root, "amount", "inspector")?.querySelectorAll("input") ?? []) el.setAttribute("value", String(Math.round(o.amount)));
    if (o.filter === false) find(root, "filter", "inspector")?.remove();
    if (o.effects === false) find(root, "effects", "inspector")?.remove();
  },
  effects(root, o) {
    if (o.active !== undefined)
      for (const tile of findAll(root, '[data-testid="filter-tile"]')) {
        const on = tile.getAttribute("data-look") === o.active;
        tile.classList.toggle("active", on);
        on ? tile.setAttribute("data-active", "true") : tile.removeAttribute("data-active");
      }
    if (typeof o.target === "string") setText(find(root, "target", "effects"), o.target);
  },
  storyboard(root, o) {
    if (typeof o.summary === "string") {
      const el = find(root, "summary", "storyboard");
      if (el) setLead(el, o.summary);
    }
    if (Array.isArray(o.beats)) {
      const beats = o.beats ;
      fillList(find(root, "beats", "storyboard"), ".beat", beats, (el, b, i) => {
        setText(el.querySelector(".beat-time"), `${i + 1}. ${num(b.start, 0)} s to ${num(b.end, 0)} s`);
        setText(el.querySelector(".beat-head b"), b.title ?? "");
        const lines = [...el.querySelectorAll(".beat-line")];
        lines.forEach((line, j) => (b.lines && j < b.lines.length ? (line.textContent = b.lines[j] ) : b.lines && line.remove()));
      });
    }
    if (typeof o.count === "number") [...root.querySelectorAll(".beat")].forEach((el, i) => i >= (o.count) && el.remove());
  },
  review(root, o) {
    if (typeof o.status === "string") setText(find(root, "status", "review"), o.status);
    if (typeof o.title === "string") setText(find(root, "head", "review")?.querySelector(".grow") ?? null, o.title);

    const scores = o.scores ;
    const fill = Math.max(0, Math.min(1, num(o.progress, 1)));
    if (scores && typeof scores === "object")
      for (const row of findAll(root, "score", "review")) {
        const value = scores[row.getAttribute("data-score") || ""];
        if (typeof value !== "number" || !Number.isFinite(value)) continue;
        const v = Math.max(0, Math.min(10, value));
        const bar = row.querySelector(".score-bar > span") ;
        if (bar) bar.style.width = `${fill * v * 10}%`;
        setText(row.querySelector(".score-value"), String(Math.round(v * fill)));
      }
  },
  timeline(root, o) {
    timelineProps(root, o, part("timeline").pxPerSecond || 60);
  },
  preview(root, o) {
    if (typeof o.time === "number") setLead(find(root, "timecode", "preview"), timecode(o.time));
    if (typeof o.duration === "number") setText(root.querySelector(".timecode .tc-end"), ` / ${timecode(o.duration)}`);
    if (typeof o.canvas === "string") setText(root.querySelector('[data-testid="canvas-info"]'), o.canvas);
  },
  export(root, o) {
    if (typeof o.quality === "string") {
      for (const q of ["draft", "standard", "high"]) {
        const card = find(root, q, "export");
        if (!card) continue;
        card.classList.toggle("active", q === o.quality);
        card.setAttribute("data-active", String(q === o.quality));
      }
    }
    if (typeof o.file === "string") find(root, "file", "export")?.setAttribute("value", o.file);
    if (typeof o.duration === "number")
      setText(root.querySelector('[data-testid="export-range-text"]'), `${timecode(0)} to ${timecode(o.duration)}, ${o.duration.toFixed(1)} s`);
    if (typeof o.motionBlur === "boolean") {
      const box = find(root, "motionBlur", "export");
      if (box) o.motionBlur ? box.setAttribute("checked", "") : box.removeAttribute("checked");
    }
  },
  exportProgress(root, o) {
    if (typeof o.progress === "number") {
      const p = Math.max(0, Math.min(1, o.progress));
      const fill = find(root, "fill", "exportProgress");
      if (fill) fill.style.width = `${p * 100}%`;
      const label = find(root, "bar", "exportProgress")?.previousElementSibling ?? null;
      if (label) setLead(label, `${p >= 1 ? "Done" : "Rendering…"} ${Math.round(p * 100)}%`);
    }
    if (typeof o.eta === "number") {
      const label = find(root, "bar", "exportProgress")?.previousElementSibling?.querySelector(".muted") ?? null;
      setText(label, `About ${Math.max(1, Math.round(o.eta))} s left`);
    }
  },
  topbar(root, o) {
    if (typeof o.exportLabel === "string") setLead(find(root, "export", "topbar"), o.exportLabel);
    if (typeof o.title === "string") setText(find(root, "title", "topbar"), o.title);
  },
  agent(root, o) {
    nested(root, o, ["composer", "turn", "message", "review"]);
  },
  editor(root, o) {
    if (Array.isArray(o.media)) {
      const grid = root.querySelector('[data-testid="media-grid"]');
      const tpl = DATA.parts.editor ? mediaTile(root.ownerDocument) : null;
      if (grid && tpl)
        for (const m of o.media) {
          const el = tpl.cloneNode(true) ;
          setText(el.querySelector(".tile-name"), m.name ?? "");
          setText(el.querySelector(".tile-sub"), m.meta ?? "");

          const badge = el.querySelector(".dur");
          if (typeof m.duration === "number")
            setText(badge, `${String(Math.floor(m.duration / 60)).padStart(2, "0")}:${String(Math.floor(m.duration % 60)).padStart(2, "0")}`);
          else badge?.remove();
          const thumb = el.querySelector(".thumb") ;
          if (thumb && m.image) thumb.style.cssText += `;background:url("${picture(m.image)}") center/cover`;
          grid.appendChild(el);
        }
    }
  },
};

function chipify(el , chips) {
  const labels = [...new Set(list(chips).filter(Boolean))].sort((a, b) => b.length - a.length);
  if (!labels.length) return;
  const text = el.textContent || "";
  const doc = el.ownerDocument;
  const out = [];
  let at = 0;
  let last = 0;
  while (at < text.length) {
    const hit = text[at] === "@" ? labels.find((l) => text.startsWith(l, at + 1)) : undefined;
    if (!hit) {
      at++;
      continue;
    }
    if (at > last) out.push(doc.createTextNode(text.slice(last, at)));
    const mark = doc.createElement("mark");
    mark.className = "chip";
    mark.setAttribute("data-testid", "agent-chip");
    mark.textContent = `@${hit}`;
    out.push(mark);
    at += hit.length + 1;
    last = at;
  }
  if (!out.length) return;
  if (last < text.length) out.push(doc.createTextNode(text.slice(last)));
  el.replaceChildren(...out);
}

function nested(root , o , names) {
  const sel = {
    composer: ".composer",
    turn: ".turn",
    message: ".msg-user",
    review: '.card-item[data-type="review"]',
    timeline: ".bottom",
    preview: ".stage",
    topbar: ".topbar",
  };
  for (const n of names) {
    const sub = o[n] ;
    const el = root.querySelector(sel[n] ) ;
    if (sub && typeof sub === "object" && el) applyProps(n, el, sub);
  }
}

function picture(src) {
  if (src.startsWith("uncut:media/"))
    throw new Error(`uncutUI: "${src}" can't load from a prop; pass await uncut.url(id, seconds) (a blob: URL, asked once before the first frame) instead`);
  return src;
}

function mediaTile(doc) {
  const tpl = doc.createElement("template");
  tpl.innerHTML = expand(part("editor").html);
  const tile = tpl.content.querySelector('[data-testid="media-tile"]');
  tile?.querySelector(".tile-used")?.remove();
  return tile;
}

function addCaptured(root , name , sel , fill , after) {
  let el = root.querySelector(sel) ;
  if (!el) {
    const tpl = root.ownerDocument.createElement("template");
    tpl.innerHTML = expand(part(name).html);
    const src = tpl.content.querySelector(sel) ;
    if (!src) return;
    el = src.cloneNode(true) ;
    const parent = (src.parentElement && root.querySelector(`.${[...src.parentElement.classList].join(".")}`)) || root;
    const anchor = after ? (parent.querySelector(after)) : null;
    anchor && anchor.parentElement === parent ? anchor.after(el) : parent.appendChild(el);
  }
  fill(el);
}

function expand(html) {
  return html.replace(/\u0001(\d+)\u0002/g, (_m, i) => DATA.pool[Number(i)] ?? "");
}

function fillList   (container , selector , entries , fill) {
  if (!container) return;
  const existing = [...container.querySelectorAll(selector)];

  let tpl = existing[0];
  let parent = tpl?.parentElement ?? null;
  if (!tpl) {
    const owner = partName(container);
    const t = container.ownerDocument.createElement("template");
    t.innerHTML = owner ? expand(part(owner).html) : "";
    tpl = t.content.querySelector(`${[...container.classList].map((c) => `.${c}`).join("")} ${selector}`) ?? undefined;
    parent = container;
  }
  if (!tpl || !parent) return;
  existing.forEach((e) => e.remove());
  entries.forEach((entry, i) => {
    const el = tpl.cloneNode(true) ;
    fill(el, entry, i);
    parent.appendChild(el);
  });
}

function timelineProps(root , o , pps) {
  const lanes = [...root.querySelectorAll(".tl-lane")] ;
  const heads = [...root.querySelectorAll(".tl-head")];
  const laneOf = (track) => {
    if (typeof track === "number") return lanes[track];
    if (typeof track === "string") {
      const named = (h) => [h.getAttribute("data-name"), h.getAttribute("data-code"), (h.querySelector(".name")?.textContent || "").trim()];
      const i = heads.findIndex((h) => named(h).some((n) => n?.toLowerCase() === track.toLowerCase()));
      return i >= 0 ? lanes[i] : lanes.find((l) => l.getAttribute("data-track") === track);
    }
    return lanes.find((l) => l.classList.contains("main"));
  };
  if (Array.isArray(o.clips)) {
    const clips = o.clips ;

    const templates = new Map                      ();
    const any = new Map                 ();
    const tpl0 = root.ownerDocument.createElement("template");
    tpl0.innerHTML = expand(part("timeline").html);
    const captured = [...tpl0.content.querySelectorAll(".tl-lane")];
    lanes.forEach((lane, i) => {
      const c = captured[i]?.querySelector(".clip");
      if (c) templates.set(lane, c);
      for (const k of ["video", "audio", "text"]) if (c?.classList.contains(k) && !any.has(k)) any.set(k, c);
    });

    for (const lane of lanes) for (const c of lane.querySelectorAll(".clip")) c.remove();
    for (const c of clips) {
      const lane = laneOf(c.track);
      if (!lane) continue;
      const tpl = templates.get(lane) || any.get(lane.classList.contains("main") ? "video" : "audio") || any.values().next().value;
      if (!tpl) continue;
      const el = tpl.cloneNode(true) ;
      const start = num(c.start, 0);
      const dur = Math.max(0.05, num(c.duration, 1));
      el.style.left = `${start * pps}px`;
      el.style.width = `${Math.max(2, dur * pps - 2)}px`;
      el.classList.toggle("selected", !!c.selected);
      if (c.name !== undefined) setText(el.querySelector(".nm"), c.name);
      setText(el.querySelector(".meta"), `${dur.toFixed(1)}s`);
      for (const img of el.querySelectorAll("img")) (img).style.width = "100%";
      const strip = el.querySelector(".strip") ;
      if (strip && c.image) {
        strip.style.backgroundImage = `url("${picture(c.image)}")`;
        strip.style.backgroundSize = "auto 100%";
        strip.style.backgroundRepeat = "repeat-x";
      }
      if (c.color) el.style.background = c.color;
      lane.appendChild(el);
    }
  }
  for (const i of list(o.selected)) root.querySelectorAll(".clip")[Number(i)]?.classList.add("selected");
  if (typeof o.playhead === "number") {
    const ph = root.querySelector(".playhead") ;
    if (ph) ph.style.left = `${o.playhead * pps}px`;
  }
}

const LINE_GROW = 0.22;

function typedCount(k , t) {
  const len = String(k.props?.text ?? "").length;
  const from = Math.max(0, Math.min(len, Math.round(num(k.typing?.from, 0))));
  const dur = num(k.typing?.dur, 0);
  const at = num(k.typing?.at, 0);
  const p = dur > 0 ? Math.max(0, Math.min(1, (t - at) / dur)) : t >= at ? 1 : 0;
  return Math.round(from + (len - from) * p);
}

function typedTime(k , n) {
  const len = String(k.props?.text ?? "").length;
  const from = Math.max(0, Math.min(len, Math.round(num(k.typing?.from, 0))));
  const dur = num(k.typing?.dur, 0);
  return num(k.typing?.at, 0) + (len > from && dur > 0 ? dur * Math.max(0, (n - 0.5 - from) / (len - from)) : 0);
}

function typedHeight(host , k , n) {
  let m = host.querySelector(":scope > .uncut-ui-measure") ;
  if (!m) {
    m = host.ownerDocument.createElement("div") ;
    m.className = "uncut-ui-measure";
    m.style.cssText = "position:absolute;left:0;top:0;width:0;height:0;overflow:visible;visibility:hidden;pointer-events:none";
    host.appendChild(m);
  }
  const key = { ...k, at: 0, typing: undefined, props: { ...k.props, text: String(k.props?.text ?? "").slice(0, n) } };
  const id = keyOf(key);
  m.__heights ??= new Map();
  const known = m.__heights.get(id);
  if (known !== undefined) return known;
  const b = buildPiece(m, key);
  const h = b.h - 2 * b.pad;
  m.__heights.set(id, h);
  return h;
}

function typedKey(k , t , host) {
  if (!k.typing || typeof k.props?.text !== "string") return k;
  const n = typedCount(k, t);
  if (typeof k.size?.height === "number") return { ...k, props: { ...k.props, text: k.props.text.slice(0, n) } };
  const n0 = typedCount(k, t - LINE_GROW);
  const h = (c) => typedHeight(host, k, c);
  let height = h(n0);
  const wraps = [];
  const split = (lo , hi , hl , hh) => {
    if (Math.abs(hl - hh) < 0.01) return;
    if (hi - lo <= 1) return void wraps.push(hi);
    const mid = (lo + hi) >> 1;
    const hm = h(mid);
    split(lo, mid, hl, hm);
    split(mid, hi, hm, hh);
  };
  if (n > n0) split(n0, n, height, h(n));
  for (const c of wraps) height += (h(c) - h(c - 1)) * settle((t - typedTime(k, c)) / LINE_GROW);
  return { ...k, props: { ...k.props, text: k.props.text.slice(0, n) }, size: { ...k.size, height } };
}

const PIECE_SHELL = "display:contents;";

function rgba(c) {
  const hex = /^#([0-9a-f]{6})$/i.exec(c.trim());
  if (hex) {
    const n = parseInt(hex[1] , 16);
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255, 1];
  }
  const m = c.match(/[\d.]+/g);
  if (!m || m.length < 3 || !c.trim().startsWith("rgb")) return undefined;
  return [Number(m[0]), Number(m[1]), Number(m[2]), m.length >= 4 ? Number(m[3]) : 1];
}

function mixRgba(a , b , p) {
  const x = rgba(a) || [0, 0, 0, 0];
  const y = rgba(b) || [0, 0, 0, 0];
  const v = x.map((n, i) => n + (y[i]  - n) * p);
  return `rgba(${Math.round(v[0] )}, ${Math.round(v[1] )}, ${Math.round(v[2] )}, ${Math.round(v[3]  * 1000) / 1000})`;
}

function settle(p) {
  if (p <= 0) return 0;
  if (p >= 1) return 1;
  return p * p * (6 - 8 * p + 3 * p * p);
}

const smooth = (p) => {
  const q = Math.max(0, Math.min(1, p));
  return q * q * (3 - 2 * q);
};

function resolveKey(k , host) {

  const view = host.ownerDocument.defaultView;
  const W = host.offsetWidth || host.ownerDocument.documentElement.clientWidth || view?.innerWidth || 1080;
  const H = host.offsetHeight || host.ownerDocument.documentElement.clientHeight || view?.innerHeight || 1350;
  const own = typeof k.size?.width === "number";
  const width = typeof k.width === "number" ? k.width : typeof k.scale === "number" || own ? undefined : W * 0.86;
  const type = own || covers(k) || width === undefined ? 0 : num(k.type, H * 0.048);
  return { ...k, x: num(k.x, W / 2), y: num(k.y, H / 2), width, type };
}

function buildPiece(holder , k) {
  const [name, slot] = [k.piece.split(".")[0] , k.piece.split(".").slice(1).join(".")];
  const props = k.props || {};
  const typed = num(k.type, 0) > 0 && typeof k.width === "number";
  const key = `${k.piece}\n${k.index ?? 0}\n${k.pad ?? ""}\n${k.radius ?? ""}\n${k.background ?? ""}\n${k.theme ?? ""}\n${k.color ?? ""}\n${typed ? `${k.width}/${k.type}` : ""}\n${keyOf(k.size ?? {})}\n${keyOf(props)}`;
  if (holder.__pieceKey === key && holder.__built) return holder.__built;
  const scratch = holder.ownerDocument.createElement("div");
  scratch.style.cssText = "position:absolute;left:0;top:0;visibility:hidden;pointer-events:none";
  holder.replaceChildren(scratch);
  const root = mount(scratch, name, { ...props, background: "none", scale: 1 });
  const wrap = scratch.firstElementChild ;
  const theme = k.theme === "light";
  wrap.classList.toggle("uncut-ui-light", theme);
  const el = slot ? findAll(root, slot, name)[k.index ?? 0] : root;
  if (!el) throw new Error(`uncutUI: no piece "${k.piece}"${k.index ? ` #${k.index}` : ""} (slots of ${name}: ${slots(name).join(", ")})`);
  const view = holder.ownerDocument.defaultView ;
  const cs = view.getComputedStyle(el);

  const ownBg = cs.backgroundColor;
  const ownRadius = parseFloat(cs.borderTopLeftRadius) || 0;

  let lead = el;
  for (let n = el; n; n = nextEl(n, el))
    if ([...n.childNodes].some((c) => c.nodeType === 3 && /\S/.test(c.textContent || ""))) {
      lead = n;
      break;
    }
  const font = parseFloat(view.getComputedStyle(lead).fontSize) || 13;
  const own = rgba(ownBg);

  const opaque = !!own && own[3] >= 0.99 && ownRadius > 0;
  let behind = own && own[3] >= 0.99 ? ownBg : theme ? "rgb(255, 255, 255)" : part(name).backdrop || "rgb(10, 10, 10)";
  if (!(own && own[3] >= 0.99))
    for (let p = el.parentElement; p && p !== scratch; p = p.parentElement) {
      const c = rgba(view.getComputedStyle(p).backgroundColor);
      if (c && c[3] >= 0.99) {
        behind = view.getComputedStyle(p).backgroundColor;
        break;
      }
    }

  const line = parseFloat(view.getComputedStyle(lead).lineHeight) || font * 1.4;
  const radius = num(k.radius, opaque ? ownRadius : Math.min(18, Math.max(10, line * 0.6)));
  const pad = num(k.pad, opaque ? 0 : Math.round(Math.min(18, Math.max(10, line * 0.6))));

  const w = typed ? Math.max(48, Math.round((k.width  * font) / k.type  - pad * 2)) : num(k.size?.width, el.offsetWidth);
  let h = num(k.size?.height, el.offsetHeight);

  for (let at = el; at !== wrap;) {
    const parent = at.parentElement ;
    for (const sib of [...parent.children]) if (sib !== at) sib.remove();
    if (parent.getAttribute("style")?.startsWith(SHELL)) parent.setAttribute("style", PIECE_SHELL + (parent.getAttribute("style") || "").slice(SHELL.length));
    else parent.style.display = "contents";
    at = parent;
  }
  wrap.style.cssText = "display:contents";
  const st = el.style;
  st.boxSizing = "border-box";
  st.width = `${w}px`;
  st.height = (typed || typeof k.size?.width === "number") && typeof k.size?.height !== "number" ? "auto" : `${h}px`;
  st.margin = "0";
  st.position = "relative";
  st.left = st.top = st.right = st.bottom = "auto";
  st.flex = "none";
  st.maxWidth = st.maxHeight = "none";
  if (opaque) st.boxShadow = "none";
  if (k.color) st.color = k.color;
  if (st.height === "auto") {

    const r = el.getBoundingClientRect();
    h = el.offsetHeight > 2 ? (r.width > 0 && el.offsetWidth > 0 ? (r.height * el.offsetWidth) / r.width : el.offsetHeight) : h;
    st.height = `${h}px`;
  }

  const typedText = k.typing && typeof props.text === "string" ? props.text : "";
  if (typedText && typeof k.size?.height === "number") {
    st.height = "auto";
    const natural = el.offsetHeight;
    const box = [...el.children].find((c) => (c.textContent || "").includes(typedText)) ;
    const short = natural - h;
    if (box && short > 0.01) {
      const bs = box.style;
      bs.height = `${Math.max(0, box.offsetHeight - short)}px`;
      bs.minHeight = "0";
      bs.overflow = "hidden";
      bs.flex = "none";
    }
    st.height = `${h}px`;
  }
  const node = holder.ownerDocument.createElement("div");
  node.className = "uncut-ui-piece";
  node.style.cssText = `position:absolute;left:0;top:0;width:${w + pad * 2}px;height:${h + pad * 2}px;padding:${pad}px;box-sizing:border-box;transform-origin:0 0`;
  node.appendChild(wrap);
  holder.replaceChildren(node);
  const built = { node, el, w: w + pad * 2, h: h + pad * 2, bg: k.background ?? (opaque ? ownBg : behind), radius, font, name, pad };
  holder.__pieceKey = key;
  holder.__built = built;
  return built;
}

function nextEl(n , root) {
  if (n.firstElementChild) return n.firstElementChild;
  for (let at = n; at && at !== root; at = at.parentElement) if (at.nextElementSibling) return at.nextElementSibling;
  return null;
}

function keyBox(k , b) {
  const s = typeof k.width === "number" ? k.width / b.w : num(k.scale, 1);
  const w = typeof k.width === "number" ? k.width : b.w * s;
  const h = typeof k.height === "number" ? k.height : b.h * s;
  return { x: typeof k.x === "number" ? k.x : w / 2, y: typeof k.y === "number" ? k.y : h / 2, w, h, r: b.radius * s };
}

const fitScale = (b , w , h , cover) => (cover ? Math.max(w / b.w, h / b.h) : Math.min(w / b.w, h / b.h));

function fitInto(b , w , h , alpha , blur , dx , dy , cover , z) {
  const s = fitScale(b, w, h, cover) * num(z, 1);
  const st = b.node.style;
  st.transform = `translate(${(w - b.w * s) / 2 + dx}px, ${(h - b.h * s) / 2 + dy}px) scale(${s})`;
  st.opacity = String(Math.round(alpha * 1000) / 1000);
  st.filter = blur > 0.05 ? `blur(${(blur / Math.max(s, 0.01)).toFixed(2)}px)` : "none";
  st.visibility = alpha > 0.001 ? "visible" : "hidden";
  st.maskImage = "";
}

const covers = (k) => (k.fit ? k.fit === "cover" : k.piece.endsWith(".frame"));

const DIRS = { up: [0, -1], down: [0, 1], left: [-1, 0], right: [1, 0], none: [0, 0] };

function localRect(el , node) {
  const a = el.getBoundingClientRect();
  const b = node.getBoundingClientRect();
  const s = node.offsetWidth ? b.width / node.offsetWidth : 1;
  return { x: (a.left - b.left) / s, y: (a.top - b.top) / s, w: a.width / s, h: a.height / s, r: 0 };
}

function restAt(b , box , cover) {
  const s = fitScale(b, box.w, box.h, cover);
  return { s, x: box.x - box.w / 2 + (box.w - b.w * s) / 2, y: box.y - box.h / 2 + (box.h - b.h * s) / 2 };
}

function carry(host , kf , kj , bf , bj , boxF , boxJ , p , raw , hidden) {
  const doc = host.ownerDocument;
  let layer = host.querySelector(":scope > .uncut-ui-carry") ;
  if (!layer) {
    layer = doc.createElement("div") ;
    layer.className = "uncut-ui-carry";
    host.appendChild(layer);
  }
  const pairs = (kj.carry || []).map((c) => (typeof c === "string" ? [c, c] : c));
  const found = pairs
    .map(([a, b]) => [find(bf.el, a, bf.name), find(bj.el, b, bj.name)])
    .filter((x) => !!x[0] && !!x[1]);
  if (!found.length || raw >= 1) {
    layer.style.display = "none";
    return;
  }
  layer.style.cssText = "position:absolute;left:0;top:0;width:0;height:0;overflow:visible;pointer-events:none;z-index:2";
  const spec = JSON.stringify(pairs);
  if (layer.__from !== bf || layer.__to !== bj || layer.__spec !== spec) {
    layer.replaceChildren();
    found.forEach(([fe, te], i) => {
      for (const [b, e] of [
        [bf, fe],
        [bj, te],
      ]) {
        e.setAttribute("data-uncut-carry", String(i));
        const c = b.node.cloneNode(true) ;
        e.removeAttribute("data-uncut-carry");
        c.querySelector(`[data-uncut-carry="${i}"]`)?.setAttribute(
          "style",
          `${c.querySelector(`[data-uncut-carry="${i}"]`)?.getAttribute("style") || ""};visibility:visible`,
        );
        layer .appendChild(c);
      }
    });
    layer.__from = bf;
    layer.__to = bj;
    layer.__spec = spec;
  }
  const rf = restAt(bf, boxF, covers(kf));
  const rj = restAt(bj, boxJ, covers(kj));
  const hand = smooth((raw - 0.4) / 0.12);
  found.forEach(([fe, te], i) => {
    const lf = localRect(fe, bf.node);
    const lj = localRect(te, bj.node);
    const A = { x: rf.x + lf.x * rf.s, y: rf.y + lf.y * rf.s, w: lf.w * rf.s };
    const B = { x: rj.x + lj.x * rj.s, y: rj.y + lj.y * rj.s, w: lj.w * rj.s };
    const cur = { x: A.x + (B.x - A.x) * p, y: A.y + (B.y - A.y) * p, w: A.w + (B.w - A.w) * p };
    const sides = [
      [lf, (rf.s * cur.w) / Math.max(A.w, 0.01), 1 - hand],
      [lj, (rj.s * cur.w) / Math.max(B.w, 0.01), hand],
    ];
    sides.forEach(([l, s, alpha], side) => {
      const c = layer .children[i * 2 + side] ;
      c.style.transform = `translate(${cur.x - l.x * s}px, ${cur.y - l.y * s}px) scale(${s})`;
      c.style.opacity = String(Math.round(alpha * 1000) / 1000);
      c.style.filter = "none";
      c.style.visibility = "hidden";
    });
    for (const e of [fe, te]) {
      e.style.visibility = "hidden";
      hidden.push(e);
    }
  });
  layer.style.display = "block";
}

function startOf(
  i ,
  keys ,
  holders ,
  dur ,
  depth = 0,
) {
  if (i < 1 || depth > 8) return null;
  const at = num(keys[i] .at, 0);
  const raw = (num(keys[i + 1] .at, 0) - at) / dur(keys[i] );
  if (raw >= 1) return null;
  const q = settle(raw);
  const built = (n) => {
    const hd = holders[n] ;
    const shown = hd.style.display;
    hd.style.display = "block";
    const b = buildPiece(hd, keys[n] );
    hd.style.display = shown;
    return b;
  };
  const bi = built(i);
  const rest = keyBox(keys[i] , bi);
  const prev = startOf(i - 1, keys, holders, dur, depth + 1);
  const bp = built(i - 1);
  const a = prev ? prev.box : keyBox(keys[i - 1] , bp);
  const abg = prev ? prev.bg : bp.bg;
  const pa = prev ? prev.at : placeOf(bp, a, covers(keys[i - 1] ));
  const pr = placeOf(bi, rest, covers(keys[i] ));
  return {
    box: { x: a.x + (rest.x - a.x) * q, y: a.y + (rest.y - a.y) * q, w: a.w + (rest.w - a.w) * q, h: a.h + (rest.h - a.h) * q, r: a.r + (rest.r - a.r) * q },
    bg: mixRgba(abg, bi.bg, q),
    at: { s: pa.s + (pr.s - pa.s) * q, y: pa.y + (pr.y - pa.y) * q },
  };
}

function placeOf(b , box , cover) {
  const s = fitScale(b, box.w, box.h, cover);
  return { s, y: (box.h - b.h * s) / 2 };
}

function sequence(
  host ,
  t ,
  keyList ,
  o ,
) {
  if (!keyList.length) throw new Error("uncutUI.sequence: no keys");
  const doc = host.ownerDocument;
  ensureCss(doc);
  const keys = keyList.map((k) => typedKey(resolveKey(k, host), t, host));
  let shell = host.querySelector(":scope > .uncut-ui-shell") ;
  if (!shell) {
    shell = doc.createElement("div") ;
    shell.className = "uncut-ui-shell";
    host.insertBefore(shell, host.querySelector(":scope > .uncut-ui-carry"));
  }
  for (const e of shell.__hidden || []) e.style.visibility = "";
  const hidden = (shell.__hidden = []);
  const holders = [];
  for (let i = 0; i < keys.length; i++) {
    let hd = shell.children[i] ;
    if (!hd) {
      hd = doc.createElement("div") ;
      hd.style.cssText = "position:absolute;left:0;top:0";
      shell.appendChild(hd);
    }
    holders.push(hd);
  }
  while (shell.children.length > keys.length) shell.lastElementChild .remove();
  let j = 0;
  for (let i = 0; i < keys.length; i++) if (num(keys[i] .at, 0) <= t) j = i;
  const dur = (k) => Math.max(0.05, num(k.dur, num(o?.dur, 0.9)));
  const from = j > 0 && t < num(keys[j] .at, 0) + dur(keys[j] ) ? j - 1 : -1;
  const raw = from >= 0 ? (t - num(keys[j] .at, 0)) / dur(keys[j] ) : 1;
  const p = settle(raw);

  holders.forEach((hd, i) => {
    hd.style.display = i === j || i === from ? "block" : "none";
    hd.style.zIndex = "";
  });

  holders.forEach((hd, i) => {
    hd.setAttribute("data-uncut-piece", keys[i] .piece);
    hd.setAttribute("data-uncut-at", String(num(keys[i] .at, 0)));
    hd.setAttribute("data-uncut-dur", String(dur(keys[i] )));
    hd.setAttribute("data-uncut-swap", from < 0 ? "" : i === j ? "in" : i === from ? "out" : "");
  });
  const bj = buildPiece(holders[j] , keys[j] );
  const boxJ = keyBox(keys[j] , bj);
  let box = boxJ;
  let bg = bj.bg;
  let press = num(keys[j] .press, 1);
  let carried = false;
  if (from >= 0) {
    const kf = keys[from] ;
    const kj = keys[j] ;
    const bf = buildPiece(holders[from] , kf);
    const boxF = keyBox(kf, bf);

    const start = startOf(from, keys, holders, dur);
    const b0 = start ? start.box : boxF;
    box = {
      x: b0.x + (boxJ.x - b0.x) * p,
      y: b0.y + (boxJ.y - b0.y) * p,
      w: b0.w + (boxJ.w - b0.w) * p,
      h: b0.h + (boxJ.h - b0.h) * p,
      r: b0.r + (boxJ.r - b0.r) * p,
    };
    bg = mixRgba(start ? start.bg : bf.bg, bj.bg, p);
    press = num(kf.press, 1) + (press - num(kf.press, 1)) * p;
    const same = kf.piece === kj.piece && (kf.index ?? 0) === (kj.index ?? 0) && kf.theme === kj.theme;
    holders[from] .style.display = same ? "none" : "block";
    if (!same) {

      const [dx, dy] = DIRS[kj.from || "down"] || DIRS.down ;
      const out = smooth((raw - 0.04) / 0.3);
      const go = out * out;
      const blurOut = 14 * smooth(raw / 0.3);
      if (covers(kf)) {
        const rf = restAt(bf, boxF, true);
        const st = bf.node.style;
        const fade = smooth((raw - 0.3) / 0.35);
        st.transform = `translate(${rf.x - (box.x - box.w / 2)}px, ${rf.y - (box.y - box.h / 2)}px) scale(${rf.s})`;
        st.opacity = String(Math.round((1 - fade) * 1000) / 1000);
        st.filter = "none";
        st.visibility = fade < 0.999 ? "visible" : "hidden";
        st.maskImage = "";
      } else fitInto(bf, box.w, box.h, 1 - out, blurOut, -dx * 0.35 * box.w * go, -dy * 0.35 * box.h * go, false, 1 - 0.06 * out);
      const pic = covers(kj);
      const inn = pic ? smooth((raw - 0.08) / 0.27) : smooth((raw - 0.18) / 0.3);
      const arrive = 1 - settle(Math.max(0, (raw - 0.08) / 0.92));
      fitInto(
        bj,
        box.w,
        box.h,
        inn,
        (pic ? 8 : 14) * (1 - smooth((raw - (pic ? 0.1 : 0.16)) / 0.45)),
        dx * 0.35 * box.w * arrive,
        dy * 0.35 * box.h * arrive,
        covers(kj),
        1 + 0.05 * arrive,
      );
      if (kj.carry?.length) {
        carry(host, kf, kj, bf, bj, boxF, boxJ, p, raw, hidden);
        carried = true;
      }
    } else {

      const pf = start ? start.at : placeOf(bf, boxF, covers(kf));
      const pj = placeOf(bj, boxJ, covers(kj));
      const s = pf.s + (pj.s - pf.s) * p;
      const oy = pf.y + (pj.y - pf.y) * p;
      const place = (b , sc) => {
        const st = b.node.style;
        st.transform = `translate(${(box.w - b.w * sc) / 2}px, ${oy}px) scale(${sc})`;
        st.filter = "none";
        st.visibility = "visible";
      };
      place(bj, s);
      const st = bj.node.style;
      st.opacity = "1";
      const end = (box.h - oy) / s - bj.pad;
      const old = Math.max(0, bf.h - bf.pad);
      const grew = bj.h > bf.h + 0.5 && Math.abs(bj.w - bf.w) < 0.5;
      const a = grew ? smooth((raw - 0.1) / 0.45) : 1;
      const cut = bj.pad > 0 && end < bj.h - bj.pad - 0.5;
      const stops = [];
      if (a < 0.999) stops.push(`#000 ${old.toFixed(2)}px`, `rgb(0 0 0 / ${a.toFixed(3)}) ${(old + 1).toFixed(2)}px`);
      if (cut)
        stops.push(`rgb(0 0 0 / ${a.toFixed(3)}) ${Math.max(end, old + 1).toFixed(2)}px`, `transparent ${(Math.max(end, old + 1) + bj.pad / 2).toFixed(2)}px`);
      st.maskImage = stops.length ? `linear-gradient(to bottom, ${a < 0.999 ? "" : "#000 0px, "}${stops.join(", ")})` : "";

      const fade = Math.abs(bj.w - bf.w) < 0.5 ? smooth(raw / 0.45) : 1;
      const hf = holders[from] ;
      if (fade < 0.999) {
        hf.style.display = "block";
        hf.style.zIndex = "1";
        place(bf, s * (bj.w / bf.w));
        bf.node.style.opacity = String(Math.round((1 - fade) * 1000) / 1000);
        bf.node.style.maskImage = bf.pad > 0 ? `linear-gradient(to bottom, #000 ${old.toFixed(2)}px, transparent ${(old + bf.pad / 2).toFixed(2)}px)` : "";
      }
    }
  } else fitInto(bj, box.w, box.h, 1, 0, 0, 0, covers(keys[j] ));
  if (!carried) {
    const layer = host.querySelector(":scope > .uncut-ui-carry") ;
    if (layer) layer.style.display = "none";
  }
  shell.style.cssText = `position:absolute;left:${box.x - box.w / 2}px;top:${box.y - box.h / 2}px;width:${box.w}px;height:${box.h}px;border-radius:${Math.min(box.r, box.w / 2, box.h / 2)}px;background:${bg};overflow:hidden;transform:scale(${press});transform-origin:50% 50%${keys[j] .shadow === false || (from >= 0 && keys[from] .shadow === false && raw < 0.6) ? "" : ";box-shadow:0 1px 2px rgb(0 0 0 / 8%), 0 14px 40px rgb(0 0 0 / 14%)"}`;
  return { x: box.x, y: box.y, w: box.w, h: box.h, r: box.r, p: from >= 0 ? p : 1, key: j, el: bj.el, type: (bj.font * boxJ.w) / bj.w };
}

function snapshot(el) {
  const view = el.ownerDocument.defaultView ;
  const copy = el.cloneNode(true) ;
  const src = [el, ...el.querySelectorAll("*")];
  const dst = [copy, ...copy.querySelectorAll("*")];
  src.forEach((s, i) => {
    const cs = view.getComputedStyle(s);
    let css = "";
    for (let j = 0; j < cs.length; j++) {
      const k = cs[j] ;
      if (k === "visibility" || k.startsWith("transition") || k.startsWith("animation")) continue;
      css += `${k}:${cs.getPropertyValue(k)};`;
    }
    dst[i] .setAttribute("style", css);
  });
  copy.style.position = "absolute";
  copy.style.left = copy.style.top = "0px";
  copy.style.margin = "0";
  copy.style.transform = "none";
  copy.style.transformOrigin = "0 0";
  copy.style.opacity = "1";
  copy.style.boxShadow = "none";
  copy.style.width = `${el.offsetWidth}px`;
  copy.style.height = `${el.offsetHeight}px`;

  copy.style.maxWidth = copy.style.maxHeight = "none";
  copy.style.minWidth = copy.style.minHeight = "0";
  copy.style.boxSizing = "border-box";
  copy.style.visibility = "visible";
  return copy;
}

const isPieceKey = (v) => !!v && typeof v === "object" && typeof (v).piece === "string";
const isElement = (v) => !!v && typeof v === "object" && "nodeType" in (v);

function fly(host , t , f) {
  const doc = host.ownerDocument;
  ensureCss(doc);
  const id = f.id ?? "0";
  let layer = [...host.children].find((c) => c.classList.contains("uncut-ui-fly") && c.getAttribute("data-fly") === id) ;
  if (!layer) {
    layer = doc.createElement("div") ;
    layer.className = "uncut-ui-fly";
    layer.setAttribute("data-fly", id);
    layer.innerHTML = '<div class="uncut-ui-fly-box"><div class="uncut-ui-fly-a"></div><div class="uncut-ui-fly-b"></div></div>';
    host.appendChild(layer);
  }
  layer.__snaps ??= new Map();
  layer.style.cssText = "position:absolute;left:0;top:0;width:0;height:0;overflow:visible;pointer-events:none;z-index:50";
  const box = layer.firstElementChild ;
  const slotA = box.children[0] ;
  const slotB = box.children[1] ;
  const dur = Math.max(0.05, num(f.dur, 0.9));
  const raw = (t - f.at) / dur;
  const to = isElement(f.to) ? f.to : null;
  const from = isElement(f.from) ? f.from : null;

  if (to) {
    if (raw < 1 && (raw >= 0 || isPieceKey(f.from))) to.setAttribute("data-uncut-fly-hidden", "");
    else to.removeAttribute("data-uncut-fly-hidden");
  }
  if (from && f.leave) from.style.visibility = raw >= 0 ? "hidden" : "";

  if (raw >= 1 || !f.to || !f.from || (raw < 0 && !isPieceKey(f.from))) {
    layer.style.display = "none";
    return { x: 0, y: 0, w: 0, h: 0, p: raw >= 1 ? 1 : 0, el: null };
  }

  let A ;
  let built = null;
  let press = 1;
  if (isPieceKey(f.from)) {
    const k = typedKey(resolveKey(f.from, host), t, host);
    built = buildPiece(slotA, k);
    const b = keyBox(k, built);
    A = { x: b.x - b.w / 2, y: b.y - b.h / 2, w: b.w, h: b.h };
    press = num(k.press, 1);
  } else if (from) A = rectIn(from, host);
  else A = f.from ;
  const B = to ? rectIn(to, host) : (f.to);

  if ((to && !(B.w > 0 && B.h > 0)) || (from && !(A.w > 0 && A.h > 0))) {
    layer.style.display = "none";
    return { x: 0, y: 0, w: 0, h: 0, p: 0, el: null };
  }

  if (raw < 0 && !built) {
    layer.style.display = "none";
    return { x: A.x + A.w / 2, y: A.y + A.h / 2, w: A.w, h: A.h, p: 0, el: null };
  }
  layer.style.display = "block";
  const q = Math.max(0, raw);
  const p = settle(q);
  const arc = num(f.arc, 0) * 4 * p * (1 - p);
  const cur = { x: A.x + (B.x - A.x) * p, y: A.y + (B.y - A.y) * p + arc, w: A.w + (B.w - A.w) * p, h: A.h + (B.h - A.h) * p };

  const snap = (slot , el) => {
    const key = `${el.outerHTML.length}:${el.offsetWidth}x${el.offsetHeight}:${el.outerHTML.slice(0, 400)}:${el.textContent}`;
    let s = layer .__snaps .get(slot);
    if (!s || s.key !== key) {
      const view = doc.defaultView ;
      const cs = view.getComputedStyle(el);
      const node = snapshot(el);
      node.removeAttribute("data-uncut-fly-hidden");
      node.style.backgroundColor = "transparent";
      node.style.borderRadius = "0";
      node.style.border = "0";
      s = { key, node, w: el.offsetWidth || 1, h: el.offsetHeight || 1, bg: cs.backgroundColor, r: parseFloat(cs.borderTopLeftRadius) || 0 };
      layer .__snaps .set(slot, s);
    }
    return s;
  };
  const sb = to ? snap("b", to) : null;
  if (sb && slotB.firstElementChild !== sb.node) slotB.replaceChildren(sb.node);
  if (!sb) slotB.replaceChildren();
  let rA = 0;
  let bgA = "rgba(0, 0, 0, 0)";
  if (built) {
    rA = (built.radius * A.w) / built.w;
    bgA = built.bg;
  } else if (from) {
    const sa = snap("a", from);
    if (slotA.firstElementChild !== sa.node) slotA.replaceChildren(sa.node);
    rA = (sa.r * A.w) / sa.w;
    bgA = sa.bg;
  } else slotA.replaceChildren();
  const rB = sb ? (sb.r * B.w) / sb.w : rA;
  const bgB = sb ? sb.bg : bgA;

  const words = f.fit === "contain";
  const inB = words ? smooth((q - 0.34) / 0.16) : smooth((q - 0.2) / 0.25);
  const outA = words ? smooth((q - 0.18) / 0.16) : smooth((q - 0.32) / 0.18);
  const place = (node , w , h , alpha , cover) => {
    const s = cover ? Math.max(cur.w / w, cur.h / h) : Math.min(cur.w / w, cur.h / h);
    node.style.transformOrigin = "0 0";
    node.style.transform = `translate(${(cur.w - w * s) / 2}px, ${(cur.h - h * s) / 2}px) scale(${s})`;
    node.style.opacity = String(Math.round(alpha * 1000) / 1000);
    node.style.visibility = alpha > 0.001 ? "visible" : "hidden";
  };
  slotA.style.cssText = slotB.style.cssText = "position:absolute;left:0;top:0;width:0;height:0;overflow:visible";
  if (built) {
    built.node.style.position = "absolute";
    place(built.node, built.w, built.h, raw < 0 ? 1 : 1 - outA, false);
  } else if (slotA.firstElementChild) {
    const sa = layer.__snaps.get("a") ;
    place(sa.node, sa.w, sa.h, 1 - outA, f.fit !== "contain");
  }
  if (sb) place(sb.node, sb.w, sb.h, raw < 0 ? 0 : inB, f.fit !== "contain");
  const bg = mixRgba(bgA, bgB, raw < 0 ? 0 : inB);
  const r = rA + (rB - rA) * p;
  const lift =
    raw < 0 ? (built && f.from && (f.from).shadow !== false ? 1 : 0) : Math.sin(Math.PI * Math.min(1, q * 1.4)) * (1 - p) + (built ? 1 - p : 0);
  const shadow =
    lift > 0.01
      ? `;box-shadow:0 ${(2 + 22 * lift).toFixed(1)}px ${(6 + 50 * lift).toFixed(1)}px rgb(0 0 0 / ${(0.1 + 0.22 * Math.min(1, lift)).toFixed(3)})`
      : "";
  const pz = raw < 0 ? press : 1;
  box.style.cssText = `position:absolute;left:${cur.x}px;top:${cur.y}px;width:${cur.w}px;height:${cur.h}px;border-radius:${Math.min(r, cur.w / 2, cur.h / 2)}px;background:${bg};overflow:hidden;transform:scale(${pz});transform-origin:50% 50%${shadow}`;
  return { x: cur.x + cur.w / 2, y: cur.y + cur.h / 2, w: cur.w, h: cur.h, p: raw < 0 ? 0 : p, el: built?.el ?? null };
}

function piece(host , id , props) {
  return sequence(host, 0, [{ ...props, piece: id, at: 0 }]).el;
}

function frameText(
  target ,
  host ,
  o ,
) {
  const W = num(o?.width, 1080);
  const H = num(o?.height, 1350);
  const want = num(o?.text, 0.048);
  const safe = Math.max(0, Math.min(num(o?.safe, 72), W / 2 - 1, H / 2 - 1));
  const pad = num(o?.pad, 8);

  const els = (isElement(target) ? [target] : [...(target)]).filter(Boolean);
  const doc = host.ownerDocument;
  const view = doc.defaultView;
  const hb = host.getBoundingClientRect();
  const hs = host.offsetWidth ? hb.width / host.offsetWidth : 1;
  let x0 = Infinity,
    y0 = Infinity,
    x1 = -Infinity,
    y1 = -Infinity;
  const grow = (r) => {
    if (!r.width || !r.height) return;
    x0 = Math.min(x0, (r.left - hb.left) / hs);
    y0 = Math.min(y0, (r.top - hb.top) / hs);
    x1 = Math.max(x1, (r.right - hb.left) / hs);
    y1 = Math.max(y1, (r.bottom - hb.top) / hs);
  };

  const sizes = [];
  for (const el of els) {
    const walk = doc.createTreeWalker(el, 4 /* NodeFilter.SHOW_TEXT */);
    for (let n = walk.nextNode(); n; n = walk.nextNode()) {
      const text = (n.nodeValue || "").trim();
      const p = n.parentElement;
      if (!text || !p) continue;
      const cs = view ? view.getComputedStyle(p) : null;
      if (cs && (cs.visibility === "hidden" || cs.display === "none" || cs.opacity === "0")) continue;
      const range = doc.createRange();
      range.selectNodeContents(n);
      const rects = range.getClientRects();
      if (!rects.length) continue;
      for (let i = 0; i < rects.length; i++) grow(rects[i] );
      const pr = p.getBoundingClientRect();
      const k = p.offsetWidth ? pr.width / p.offsetWidth : 1;
      sizes.push([(parseFloat(cs ? cs.fontSize : "12") || 12) * (k / hs), text.length]);
    }
    el.querySelectorAll("svg").forEach((s) => grow(s.getBoundingClientRect()));
  }
  if (!sizes.length) {
    for (const el of els) grow(el.getBoundingClientRect());
    sizes.push([12, 1]);
  }
  if (!Number.isFinite(x0)) return { x: 0, y: 0, zoom: 1, text: 0, fits: false };
  sizes.sort((a, b) => a[0] - b[0]);
  const total = sizes.reduce((s, x) => s + x[1], 0);
  let acc = 0;
  let font = sizes[sizes.length - 1] [0];
  for (const [px, n] of sizes)
    if ((acc += n) >= total / 2) {
      font = px;
      break;
    }
  const bw = x1 - x0 + 2 * pad,
    bh = y1 - y0 + 2 * pad;
  const zText = (want * H) / Math.max(1, font);
  const zFit = Math.min((W - 2 * safe) / Math.max(1, bw), (H - 2 * safe) / Math.max(1, bh));
  const zoom = Math.min(zText, zFit);
  return { x: (x0 + x1) / 2, y: (y0 + y1) / 2, zoom, text: Math.round(((font * zoom) / H) * 10000) / 10000, fits: zText <= zFit + 1e-9 };
}

function rectIn(el , host) {
  const a = el.getBoundingClientRect();
  const b = host.getBoundingClientRect();
  const s = host.offsetWidth ? b.width / host.offsetWidth : 1;
  return { x: (a.left - b.left) / s, y: (a.top - b.top) / s, w: a.width / s, h: a.height / s };
}

function cursor(host , o) {
  const doc = host.ownerDocument;
  let el = host.querySelector(":scope > .uncut-ui-cursor") ;
  if (!el) {
    el = doc.createElement("div");
    el.className = "uncut-ui-cursor";
    el.innerHTML = CURSOR_SVG;
    host.appendChild(el);
  }
  const size = num(o.size, 28);
  el.style.cssText = `position:absolute;left:0;top:0;width:${size}px;height:${size * 1.5}px;pointer-events:none;z-index:1000;transform-origin:${size * 0.18}px ${size * 0.1}px;transform:translate(${o.x - size * 0.18}px,${o.y - size * 0.1}px) scale(${num(o.scale, 1)})`;
  return el;
}

const SPINNER_SVG =
  '<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="lucide lucide-loader-circle spin"><path d="M21 12a9 9 0 1 1-6.219-8.56"></path></svg>';
const CURSOR_SVG =
  '<svg viewBox="0 0 20 30" width="100%" height="100%" style="display:block;overflow:visible;filter:drop-shadow(0 1px 1.5px rgb(0 0 0 / 35%))"><path d="M3.6 3 L3.6 24.2 L8.6 19.4 L11.9 27 L15.1 25.6 L11.9 18.2 L18.6 18.2 Z" fill="#000" stroke="#fff" stroke-width="1.6" stroke-linejoin="round"/></svg>';

window.uncutUI = {
  parts: parts,
  size: size,
  slots: slots,
  mount: mount,
  find: find,
  findAll: findAll,
  piece: piece,
  sequence: sequence,
  fly: fly,
  rectIn: rectIn,
  frameText: frameText,
  cursor: cursor,
  timecode: timecode,
  css: css,
};
})();
