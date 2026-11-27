// Keep-area editor: paints a mask at the video's full resolution (white = keep) with Brush,
// Box, Polygon and Lasso tools, in Keep or Remove mode, with undo/redo.
// The mask is sent to the engine when an edit finishes; while editing, the viewer shows it
// directly so painting feels instant.

export type Tool = "pointer" | "brush" | "box" | "polygon" | "lasso";
interface Pt { x: number; y: number }

const UNDO_LIMIT = 15;

export class KeepEditor {
  /** The mask, at video resolution. */
  readonly mask = document.createElement("canvas");
  private mctx = this.mask.getContext("2d", { willReadFrequently: true })!;
  private octx: CanvasRenderingContext2D;
  private undoStack: ImageData[] = [];
  private redoStack: ImageData[] = [];

  tool: Tool = "pointer";
  keep = true;            // Keep (white) or Remove (black)
  size = 40;              // brush diameter in screen pixels

  private drawing = false;
  private last: Pt | null = null;
  private start: Pt | null = null;
  private hover: Pt | null = null;
  private points: Pt[] = [];   // polygon vertices or lasso path

  /** Called continuously while painting (mask changed, not yet final). */
  onLive: () => void = () => {};
  /** Called when an edit is finished (send the mask to the engine). */
  onCommit: () => void = () => {};
  /** Called when the hint text should change. */
  onHint: (text: string) => void = () => {};

  constructor(private overlay: HTMLCanvasElement) {
    this.octx = overlay.getContext("2d")!;
    overlay.addEventListener("pointerdown", (e) => this.down(e));
    overlay.addEventListener("pointermove", (e) => this.move(e));
    overlay.addEventListener("pointerup", () => this.up());
    overlay.addEventListener("pointercancel", () => this.up());
    overlay.addEventListener("pointerleave", () => { if (!this.drawing) { this.hover = null; this.drawOverlay(); } });
    overlay.addEventListener("dblclick", () => { if (this.tool === "polygon") this.closePolygon(); });
  }

  /** Start a new, empty mask for a video of this size. */
  reset(w: number, h: number) {
    this.mask.width = w;
    this.mask.height = h;
    this.overlay.width = w;
    this.overlay.height = h;
    this.mctx.fillStyle = "#000";
    this.mctx.fillRect(0, 0, w, h);
    this.undoStack = [];
    this.redoStack = [];
    this.points = [];
    this.drawOverlay();
  }

  /** Replace the mask with gray bytes (w×h) from the engine. */
  load(w: number, h: number, gray: Uint8Array, undoable = true) {
    if (undoable) this.pushUndo();
    if (w !== this.mask.width || h !== this.mask.height) this.reset(w, h);
    const img = this.mctx.createImageData(w, h);
    for (let i = 0, j = 0; i < gray.length; i++, j += 4) {
      img.data[j] = img.data[j + 1] = img.data[j + 2] = gray[i];
      img.data[j + 3] = 255;
    }
    this.mctx.putImageData(img, 0, 0);
  }

  /** Mask as the engine's raw layout: u32 width, u32 height (LE), gray bytes. Width 0 = empty. */
  encode(): Uint8Array {
    const { width: w, height: h } = this.mask;
    const data = this.mctx.getImageData(0, 0, w, h).data;
    const out = new Uint8Array(8 + w * h);
    let any = false;
    for (let i = 0, j = 0; i < w * h; i++, j += 4) {
      const v = data[j];
      out[8 + i] = v;
      if (v) any = true;
    }
    if (!any) return new Uint8Array(8);       // width 0, height 0: no keep mask
    const dv = new DataView(out.buffer);
    dv.setUint32(0, w, true);
    dv.setUint32(4, h, true);
    return out;
  }

  isEmpty(): boolean {
    return this.encode().length === 8;
  }

  setTool(t: Tool) {
    this.tool = t;
    this.points = [];
    this.drawing = false;
    this.overlay.style.cursor = t === "pointer" ? "default" : "crosshair";
    this.overlay.style.pointerEvents = t === "pointer" ? "none" : "auto";
    this.hint();
    this.drawOverlay();
  }

  setMode(keep: boolean) {
    this.keep = keep;
    this.hint();
    this.drawOverlay();
  }

  clear() {
    this.pushUndo();
    this.mctx.fillStyle = "#000";
    this.mctx.fillRect(0, 0, this.mask.width, this.mask.height);
    this.onCommit();
  }

  undo(): boolean {
    const d = this.undoStack.pop();
    if (!d) return false;
    this.redoStack.push(this.snapshot());
    this.mctx.putImageData(d, 0, 0);
    this.onCommit();
    return true;
  }

  redo(): boolean {
    const d = this.redoStack.pop();
    if (!d) return false;
    this.undoStack.push(this.snapshot());
    this.mctx.putImageData(d, 0, 0);
    this.onCommit();
    return true;
  }

  /** Polygon: cancel the points placed so far. */
  cancel() {
    this.points = [];
    this.drawing = false;
    this.hint();
    this.drawOverlay();
  }

  /** Polygon: remove the last point. */
  backspace() {
    if (this.points.length) { this.points.pop(); this.hint(); this.drawOverlay(); }
  }

  get placingPolygon() {
    return this.tool === "polygon" && this.points.length > 0;
  }

  closePolygon() {
    const pts = this.points.filter((p, i) => !i || Math.hypot(p.x - this.points[i - 1].x, p.y - this.points[i - 1].y) > 2);
    this.points = [];
    if (pts.length > 2) {
      this.pushUndo();
      this.fillPath(pts);
      this.onCommit();
    }
    this.hint();
    this.drawOverlay();
  }

