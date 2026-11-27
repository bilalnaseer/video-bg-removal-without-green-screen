import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open, save } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { KeepEditor, type Tool } from "./keep";
import { Viewer, type BgMode, type View } from "./viewer";

/* ---------- Types shared with the Rust side ---------- */
interface Settings {
  threshold: number;
  softness: number;
  grow: number;
  feather: number;
  smoothing: number;
  keepFeather: number;
}
interface VideoMeta {
  path: string;
  name: string;
  width: number;
  height: number;
  previewWidth: number;
  previewHeight: number;
  fps: number;
  frameCount: number;
  duration: number | null;
  hasAudio: boolean;
  settings: Settings;
  presetPath: string | null;
  keepMaskPath: string | null;
  defaultExport: string;
}

/* ---------- Settings UI (same sliders as the web preview) ---------- */
type Key = keyof Settings;
const SLIDERS: { id: Key; group: string; label: string; min: number; max: number; step: number; digits?: number; unit?: string; hint?: string }[] = [
  { id: "threshold", group: "person", label: "Threshold", min: 0.05, max: 0.95, step: 0.01, digits: 2, hint: "Higher cuts tighter around you" },
  { id: "softness", group: "person", label: "Edge softness", min: 0, max: 0.45, step: 0.01, digits: 2 },
  { id: "grow", group: "person", label: "Grow / shrink", min: -12, max: 12, step: 1, unit: " px", hint: "Negative trims halo, positive recovers hair" },
  { id: "feather", group: "person", label: "Edge blur", min: 0, max: 12, step: 0.5, unit: " px" },
  { id: "smoothing", group: "person", label: "Flicker smoothing", min: 0, max: 0.9, step: 0.05, digits: 2 },
  { id: "keepFeather", group: "keep", label: "Keep edge blur", min: 0, max: 8, step: 0.5, unit: " px" },
];
const DEFAULTS: Settings = { threshold: 0.5, softness: 0.12, grow: 0, feather: 2, smoothing: 0.4, keepFeather: 1 };

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const esc = (t: string) => t.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);
const fmt = (s: (typeof SLIDERS)[number], v: number) => (s.digits ? v.toFixed(s.digits) : String(v)) + (s.unit ?? "");
const baseName = (p: string) => p.split(/[\\/]/).pop() ?? p;

for (const group of ["person", "keep"]) {
  $(group + "Rows").innerHTML = SLIDERS.filter((s) => s.group === group)
    .map((s) => `<div class="row"><label for="${s.id}">${esc(s.label)}</label><output id="${s.id}Out"></output>` +
      `<input type="range" id="${s.id}" min="${s.min}" max="${s.max}" step="${s.step}">` +
      (s.hint ? `<small>${esc(s.hint)}</small>` : "") + `</div>`)
    .join("");
}
$("bgRows").innerHTML = `<div class="row" id="blurRow"><label for="bgBlur">Blur amount</label><output id="bgBlurOut"></output>` +
  `<input type="range" id="bgBlur" min="2" max="40" step="1" value="18"></div>`;

let toastTimer = 0;
function toast(msg: string) {
  const t = $("toast");
  t.textContent = msg;
  t.classList.add("show");
  clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => t.classList.remove("show"), 3200);
}
const errText = (e: unknown) => (typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e));

/* ---------- State ---------- */
const viewer = new Viewer($<HTMLCanvasElement>("gl"));
let meta: VideoMeta | null = null;
let settings: Settings = { ...DEFAULTS };
let current = 0;          // frame index shown (or being fetched)
let frameCount = 1;
let playing = false;
let inPoint: number | null = null;
let outPoint: number | null = null;
const keep = new KeepEditor($<HTMLCanvasElement>("ov"));

/* Preview prefs (per viewer, not part of the export) */
try {
  const p = JSON.parse(localStorage.getItem("bgr-preview") ?? "{}");
  if (p.view !== undefined) viewer.view = p.view;
  if (p.mode !== undefined) viewer.mode = p.mode;
  if (p.colour) ($("bgColor") as HTMLInputElement).value = p.colour;
  if (p.blur) viewer.blurPx = p.blur;
} catch { /* storage unavailable */ }
function savePrefs() {
  try {
    localStorage.setItem("bgr-preview", JSON.stringify({ view: viewer.view, mode: viewer.mode, colour: $<HTMLInputElement>("bgColor").value, blur: viewer.blurPx }));
  } catch { /* storage unavailable */ }
}

