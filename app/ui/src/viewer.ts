// WebGL2 compositor. The engine already computed the final alpha (same code as the export), so
// the shader only shows it: Result over a background, the Matte itself, or an Overlay.

const VS = `#version 300 es
out vec2 uv;
void main() {
  vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
  uv = p;
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}`;

const FS = `#version 300 es
precision highp float;
in vec2 uv;
out vec4 o;
uniform sampler2D F;   // rgb = video, a = alpha
uniform sampler2D B;   // background image
uniform sampler2D K;   // keep mask being painted (r: 1 = keep)
uniform vec2 tx;       // texel size
uniform vec2 bs;       // background image cover scale
uniform vec3 col;
uniform float view, mode, blur, showK, pending;
vec2 vog(int i, int n) { float r = sqrt((float(i) + .5) / float(n)); float t = float(i) * 2.39996; return r * vec2(cos(t), sin(t)); }
void main() {
  vec4 s = texture(F, uv);
  vec3 f = s.rgb; float a = s.a;
  float k = texture(K, uv).r;
  // While a new keep mask is on its way to the engine, show it unblurred so painting feels instant.
  if (pending > .5) a = max(a, k);
  if (view > 1.5) {            // Overlay: removed areas tinted magenta
    o = vec4(mix(mix(f, vec3(.89, .24, .48), .55) * .8, f, a), 1.0);
  } else if (view > .5) {      // Matte
    o = vec4(vec3(a), 1.0);
  } else if (mode < .5) {      // Result over transparency (CSS checkerboard shows through)
    o = vec4(f, a);
  } else {
    vec3 b;
    if (mode < 1.5) b = col;
    else if (mode < 2.5) { vec3 acc = f; for (int i = 0; i < 32; i++) acc += texture(F, uv + vog(i, 32) * blur * tx).rgb; b = acc / 33.0; }
    else b = texture(B, (uv - .5) * bs + .5).rgb;
    o = vec4(mix(b, f, a), 1.0);
  }
  if (showK > .5) { o.rgb = mix(o.rgb, vec3(.06, .7, .34), k * .45); o.a = max(o.a, k * .45); }
}`;

export type View = 0 | 1 | 2;
export type BgMode = 0 | 1 | 2 | 3;

export class Viewer {
  private gl: WebGL2RenderingContext;
  private prog: WebGLProgram;
  private frameTex: WebGLTexture;
  private bgTex: WebGLTexture;
  private keepTex: WebGLTexture;
  private loc = new Map<string, WebGLUniformLocation | null>();
  private w = 0;
  private h = 0;
  private bgAspect = 1;
  private hasFrame = false;

  view: View = 0;
  mode: BgMode = 0;
  colour: [number, number, number] = [0.12, 0.43, 0.92];
  blurPx = 18;
  /** Tint keep areas green (while a keep tool is active). */
  showKeep = false;
  /** Show the painted mask directly until the engine's updated frame arrives. */
  pending = false;

  constructor(private canvas: HTMLCanvasElement) {
    const gl = canvas.getContext("webgl2", { premultipliedAlpha: false, alpha: true, preserveDrawingBuffer: true });
    if (!gl) throw new Error("WebGL2 is not available");
    this.gl = gl;
    this.prog = this.program();
    this.frameTex = this.texture();
    this.bgTex = this.texture();
    this.keepTex = this.texture();
    gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, true);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
  }

  private program(): WebGLProgram {
    const gl = this.gl;
    const p = gl.createProgram()!;
    for (const [type, src] of [[gl.VERTEX_SHADER, VS], [gl.FRAGMENT_SHADER, FS]] as const) {
      const sh = gl.createShader(type)!;
      gl.shaderSource(sh, src);
      gl.compileShader(sh);
      if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(sh) ?? "shader");
      gl.attachShader(p, sh);
    }
    gl.linkProgram(p);
    if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(p) ?? "link");
    return p;
  }

  private texture(): WebGLTexture {
    const gl = this.gl;
    const t = gl.createTexture()!;
    gl.bindTexture(gl.TEXTURE_2D, t);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array([0, 0, 0, 0]));
    return t;
  }

  private u(name: string) {
    if (!this.loc.has(name)) this.loc.set(name, this.gl.getUniformLocation(this.prog, name));
    return this.loc.get(name)!;
  }

  /** Size the canvas to the preview resolution. */
  setSize(w: number, h: number) {
    this.w = w;
    this.h = h;
    this.canvas.width = w;
    this.canvas.height = h;
    this.hasFrame = false;
  }

  /** Upload an RGBA frame (rows top to bottom) and draw it. */
  setFrame(rgba: Uint8Array) {
    const gl = this.gl;
    gl.bindTexture(gl.TEXTURE_2D, this.frameTex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, this.w, this.h, 0, gl.RGBA, gl.UNSIGNED_BYTE, rgba);
    this.hasFrame = true;
    this.draw();
  }

  /** Upload the keep-mask canvas (any size; it is stretched over the frame). */
  setKeep(canvas: HTMLCanvasElement) {
    const gl = this.gl;
    gl.bindTexture(gl.TEXTURE_2D, this.keepTex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, canvas);
    this.draw();
  }

  /** The current picture as a PNG (what the viewer shows). */
  snapshot(): Promise<Blob | null> {
    this.draw();
    return new Promise((r) => this.canvas.toBlob(r, "image/png"));
  }

  setBackgroundImage(img: HTMLImageElement) {
    const gl = this.gl;
    gl.bindTexture(gl.TEXTURE_2D, this.bgTex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, img);
    this.bgAspect = img.naturalWidth / Math.max(1, img.naturalHeight);
    this.draw();
  }

  draw() {
    if (!this.hasFrame) return;
    const gl = this.gl;
    gl.viewport(0, 0, this.w, this.h);
    gl.useProgram(this.prog);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, this.frameTex);
    gl.uniform1i(this.u("F"), 0);
    gl.activeTexture(gl.TEXTURE1);
    gl.bindTexture(gl.TEXTURE_2D, this.bgTex);
    gl.uniform1i(this.u("B"), 1);
    gl.activeTexture(gl.TEXTURE2);
    gl.bindTexture(gl.TEXTURE_2D, this.keepTex);
    gl.uniform1i(this.u("K"), 2);
    gl.uniform1f(this.u("showK"), this.showKeep ? 1 : 0);
    gl.uniform1f(this.u("pending"), this.pending ? 1 : 0);
    gl.uniform2f(this.u("tx"), 1 / this.w, 1 / this.h);
    const ca = this.w / this.h;
    const bs = this.bgAspect > ca ? [ca / this.bgAspect, 1] : [1, this.bgAspect / ca];
    gl.uniform2f(this.u("bs"), bs[0], bs[1]);
    gl.uniform3f(this.u("col"), ...this.colour);
    gl.uniform1f(this.u("view"), this.view);
    gl.uniform1f(this.u("mode"), this.mode);
    gl.uniform1f(this.u("blur"), this.blurPx);
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }
}
