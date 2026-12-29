"use strict";
const review = JSON.parse(document.getElementById("review").textContent);
const byId = (id) => document.getElementById(id);
const video = byId("video");
const notesKey = "uncut.review." + review.reviewId;
const authorKey = "uncut.review.author";
let notes = [];
let spot;

function kept(key, otherwise) {
  try {
    return JSON.parse(localStorage.getItem(key)) ?? otherwise;
  } catch {
    return otherwise;
  }
}

function keep(key, value) {
  let isKept = true;
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    isKept = false;
  }
  byId("unsaved").hidden = isKept;
  byId("kept").hidden = !isKept;
}

function clock(seconds) {
  const tenths = Math.floor(seconds * 10 + 1e-6);
  const minutes = Math.floor(tenths / 600);
  return minutes + ":" + ((tenths % 600) / 10).toFixed(1).padStart(4, "0");
}

function newId() {
  const bytes = crypto.getRandomValues(new Uint8Array(9));
  return Array.from(bytes, (byte) => byte.toString(36).padStart(2, "0")).join("");
}

function make(tag, className, text) {
  const node = document.createElement(tag);
  node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function button(className, text, onClick) {
  const node = make("button", className, text);
  node.type = "button";
  node.addEventListener("click", onClick);
  return node;
}

function place(node, region) {
  node.style.left = region.x * 100 + "%";
  node.style.top = region.y * 100 + "%";
  node.style.width = region.w * 100 + "%";
  node.style.height = region.h * 100 + "%";
}

function showSpot(region) {
  byId("spot").hidden = !region;
  if (region) place(byId("spot"), region);
}

function chooseSpot(region) {
  spot = region;
  byId("mark").textContent = region ? "Remove the spot" : "Mark a spot";
  showSpot(region);
}

function goTo(note) {
  video.pause();
  video.currentTime = note.seconds;
  showSpot(note.region);
}

function row(note) {
  const node = make("li", "");
  const head = make("header", "");
  head.append(button("time", clock(note.seconds), () => goTo(note)));
  if (note.author) head.append(make("span", "who", note.author));
  const remove = button("remove", "Remove", () => {
    notes = notes.filter((other) => other.id !== note.id);
    changed();
  });
  head.append(remove);
  node.append(head, make("p", "", note.text));
  return node;
}

function pin(note) {
  const node = button("", "", () => goTo(note));
  node.title = clock(note.seconds) + " " + note.text;
  node.setAttribute("aria-label", node.title);
  node.style.left = (video.duration ? (note.seconds / video.duration) * 100 : 0) + "%";
  return node;
}

function draw() {
  const sorted = [...notes].sort((a, b) => a.seconds - b.seconds);
  byId("notes").replaceChildren(...sorted.map(row));
  byId("pins").replaceChildren(...sorted.map(pin));
  byId("none").hidden = notes.length > 0;
  byId("done").textContent = "";
  byId("block").hidden = true;
}

function changed() {
  keep(notesKey, notes);
  draw();
}

function handedOver() {
  const { format, reviewId, project, cut, from } = review;
  return JSON.stringify({ format, reviewId, project, cut, from, comments: notes }, null, 1);
}

function drawSpots(isOn) {
  byId("draw").hidden = !isOn;
  byId("mark").setAttribute("aria-pressed", String(isOn));
  if (isOn) video.pause();
}

function pointOf(event) {
  const bounds = byId("stage").getBoundingClientRect();
  const share = (at, length) => Math.min(1, Math.max(0, at / length));
  return {
    x: share(event.clientX - bounds.left, bounds.width),
    y: share(event.clientY - bounds.top, bounds.height),
  };
}

function boxOf(a, b) {
  return { x: Math.min(a.x, b.x), y: Math.min(a.y, b.y), w: Math.abs(a.x - b.x), h: Math.abs(a.y - b.y) };
}

function listenForSpots() {
  const area = byId("draw");
  let start;
  area.addEventListener("pointerdown", (event) => {
    start = pointOf(event);
    area.setPointerCapture(event.pointerId);
  });
  area.addEventListener("pointermove", (event) => {
    if (start) showSpot(boxOf(start, pointOf(event)));
  });
  area.addEventListener("pointerup", (event) => {
    if (!start) return;
    const region = boxOf(start, pointOf(event));
    start = undefined;
    drawSpots(false);
    chooseSpot(region.w > 0.005 && region.h > 0.005 ? region : undefined);
  });
}

function addNote() {
  const text = byId("text").value.trim();
  if (!text) return;
  const note = { id: newId(), seconds: Math.round(video.currentTime * 1000) / 1000, text, at: new Date().toISOString() };
  const author = byId("author").value.trim();
  if (author) note.author = author;
  if (spot) note.region = spot;
  keep(authorKey, author);
  notes.push(note);
  byId("text").value = "";
  chooseSpot(undefined);
  changed();
}

function saveFile() {
  const url = URL.createObjectURL(new Blob([handedOver()], { type: "application/json" }));
  const link = make("a", "");
  link.href = url;
  link.download = review.fileName;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 10000);
  byId("done").textContent = "Saved. Send the file to the editor.";
}

async function copyNotes() {
  const block = byId("block");
  block.value = handedOver();
  try {
    await navigator.clipboard.writeText(block.value);
    byId("done").textContent = "Copied. Paste it to the editor.";
  } catch {
    block.hidden = false;
    block.select();
    byId("done").textContent = "Copy the text below.";
  }
}

function pieceOf(node) {
  const text = atob(node.textContent);
  node.remove();
  return Uint8Array.from(text, (letter) => letter.charCodeAt(0));
}

function loadVideo() {
  const pieces = [...document.querySelectorAll("script.piece")].map(pieceOf);
  video.src = URL.createObjectURL(new Blob(pieces, { type: "video/mp4" }));
}

function showTime() {
  byId("at").textContent = clock(video.currentTime);
}

function fitStage() {
  const stage = byId("stage");
  stage.style.aspectRatio = review.width + " / " + review.height;
  stage.style.width = "min(100%, calc(" + (window.innerWidth > 860 ? "(100vh - 130px)" : "56vh") + " * " + review.width / review.height + "))";
}

function start() {
  const stored = kept(notesKey, []);
  notes = Array.isArray(stored) ? stored : [];
  byId("title").textContent = review.project;
  byId("author").value = kept(authorKey, "");
  byId("author").maxLength = review.authorMax;
  byId("text").maxLength = review.textMax;
  video.addEventListener("timeupdate", showTime);
  video.addEventListener("seeked", showTime);
  video.addEventListener("loadedmetadata", draw);
  video.addEventListener("loadeddata", () => (byId("loading").hidden = true));
  video.addEventListener("play", () => showSpot(spot));
  video.addEventListener("error", () => {
    byId("loading").hidden = true;
    byId("problem").hidden = false;
  });
  window.addEventListener("resize", fitStage);
  document.addEventListener("DOMContentLoaded", loadVideo);
  byId("text").addEventListener("focus", () => video.pause());
  byId("text").addEventListener("keydown", (event) => {
    if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) addNote();
  });
  byId("add").addEventListener("submit", (event) => {
    event.preventDefault();
    addNote();
  });
  byId("mark").addEventListener("click", () => (spot ? chooseSpot(undefined) : drawSpots(byId("draw").hidden)));
  byId("save").addEventListener("click", saveFile);
  byId("copy").addEventListener("click", copyNotes);
  listenForSpots();
  fitStage();
  showTime();
  draw();
}

start();
