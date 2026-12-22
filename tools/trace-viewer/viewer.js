// @ts-check
// Spec: docs/specs/evidence-replay-and-testing.md (FTR-DEV-007).
"use strict";

/**
 * @template {keyof HTMLElementTagNameMap} K
 * @param {K} tag
 * @param {string} id
 * @returns {HTMLElementTagNameMap[K]}
 */
function element(tag, id) {
  const node = document.getElementById(id);
  if (!node || node.localName !== tag) throw new Error("Missing viewer control.");
  return /** @type {HTMLElementTagNameMap[K]} */ (node);
}

const fileInput = element("input", "file");
const statusLine = element("p", "status");
const intro = element("div", "intro");
const viewer = element("div", "viewer");
const frameImage = element("img", "frame");
const gap = element("p", "gap");
const caption = element("figcaption", "caption");
const seek = element("input", "seek");
const sequence = element("b", "sequence");
const previous = element("button", "previous");
const play = element("button", "play");
const next = element("button", "next");
const loop = element("input", "loop");
const evidence = element("dl", "evidence");
const recording = element("dl", "recording");
const redacted = element("p", "redacted");

/** @type {Awaited<ReturnType<typeof readTrace>> | undefined} */
let trace;
/** @type {number | undefined} */
let timer;
/** @type {string | undefined} */
let imageUrl;
let pending = new AbortController();

/** @param {HTMLElement} container @param {Record<string, string | number | null>} values */
function details(container, values) {
  container.replaceChildren();
  for (const [label, value] of Object.entries(values)) {
    const key = document.createElement("dt");
    const description = document.createElement("dd");
    key.textContent = label;
    description.textContent = String(value ?? "Unavailable");
    container.append(key, description);
  }
}

function pause() {
  window.clearInterval(timer);
  timer = undefined;
  play.textContent = "Play";
}

function clearFrame() {
  frameImage.hidden = true;
  frameImage.removeAttribute("src");
  if (imageUrl) URL.revokeObjectURL(imageUrl);
  imageUrl = undefined;
}

function showStep() {
  if (!trace) return;
  const entry = trace.entries[seek.valueAsNumber - trace.first];
  if (!entry) return;
  const { step, frame } = entry;
  sequence.textContent = `Step ${step} of ${trace.recording.count}`;
  const atStart = step === trace.first;
  const atEnd = step === Number(seek.max);
  // Disabling the focused button would drop keyboard navigation to the page.
  if ((atStart && document.activeElement === previous) || (atEnd && document.activeElement === next)) {
    seek.focus({ preventScroll: true });
  }
  previous.disabled = atStart;
  next.disabled = atEnd;
  details(evidence, {
    Time: entry.time, Family: entry.family, Action: entry.action,
    Actor: entry.actor, "Scene (expected)": entry.scene, Policy: entry.policy,
    "Frame SHA-256": frame?.digest ?? null,
  });
  clearFrame();
  const asset = frame && trace.assets.find(item => item.digest === frame.digest);
  const png = frame && trace.frames.get(frame.digest);
  annotations.show(step, asset ?? undefined);
  if (!frame || !asset || !png) {
    gap.hidden = false;
    caption.textContent = "No frame linked to this step";
    return;
  }
  gap.hidden = true;
  const link = trace.version === 2 ? `Runtime step ${step} · Scene revision ${entry.scene}` : "Manual link";
  caption.textContent = `${link} · ${frame.source} · ${asset.width} × ${asset.height} px`;
  imageUrl = URL.createObjectURL(png);
  frameImage.src = imageUrl;
  frameImage.alt = `Capture linked to step ${step}`;
  frameImage.hidden = false;
}

/** @param {File | undefined} file */
async function openRecording(file) {
  if (!file || !annotations.reset()) return;
  pending.abort();
  pending = new AbortController();
  const { signal } = pending;
  pause();
  clearFrame();
  trace = undefined;
  viewer.hidden = true;
  intro.hidden = false;
  recording.replaceChildren();
  evidence.replaceChildren();
  statusLine.classList.remove("error");
  statusLine.textContent = "Checking recording and frames…";
  try {
    const result = await readTrace(file, signal);
    signal.throwIfAborted();
    const { first, entries, recording: info } = result;
    const last = first + entries.length - 1;
    const count = entries.filter(item => item.frame).length;
    seek.min = String(first);
    seek.max = String(last);
    seek.value = seek.min;
    loop.checked = false;
    seek.disabled = entries.length === 1;
    play.disabled = seek.disabled;
    details(recording, {
      App: info.app, Status: info.completeness, "Trace version": result.version,
      ID: info.id, Generation: info.generation,
      Revision: info.revision, Start: info.start, End: info.end,
    });
    redacted.textContent = result.redacted.join(", ");
    statusLine.textContent = `Steps ${first}–${last} of ${info.count} · ${count} with frames · ${info.completeness} recording`;
    trace = result;
    showStep();
    intro.hidden = true;
    viewer.hidden = false;
    if (!seek.disabled && document.activeElement === fileInput) seek.focus();
  } catch (error) {
    if (signal.aborted) return;
    statusLine.classList.add("error");
    statusLine.textContent = error instanceof TraceError ? error.message : "Invalid or unreadable trace file.";
  }
}