/* ---------- Frames: bgr:// protocol, latest request wins ---------- */
const PROTO = navigator.userAgent.includes("Windows") ? "http://bgr.localhost/" : "bgr://localhost/";
let wanted = -1;
let version = 0;          // bumps when settings or the keep mask change
let shownKey = "";
let busy = false;
let pendingUntil = 0;     // the frame version that includes the latest painted keep mask
const perf = { frames: 0, since: performance.now(), ms: 0 };

function want(n: number) {
  wanted = Math.max(0, Math.min(frameCount - 1, n));
  pump();
}

async function pump() {
  if (busy || !meta) return;
  busy = true;
  try {
    while (meta && `${wanted}:${version}` !== shownKey) {
      const n = wanted;
      const key = `${n}:${version}`;
      const t0 = performance.now();
      const res = await fetch(`${PROTO}frame/${n}?v=${version}`);
      if (!res.ok) {
        const msg = await res.text();
        const fc = await invoke<number>("frame_count").catch(() => frameCount);
        if (fc < frameCount) {          // ran past the real end: clamp and retry
          setFrameCount(fc);
          if (wanted >= fc) wanted = fc - 1;
          continue;
        }
        throw new Error(msg);
      }
      const fc = Number(res.headers.get("X-Frame-Count"));
      if (fc && fc !== frameCount) setFrameCount(fc);
      const buf = new Uint8Array(await res.arrayBuffer());
      viewer.setFrame(buf);
      if (viewer.pending && version >= pendingUntil) { viewer.pending = false; viewer.draw(); }
      shownKey = key;
      current = n;
      updateTime();
      perf.ms = perf.ms * 0.8 + (performance.now() - t0) * 0.2;
      perf.frames++;
      $("badge").textContent = "";
    }
  } catch (e) {
    $("badge").textContent = "Could not show this frame";
    toast(errText(e));
    playing = false;
    setPlayIcon();
  } finally {
    busy = false;
  }
}

function setFrameCount(n: number) {
  frameCount = Math.max(1, n);
  $<HTMLInputElement>("scrub").max = String(frameCount - 1);
  updateTime();
}

/* ---------- Transport ---------- */
const clock = (t: number) => `${Math.floor(t / 60)}:${(t % 60).toFixed(2).padStart(5, "0")}`;
function updateTime() {
  if (!meta) return;
  const fps = meta.fps || 25;
  $("time").textContent = `${clock(current / fps)} / ${clock(frameCount / fps)}`;
  if (!scrubbing) $<HTMLInputElement>("scrub").value = String(current);
}
let scrubbing = false;
$("scrub").addEventListener("input", (e) => {
  scrubbing = true;
  if (playing) togglePlay();
  want(Number((e.target as HTMLInputElement).value));
});
$("scrub").addEventListener("change", () => { scrubbing = false; updateTime(); });

function setPlayIcon() {
  $("playBtn").textContent = playing ? "❚❚" : "▶";
  $("playBtn").setAttribute("aria-label", playing ? "Pause" : "Play");
}
let playStart = 0;
let playFrom = 0;
function togglePlay() {
  if (!meta) return;
  playing = !playing;
  setPlayIcon();
  if (playing) {
    playFrom = current >= frameCount - 1 ? 0 : current;
    playStart = performance.now();
    requestAnimationFrame(tick);
  }
}
function tick(now: number) {
  if (!playing || !meta) return;
  let target = playFrom + Math.floor(((now - playStart) / 1000) * meta.fps);
  if (target >= frameCount) {             // loop
    playFrom = 0;
    playStart = now;
    target = 0;
  }
  // If the engine is slower than real time, frames are skipped rather than drifting.
  if (!busy) want(target);
  requestAnimationFrame(tick);
}
setInterval(() => {
  const dt = (performance.now() - perf.since) / 1000;
  $("perf").textContent = meta && perf.frames ? `${meta.previewWidth}×${meta.previewHeight} · ${perf.ms.toFixed(0)} ms/frame` +
    (playing ? ` · ${(perf.frames / dt).toFixed(0)} fps` : "") : "";
  perf.frames = 0;
  perf.since = performance.now();
}, 1000);
const step = (d: number) => { if (playing) togglePlay(); want(current + d); };
$("playBtn").addEventListener("click", togglePlay);
$("prevBtn").addEventListener("click", () => step(-1));
$("nextBtn").addEventListener("click", () => step(1));