  /* ---------- internals ---------- */
  private snapshot() {
    return this.mctx.getImageData(0, 0, this.mask.width, this.mask.height);
  }

  private pushUndo() {
    if (!this.mask.width) return;
    this.undoStack.push(this.snapshot());
    if (this.undoStack.length > UNDO_LIMIT) this.undoStack.shift();
    this.redoStack = [];
  }

  private ink() {
    return this.keep ? "#fff" : "#000";
  }

  /** Screen pixels → mask pixels. */
  private scale() {
    return this.overlay.width / Math.max(1, this.overlay.getBoundingClientRect().width);
  }

  private pt(e: PointerEvent): Pt {
    const r = this.overlay.getBoundingClientRect();
    return { x: ((e.clientX - r.left) / r.width) * this.overlay.width, y: ((e.clientY - r.top) / r.height) * this.overlay.height };
  }

  private fillPath(pts: Pt[]) {
    const c = this.mctx;
    c.fillStyle = this.ink();
    c.beginPath();
    pts.forEach((p, i) => (i ? c.lineTo(p.x, p.y) : c.moveTo(p.x, p.y)));
    c.closePath();
    c.fill();
  }

  private stroke(a: Pt, b: Pt) {
    const c = this.mctx;
    c.strokeStyle = c.fillStyle = this.ink();
    c.lineWidth = this.size * this.scale();
    c.lineCap = c.lineJoin = "round";
    c.beginPath();
    c.moveTo(a.x, a.y);
    c.lineTo(b.x + 0.01, b.y);
    c.stroke();
  }

  private down(e: PointerEvent) {
    if (this.tool === "pointer" || !this.mask.width || e.button !== 0) return;
    this.overlay.setPointerCapture(e.pointerId);
    const p = this.pt(e);
    this.hover = p;
    if (this.tool === "brush") {
      this.pushUndo();
      this.drawing = true;
      this.last = p;
      this.stroke(p, p);
      this.onLive();
    } else if (this.tool === "box") {
      this.drawing = true;
      this.start = p;
    } else if (this.tool === "lasso") {
      this.drawing = true;
      this.points = [p];
    } else if (this.tool === "polygon") {
      const first = this.points[0];
      if (this.points.length > 2 && Math.hypot(p.x - first.x, p.y - first.y) < 12 * this.scale()) this.closePolygon();
      else { this.points.push(p); this.hint(); }
    }
    this.drawOverlay();
  }

  private move(e: PointerEvent) {
    if (this.tool === "pointer") return;
    const p = this.pt(e);
    this.hover = p;
    if (this.drawing && this.tool === "brush" && this.last) {
      this.stroke(this.last, p);
      this.last = p;
      this.onLive();
    } else if (this.drawing && this.tool === "lasso") {
      const q = this.points[this.points.length - 1];
      if (!q || Math.hypot(p.x - q.x, p.y - q.y) > 2 * this.scale()) this.points.push(p);
    }
    this.drawOverlay();
  }

  private up() {
    if (!this.drawing) return;
    this.drawing = false;
    if (this.tool === "brush") {
      this.onCommit();
    } else if (this.tool === "box" && this.start && this.hover) {
      const { start: a, hover: b } = this;
      if (Math.abs(b.x - a.x) > 1 && Math.abs(b.y - a.y) > 1) {
        this.pushUndo();
        this.mctx.fillStyle = this.ink();
        this.mctx.fillRect(Math.min(a.x, b.x), Math.min(a.y, b.y), Math.abs(b.x - a.x), Math.abs(b.y - a.y));
        this.onCommit();
      }
    } else if (this.tool === "lasso") {
      if (this.points.length > 2) {
        this.pushUndo();
        this.fillPath(this.points);
        this.onCommit();
      }
      this.points = [];
    }
    this.start = null;
    this.drawOverlay();
  }

  private hint() {
    const verb = this.keep ? "keep" : "remove";
    const text: Record<Tool, string> = {
      pointer: "",
      brush: `Paint over objects to ${verb} · [ ] change the size`,
      box: `Drag a box to ${verb}`,
      polygon: this.points.length > 2 ? "Click the first point, double-click or press Enter to close · Esc cancels" : `Click around the outline, point by point, to ${verb}`,
      lasso: `Draw around an object to ${verb} it`,
    };
    this.onHint(text[this.tool]);
  }

  drawOverlay() {
    const o = this.octx;
    o.clearRect(0, 0, this.overlay.width, this.overlay.height);
    if (this.tool === "pointer") return;
    const s = this.scale();
    const col = this.keep ? "#3fd37e" : "#ff5c95";
    o.lineWidth = 2 * s;
    o.strokeStyle = col;
    o.fillStyle = col;
    const h = this.hover;
    if (this.tool === "brush" && h) {
      o.beginPath();
      o.arc(h.x, h.y, (this.size * s) / 2, 0, Math.PI * 2);
      o.stroke();
    }
    if (this.tool === "box" && this.start && h) {
      o.setLineDash([8 * s, 6 * s]);
      o.strokeRect(this.start.x, this.start.y, h.x - this.start.x, h.y - this.start.y);
      o.setLineDash([]);
    }
    if ((this.tool === "polygon" || this.tool === "lasso") && this.points.length) {
      o.beginPath();
      this.points.forEach((p, i) => (i ? o.lineTo(p.x, p.y) : o.moveTo(p.x, p.y)));
      if (this.tool === "polygon" && h) o.lineTo(h.x, h.y);
      if (this.tool === "lasso") o.closePath();
      o.stroke();
      if (this.tool === "polygon") {
        this.points.forEach((p, i) => { o.beginPath(); o.arc(p.x, p.y, (i ? 4 : 7) * s, 0, Math.PI * 2); o.fill(); });
      }
    }
  }
}