fileInput.addEventListener("change", () => {
  const file = fileInput.files?.[0];
  fileInput.value = "";
  void openRecording(file);
});

document.addEventListener("dragover", event => event.preventDefault());
document.addEventListener("drop", event => {
  event.preventDefault();
  const file = event.dataTransfer?.files[0];
  if (file?.name.toLowerCase().endsWith(".json")) {
    void annotations.open(file);
  } else {
    void openRecording(file);
  }
});

seek.addEventListener("input", () => {
  pause();
  showStep();
});
previous.addEventListener("click", () => {
  pause();
  seek.stepDown();
  showStep();
});
next.addEventListener("click", () => {
  pause();
  seek.stepUp();
  showStep();
});
play.addEventListener("click", () => {
  if (timer !== undefined) return pause();
  annotations.cancel();
  if (next.disabled) {
    seek.value = seek.min;
    showStep();
  }
  play.textContent = "Pause";
  timer = window.setInterval(() => {
    if (next.disabled) {
      seek.value = seek.min;
    } else {
      seek.stepUp();
    }
    showStep();
    if (next.disabled && !loop.checked) pause();
  }, 1000);
});

// A separate, in-memory annotation layer. The stage keeps the PNG and SVG
// centered with identical aspect-ratio rules, including after a resize.
function createAnnotations() {
  const input = element("input", "marks-file");
  const download = element("button", "export-marks");
  const jump = element("select", "marked");
  const draw = element("button", "draw");
  const remove = element("button", "remove");
  const note = element("input", "note");
  const editor = element("div", "editor");
  const hint = element("p", "instructions");
  const status = element("p", "marks-status");
  const svg = document.querySelector("svg#overlay");
  const rect = document.querySelector("rect#region");
  if (!(svg instanceof SVGSVGElement) || !(rect instanceof SVGRectElement)) {
    throw new Error("Missing annotation controls.");
  }
  const overlay = svg;
  const region = rect;

  /** @type {Map<number, FrameAnnotation>} */
  let marks = new Map();
  /** @type {{id:number, x:number, y:number} | undefined} */
  let drag;
  /** @type {LoadedTrace["assets"][number] | undefined} */
  let asset;
  let step = 0;
  let dirty = false;
  let revision = 0;

  /** @param {FrameBounds | undefined} bounds */
  function paint(bounds) {
    region.setAttribute("visibility", bounds ? "visible" : "hidden");
    if (!bounds) return;
    region.setAttribute("x", String(bounds.x));
    region.setAttribute("y", String(bounds.y));
    region.setAttribute("width", String(bounds.width));
    region.setAttribute("height", String(bounds.height));
  }

  function cancel() {
    if (drag && overlay.hasPointerCapture(drag.id)) overlay.releasePointerCapture(drag.id);
    drag = undefined;
    overlay.classList.remove("drawing");
    draw.setAttribute("aria-pressed", "false");
    const mark = marks.get(step);
    paint(mark?.bounds);
    draw.disabled = !asset;
    draw.textContent = mark ? "Redraw box" : "Draw box";
    hint.textContent = asset ? "One box per captured step. Notes are limited to 256 characters."
      : "Choose a step with a frame to draw a box.";
  }

  function refresh() {
    cancel();
    const mark = marks.get(step);
    note.value = mark?.text ?? "";
    editor.hidden = !mark;
    jump.replaceChildren(new Option(`Marked steps (${marks.size})`, ""));
    for (const key of [...marks.keys()].sort((a, b) => a - b)) {
      jump.add(new Option(`Step ${key}`, String(key)));
    }
    jump.disabled = marks.size === 0;
    download.disabled = !dirty && marks.size === 0;
  }

  function changed() {
    dirty = true;
    revision++;
    download.disabled = false;
    status.classList.remove("error");
    status.textContent = "Unsaved annotations. Export to keep your changes.";
  }

  /** @param {PointerEvent} event */
  function point(event) {
    const matrix = overlay.getScreenCTM();
    if (!matrix) return;
    return new DOMPoint(event.clientX, event.clientY).matrixTransform(matrix.inverse());
  }

  /** @param {PointerEvent} event @returns {FrameBounds | undefined} */
  function rectangle(event) {
    if (!asset || !drag || drag.id !== event.pointerId) return;
    const end = point(event);
    if (!end) return;
    const x = Math.round(Math.max(0, Math.min(asset.width, end.x)));
    const y = Math.round(Math.max(0, Math.min(asset.height, end.y)));
    if (x === drag.x || y === drag.y) return;
    return { x: Math.min(x, drag.x), y: Math.min(y, drag.y),
      width: Math.abs(x - drag.x), height: Math.abs(y - drag.y), coordinateSpace: "frame-pixel" };
  }

  draw.addEventListener("click", () => {
    if (overlay.classList.contains("drawing")) return cancel();
    pause();
    overlay.classList.add("drawing");
    draw.setAttribute("aria-pressed", "true");
    draw.textContent = "Cancel";
    hint.textContent = "Drag across the image to mark an area. Escape cancels.";
  });
  overlay.addEventListener("pointerdown", event => {
    if (!asset || !event.isPrimary || event.button !== 0 || !overlay.classList.contains("drawing")) return;
    const start = point(event);
    if (!start || start.x < 0 || start.y < 0 || start.x > asset.width || start.y > asset.height) return;
    drag = { id: event.pointerId, x: Math.round(start.x), y: Math.round(start.y) };
    overlay.setPointerCapture(event.pointerId);
  });
  overlay.addEventListener("pointermove", event => {
    if (drag?.id === event.pointerId) paint(rectangle(event));
  });
  overlay.addEventListener("pointerup", event => {
    if (!asset || drag?.id !== event.pointerId) return;
    const bounds = rectangle(event);
    if (bounds) {
      marks.set(step, { rec_seq: step, sha256: asset.digest, bounds, text: note.value });
      changed();
    }
    refresh();
  });
  overlay.addEventListener("lostpointercapture", event => {
    if (drag?.id === event.pointerId) cancel();
  });
  document.addEventListener("keydown", event => {
    if (event.key === "Escape") cancel();
  });
  note.addEventListener("focus", pause);
  note.addEventListener("input", () => {
    const mark = marks.get(step);
    if (!mark) return;
    mark.text = note.value;
    changed();
  });
  remove.addEventListener("click", () => {
    marks.delete(step);
    changed();
    refresh();
  });
  jump.addEventListener("change", () => {
    if (!jump.value) return;
    pause();
    seek.value = jump.value;
    showStep();
  });

  /** @param {unknown} problem */
  function report(problem) {
    status.classList.add("error");
    status.textContent = problem instanceof TraceError ? problem.message : "Invalid or unreadable annotations.";
  }

  download.addEventListener("click", () => {
    if (!trace) return;
    try {
      const url = URL.createObjectURL(exportAnnotations(trace, marks));
      const link = document.createElement("a");
      link.download = "cavetto-annotations.json";
      link.href = url;
      window.setTimeout(() => URL.revokeObjectURL(url), 30000);
      link.click();
      dirty = false;
      status.classList.remove("error");
      status.textContent = "Annotation download requested. Keep the original recording.";
    } catch (error) {
      report(error);
    }
  });

  function canReplace() {
    return !dirty || window.confirm("Discard unsaved annotation changes?");
  }

  input.addEventListener("change", () => {
    const file = input.files?.[0];
    input.value = "";
    if (file) void open(file);
  });

  /** @param {File} file */
  async function open(file) {
    if (!trace) return report(new TraceError("Open the original recording before importing annotations."));
    const request = ++revision;
    try {
      const result = await readAnnotations(file, trace);
      if (request !== revision || !canReplace()) return;
      pause();
      marks = result;
      dirty = false;
      seek.value = marks.size ? String(Math.min(...marks.keys())) : seek.min;
      showStep();
      status.classList.remove("error");
      status.textContent = `Loaded ${marks.size} ${marks.size === 1 ? "box" : "boxes"}. Original evidence unchanged.`;
    } catch (error) {
      if (request === revision) report(error);
    }
  }

  return {
    open,
    cancel,
    /** @param {number} current @param {typeof asset} image */
    show(current, image) {
      step = current;
      asset = image;
      if (asset) overlay.setAttribute("viewBox", `0 0 ${asset.width} ${asset.height}`);
      refresh();
    },
    reset() {
      if (!canReplace()) return false;
      revision++;
      dirty = false;
      marks.clear();
      asset = undefined;
      refresh();
      status.textContent = "";
      return true;
    },
  };
}

const annotations = createAnnotations();