document.addEventListener("keydown", (e) => {
  const t = e.target as HTMLElement;
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "o") { e.preventDefault(); chooseVideo(); return; }
  if (!meta || dlg.open || t.matches("input[type=color], input[type=text], select, textarea")) return;
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "z") { e.preventDefault(); e.shiftKey ? redo() : undo(); return; }
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "e") { e.preventDefault(); $("exportBtn").click(); return; }
  if (e.metaKey || e.ctrlKey || e.altKey) return;
  if (keep.placingPolygon) {
    if (e.key === "Enter") { e.preventDefault(); keep.closePolygon(); return; }
    if (e.key === "Escape") { e.preventDefault(); keep.cancel(); return; }
    if (e.key === "Backspace") { e.preventDefault(); keep.backspace(); return; }
  }
  const toolKeys: Record<string, Tool> = { v: "pointer", b: "brush", x: "box", p: "polygon", l: "lasso" };
  const k = e.key.toLowerCase();
  if (toolKeys[k]) { setTool(toolKeys[k]); return; }
  if (k === "k") { setMode(true); return; }
  if (k === "r") { setMode(false); return; }
  if (k === "i") { setIn(); return; }
  if (k === "o") { setOut(); return; }
  if (e.key === "[" || e.key === "]") {
    const sz = $<HTMLInputElement>("size");
    sz.value = String(Math.max(4, Math.min(200, Number(sz.value) + (e.key === "]" ? 8 : -8))));
    keep.size = Number(sz.value);
    keep.drawOverlay();
    return;
  }
  if (t.matches("input[type=range]") && ["ArrowLeft", "ArrowRight", "Home", "End"].includes(e.key)) return;
  if (e.key === " ") { e.preventDefault(); togglePlay(); }
  else if (e.key === "ArrowLeft") { e.preventDefault(); step(e.shiftKey ? -10 : -1); }
  else if (e.key === "ArrowRight") { e.preventDefault(); step(e.shiftKey ? 10 : 1); }
  else if (e.key === "Home") { e.preventDefault(); step(-current); }
  else if (e.key === "End") { e.preventDefault(); step(frameCount - 1 - current); }
  else if (["1", "2", "3"].includes(e.key)) setView((Number(e.key) - 1) as View);
});

/* ---------- Views and preview background ---------- */
function pressGroup(attr: string, val: string) {
  document.querySelectorAll<HTMLElement>(`[data-${attr}]`).forEach((b) => b.setAttribute("aria-pressed", String(b.dataset[attr] === val)));
}
function setView(v: View) {
  viewer.view = v;
  pressGroup("view", String(v));
  viewer.draw();
  savePrefs();
}
document.querySelectorAll<HTMLElement>("[data-view]").forEach((b) => b.addEventListener("click", () => setView(Number(b.dataset.view) as View)));

function hexToRgb(h: string): [number, number, number] {
  const m = h.match(/\w\w/g) ?? ["1f", "6f", "eb"];
  return m.slice(0, 3).map((x) => parseInt(x, 16) / 255) as [number, number, number];
}
function syncBackground() {
  document.querySelectorAll<HTMLInputElement>("input[name=bg]").forEach((r) => (r.checked = Number(r.value) === viewer.mode));
  $("colorRow").hidden = viewer.mode !== 1;
  $("blurRow").hidden = viewer.mode !== 2;
  $("bgImageBtn").hidden = viewer.mode !== 3;
  $<HTMLInputElement>("bgBlur").value = String(viewer.blurPx);
  $("bgBlurOut").textContent = `${viewer.blurPx} px`;
  viewer.colour = hexToRgb($<HTMLInputElement>("bgColor").value);
}
document.querySelectorAll<HTMLInputElement>("input[name=bg]").forEach((r) =>
  r.addEventListener("change", () => { viewer.mode = Number(r.value) as BgMode; syncBackground(); viewer.draw(); savePrefs(); }));
$("bgColor").addEventListener("input", () => { syncBackground(); viewer.draw(); savePrefs(); });
$("bgBlur").addEventListener("input", (e) => { viewer.blurPx = Number((e.target as HTMLInputElement).value); syncBackground(); viewer.draw(); savePrefs(); });
$("bgImageBtn").addEventListener("click", () => $("bgFile").click());
$("bgFile").addEventListener("change", (e) => {
  const f = (e.target as HTMLInputElement).files?.[0];
  if (!f) return;
  const img = new Image();
  img.onload = () => viewer.setBackgroundImage(img);
  img.src = URL.createObjectURL(f);
});

/* ---------- Effect settings → engine ---------- */
function syncSliders() {
  for (const s of SLIDERS) {
    $<HTMLInputElement>(s.id).value = String(settings[s.id]);
    $(s.id + "Out").textContent = fmt(s, settings[s.id]);
  }
}
let pushTimer = 0;
async function pushSettings() {
  if (!meta) return;
  try {
    await invoke("set_settings", { settings });
    version++;
    want(current);
  } catch (e) { toast(errText(e)); }
}
for (const s of SLIDERS) {
  $(s.id).addEventListener("input", (e) => {
    settings = { ...settings, [s.id]: Number((e.target as HTMLInputElement).value) };
    $(s.id + "Out").textContent = fmt(s, settings[s.id]);
    $("presetStatus").textContent = "Edited";
    clearTimeout(pushTimer);
    pushTimer = window.setTimeout(pushSettings, 16);
  });
}

/* ---------- Keep areas ---------- */
function keepStatus(text?: string) {
  $("keepStatus").textContent = text ?? (keep.isEmpty() ? "No keep areas" : "Keep areas marked");
}
keep.onHint = (t) => ($("hint").textContent = t);
keep.onLive = () => {
  viewer.pending = true;
  viewer.setKeep(keep.mask);
};
let pushing = false;
let pushAgain = false;
keep.onCommit = async () => {
  viewer.pending = true;
  viewer.setKeep(keep.mask);
  keepStatus();
  if (pushing) { pushAgain = true; return; }
  pushing = true;
  try {
    do {
      pushAgain = false;
      await invoke("set_keep_mask", keep.encode());
      version++;
      pendingUntil = version;
      want(current);
    } while (pushAgain);
  } catch (e) { toast(errText(e)); } finally { pushing = false; }
};
/** Pull the engine's keep mask into the editor (after open or Load mask). */
async function pullKeepMask(undoable: boolean) {
  const buf = new Uint8Array(await invoke<ArrayBuffer>("get_keep_mask"));
  if (buf.length >= 8) {
    const dv = new DataView(buf.buffer);
    keep.load(dv.getUint32(0, true), dv.getUint32(4, true), buf.subarray(8), undoable);
  } else if (meta) keep.reset(meta.width, meta.height);
  viewer.setKeep(keep.mask);
}

function setTool(t: Tool) {
  keep.setTool(t);
  pressGroup("tool", t);
  viewer.showKeep = t !== "pointer";
  $("sizeLabel").hidden = t !== "brush";
  viewer.draw();
}
function setMode(isKeep: boolean) {
  keep.setMode(isKeep);
  pressGroup("mode", isKeep ? "keep" : "remove");
}
document.querySelectorAll<HTMLElement>("[data-tool]").forEach((b) => b.addEventListener("click", () => setTool(b.dataset.tool as Tool)));
document.querySelectorAll<HTMLElement>("[data-mode]").forEach((b) => b.addEventListener("click", () => setMode(b.dataset.mode === "keep")));
$("size").addEventListener("input", (e) => { keep.size = Number((e.target as HTMLInputElement).value); keep.drawOverlay(); });
const undo = () => { if (!keep.undo()) toast("Nothing to undo"); };
const redo = () => { if (!keep.redo()) toast("Nothing to redo"); };
$("undoBtn").addEventListener("click", undo);
$("redoBtn").addEventListener("click", redo);

$("loadMaskBtn").addEventListener("click", async () => {
  if (!meta) return;
  const path = await open({ title: "Load keep mask", filters: [{ name: "PNG image", extensions: ["png"] }] });
  if (typeof path !== "string") return;
  try {
    await invoke("load_keep_mask", { path });
    await pullKeepMask(true);
    keepStatus(`Mask: ${baseName(path)}`);
    version++;
    want(current);
  } catch (e) { toast(errText(e)); }
});
$("saveMaskBtn").addEventListener("click", async () => {
  if (!meta) return;
  if (keep.isEmpty()) { toast("There are no keep areas to save"); return; }
  const dir = meta.path.replace(/[\\/][^\\/]*$/, "");
  const path = await save({ title: "Save keep mask", defaultPath: `${dir}/keep_mask.png`, filters: [{ name: "PNG image", extensions: ["png"] }] });
  if (!path) return;
  try {
    await invoke("set_keep_mask", keep.encode());
    await invoke("save_keep_mask", { path });
    toast(`Saved ${baseName(path)}`);
  } catch (e) { toast(errText(e)); }
});
$("clearMaskBtn").addEventListener("click", () => {
  if (!meta || keep.isEmpty()) return;
  keep.clear();
  toast("Keep areas cleared. Undo brings them back.");
});

/* ---------- In / Out ---------- */
function updateRange() {
  const fps = meta?.fps || 25;
  const has = inPoint !== null || outPoint !== null;
  $("rangeLine").hidden = !has;
  if (has) {
    const a = inPoint ?? 0;
    const b = outPoint ?? frameCount - 1;
    $("rangeText").textContent = `In ${clock(a / fps)} → Out ${clock((b + 1) / fps)} · ${clock((b - a + 1) / fps)}`;
  }
  const scrub = $<HTMLInputElement>("scrub");
  if (has && frameCount > 1) {
    const a = ((inPoint ?? 0) / (frameCount - 1)) * 100;
    const b = ((outPoint ?? frameCount - 1) / (frameCount - 1)) * 100;
    scrub.style.setProperty("--range", `linear-gradient(90deg, #3a3f45 ${a}%, #10b257 ${a}%, #10b257 ${b}%, #3a3f45 ${b}%)`);
  } else scrub.style.removeProperty("--range");
}
function setIn() { inPoint = current; if (outPoint !== null && outPoint < inPoint) outPoint = null; updateRange(); }
function setOut() { outPoint = current; if (inPoint !== null && inPoint > outPoint) inPoint = null; updateRange(); }
$("inBtn").addEventListener("click", setIn);
$("outBtn").addEventListener("click", setOut);
$("clearRangeBtn").addEventListener("click", () => { inPoint = outPoint = null; updateRange(); });

/* ---------- Export ---------- */
const dlg = $<HTMLDialogElement>("exportDlg");
let exporting = false;
let exportStart = 0;
let lastOutput = "";
function exportFrames() {
  const inout = $<HTMLInputElement>("exportForm").querySelector<HTMLInputElement>("input[name=range]:checked")?.value === "inout";
  const a = inout ? inPoint ?? 0 : 0;
  const b = inout ? outPoint ?? frameCount - 1 : frameCount - 1;
  return { inout, a, b, n: b - a + 1 };
}
function updateExportInfo() {
  if (!meta) return;
  const { n } = exportFrames();
  // ProRes 4444 with alpha is roughly 1.1 bytes per pixel per frame (≈3.5 GB a minute at 1080p).
  const gb = (meta.width * meta.height * n * 1.1) / 1e9;
  $("exportInfo").textContent = `${n} frames · ${clock(n / meta.fps)} · about ${gb < 1 ? (gb * 1000).toFixed(0) + " MB" : gb.toFixed(1) + " GB"}` +
    (keep.isEmpty() ? " · no keep areas" : " · with keep areas");
}
$("exportBtn").addEventListener("click", () => {
  if (!meta) return;
  if (exporting) { toast("An export is already running"); return; }
  if (playing) togglePlay();
  if (!$<HTMLInputElement>("exportPath").value) $<HTMLInputElement>("exportPath").value = meta.defaultExport;
  const hasRange = inPoint !== null || outPoint !== null;
  const rangeInput = $("rangeOpt").querySelector("input")!;
  rangeInput.disabled = !hasRange;
  ($("exportForm").querySelector<HTMLInputElement>(`input[name=range][value=${hasRange ? "inout" : "all"}]`)!).checked = true;
  updateExportInfo();
  dlg.showModal();
});
$("exportForm").querySelectorAll("input[name=range]").forEach((r) => r.addEventListener("change", updateExportInfo));
$("exportCancelDlg").addEventListener("click", () => dlg.close());
$("exportBrowse").addEventListener("click", async () => {
  const path = await save({ title: "Export to", defaultPath: $<HTMLInputElement>("exportPath").value, filters: [{ name: "QuickTime movie", extensions: ["mov"] }] });
  if (path) $<HTMLInputElement>("exportPath").value = path;
});
$("exportForm").addEventListener("submit", async (e) => {
  e.preventDefault();
  if (!meta) return;
  let path = $<HTMLInputElement>("exportPath").value.trim();
  if (!path) return;
  if (!/\.mov$/i.test(path)) path += ".mov";
  const { inout, a, b, n } = exportFrames();
  try {
    await invoke("set_keep_mask", keep.encode());
    await invoke("start_export", { path, start: inout ? a : null, end: inout ? b : null });
  } catch (err) { toast(errText(err)); return; }
  dlg.close();
  exporting = true;
  exportStart = performance.now();
  $("job").hidden = false;
  $("jobTitle").textContent = `Exporting ${baseName(path)}`;
  $("jobStats").textContent = `0 / ${n} frames`;
  $<HTMLProgressElement>("jobBar").value = 0;
  $("jobCancel").hidden = false;
  $("jobReveal").hidden = true;
  $("jobClose").hidden = true;
});
interface ExportProgress { frames: number; total: number | null; fps: number }
listen<ExportProgress>("export-progress", ({ payload: p }) => {
  const total = p.total ?? 0;
  $<HTMLProgressElement>("jobBar").value = total ? p.frames / total : 0;
  const left = total && p.fps > 0 ? (total - p.frames) / p.fps : 0;
  $("jobStats").textContent = `${p.frames}${total ? " / " + total : ""} frames · ${p.fps.toFixed(1)} fps` + (left > 0 ? ` · ${Math.ceil(left)} s left` : "");
});
listen<{ output: string; frames: number; seconds: number }>("export-done", ({ payload: d }) => {
  exporting = false;
  lastOutput = d.output;
  $("jobTitle").textContent = `Exported ${baseName(d.output)}`;
  $("jobStats").textContent = `${d.frames} frames in ${d.seconds.toFixed(1)} s`;
  $<HTMLProgressElement>("jobBar").value = 1;
  $("jobCancel").hidden = true;
  $("jobReveal").hidden = false;
  $("jobReveal").textContent = navigator.userAgent.includes("Windows") ? "Show in Explorer" : "Show in Finder";
  $("jobClose").hidden = false;
});
listen<string>("export-error", ({ payload }) => {
  exporting = false;
  $("jobTitle").textContent = payload === "Export cancelled" ? "Export cancelled" : "Export failed";
  $("jobStats").textContent = payload === "Export cancelled" ? "The partial file was deleted." : payload;
  $("jobCancel").hidden = true;
  $("jobReveal").hidden = true;
  $("jobClose").hidden = false;
});
$("jobCancel").addEventListener("click", () => invoke("cancel_export"));
$("jobClose").addEventListener("click", () => ($("job").hidden = true));
$("jobReveal").addEventListener("click", () => { if (lastOutput) revealItemInDir(lastOutput).catch((e) => toast(errText(e))); });
void exportStart;

/* ---------- Presets (compatible with bg-removal-preset.json) ---------- */
$("loadPresetBtn").addEventListener("click", async () => {
  const path = await open({ title: "Load preset", filters: [{ name: "Preset", extensions: ["json"] }] });
  if (typeof path !== "string") return;
  try {
    settings = await invoke<Settings>("load_preset", { path });
    syncSliders();
    $("presetStatus").textContent = `Preset: ${baseName(path)}`;
    await pushSettings();
    toast("Preset loaded");
  } catch (e) { toast(errText(e)); }
});
$("savePresetBtn").addEventListener("click", async () => {
  const dir = meta?.path.replace(/[\\/][^\\/]*$/, "");
  const path = await save({ title: "Save preset", defaultPath: dir ? `${dir}/bg-removal-preset.json` : "bg-removal-preset.json", filters: [{ name: "Preset", extensions: ["json"] }] });
  if (!path) return;
  try {
    await invoke("save_preset", { path, settings });
    $("presetStatus").textContent = `Preset: ${baseName(path)}`;
    toast("Preset saved");
  } catch (e) { toast(errText(e)); }
});
$("resetBtn").addEventListener("click", async () => {
  settings = { ...DEFAULTS };
  syncSliders();
  $("presetStatus").textContent = "Default settings";
  await pushSettings();
  toast("Settings reset to defaults");
});

/* ---------- Opening videos ---------- */
const VIDEO_EXT = ["mp4", "mov", "m4v", "mkv", "avi", "webm", "mts"];
async function chooseVideo() {
  const path = await open({ title: "Open video", filters: [{ name: "Video", extensions: VIDEO_EXT }] });
  if (typeof path === "string") await openVideo(path);
}
async function openVideo(path: string) {
  if (!VIDEO_EXT.includes(path.split(".").pop()?.toLowerCase() ?? "")) {
    toast("That file does not look like a video");
    return;
  }
  if (playing) togglePlay();
  const status = $("startStatus");
  status.classList.remove("error");
  status.textContent = `Opening ${baseName(path)}…`;
  $("badge").textContent = "Opening…";
  try {
    const m = await invoke<VideoMeta>("open_video", { path });
    meta = m;
    settings = m.settings;
    syncSliders();
    $("presetStatus").textContent = m.presetPath ? `Preset: ${baseName(m.presetPath)}` : "Default settings";
    $("fileName").textContent = `${m.name} · ${m.width}×${m.height} · ${m.fps.toFixed(2).replace(/\.00$/, "")} fps${m.hasAudio ? "" : " · no audio"}`;
    $("start").hidden = true;
    $("editor").hidden = false;
    $("screen").style.aspectRatio = `${m.width} / ${m.height}`;
    viewer.setSize(m.previewWidth, m.previewHeight);
    setFrameCount(m.frameCount);
    keep.reset(m.width, m.height);
    await pullKeepMask(false);
    keepStatus(m.keepMaskPath ? `Mask: ${baseName(m.keepMaskPath)}` : undefined);
    inPoint = outPoint = null;
    updateRange();
    $("exportBtn").hidden = false;
    $<HTMLInputElement>("exportPath").value = m.defaultExport;
    current = 0;
    shownKey = "";
    version++;
    status.textContent = "";
    want(0);
    const found = [m.presetPath && "preset", m.keepMaskPath && "keep mask"].filter(Boolean);
    if (found.length) toast(`Loaded the ${found.join(" and ")} found next to the video`);
  } catch (e) {
    $("badge").textContent = "";
    if (!meta) {
      status.classList.add("error");
      status.textContent = errText(e);
    } else toast(errText(e));
  }
}
$("openBtn").addEventListener("click", chooseVideo);
$("openBtn2").addEventListener("click", chooseVideo);

// Native drag and drop gives real file paths (the HTML drop event does not).
getCurrentWebview().onDragDropEvent((event) => {
  const target = meta ? $("screen") : $("drop");
  if (event.payload.type === "enter" || event.payload.type === "over") target.classList.add("drag");
  else if (event.payload.type === "leave") target.classList.remove("drag");
  else if (event.payload.type === "drop") {
    target.classList.remove("drag");
    const p = event.payload.paths[0];
    if (p) openVideo(p);
  }
});

syncSliders();
syncBackground();
pressGroup("view", String(viewer.view));
setTool("pointer");
setMode(true);
