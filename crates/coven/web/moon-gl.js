// A 3D moon, drawn by a small WebGL shader. No library, no image files.
//
// The moon is a sphere (a ray hits a ball in the fragment shader). Its
// surface is made of noise: broad dark seas, bright highlands, and craters
// from a 3D cellular pattern. Light comes from a direction that swings around
// the moon as the phase changes, so the shadow you see is real lighting, not a
// mask. Drag to turn the moon; the lit side stays put.
//
// Dev notes:
// - `phase` is how far through the cycle we are, 0..1 (0 new, 0.5 full).
//   The light direction for it is (sin a, 0, -cos a) with a = 2π·phase, seen
//   from the front. See `moon-icon.js` for the flat 2D version of the same idea.
// - It only draws when something changed (a new phase, a drag, a resize), so
//   an idle page costs nothing.
// - If WebGL is unavailable it falls back to a flat drawing.

import { litPath } from "./moon-icon.js";

const VERT = `
attribute vec2 p;
varying vec2 uv;
void main() { uv = p; gl_Position = vec4(p, 0.0, 1.0); }
`;

const FRAG = `
precision highp float;
varying vec2 uv;
uniform vec2 res;
uniform float angle;   // phase angle: 0 new .. PI full .. 2PI new
uniform vec2 turn;     // yaw, pitch of the surface

float hash(vec3 p) {
  p = fract(p * 0.3183099 + 0.1); p *= 17.0;
  return fract(p.x * p.y * p.z * (p.x + p.y + p.z));
}
float noise(vec3 x) {
  vec3 i = floor(x), f = fract(x); f = f * f * (3.0 - 2.0 * f);
  return mix(mix(mix(hash(i), hash(i + vec3(1,0,0)), f.x), mix(hash(i + vec3(0,1,0)), hash(i + vec3(1,1,0)), f.x), f.y),
             mix(mix(hash(i + vec3(0,0,1)), hash(i + vec3(1,0,1)), f.x), mix(hash(i + vec3(0,1,1)), hash(i + vec3(1,1,1)), f.x), f.y), f.z);
}
float fbm(vec3 p) {
  float a = 0.5, s = 0.0;
  for (int i = 0; i < 5; i++) { s += a * noise(p); p = p * 2.03 + 1.7; a *= 0.5; }
  return s;
}
// Craters: one bowl and rim per cell of a 3D grid, at two sizes.
float craters(vec3 p) {
  float h = 0.0;
  for (int k = 0; k < 2; k++) {
    float scale = k == 0 ? 7.0 : 17.0;
    vec3 q = p * scale, i = floor(q), f = fract(q);
    for (int a = -1; a <= 1; a++) for (int b = -1; b <= 1; b++) for (int c = -1; c <= 1; c++) {
      vec3 g = vec3(float(a), float(b), float(c));
      float seed = hash(i + g);
      if (seed < 0.55) continue;
      vec3 centre = g + vec3(hash(i + g + 7.1), hash(i + g + 13.3), hash(i + g + 29.9)) * 0.7 + 0.15;
      float d = length(centre - f);
      float r = 0.16 + 0.2 * hash(i + g + 3.7);
      h -= smoothstep(r, 0.0, d) * 0.55 * (k == 0 ? 1.0 : 0.6);
      h += exp(-pow((d - r) / (r * 0.3), 2.0)) * 0.4 * (k == 0 ? 1.0 : 0.6);
    }
  }
  return h;
}
float height(vec3 p) { return fbm(p * 3.0) * 0.5 + craters(p) * 0.35; }

mat3 rotY(float t) { float c = cos(t), s = sin(t); return mat3(c,0,-s, 0,1,0, s,0,c); }
mat3 rotX(float t) { float c = cos(t), s = sin(t); return mat3(1,0,0, 0,c,s, 0,-s,c); }

void main() {
  vec2 q = uv * 1.0 / 0.74;                  // the moon fills 74% of the frame
  float r2 = dot(q, q);
  float illum = (1.0 - cos(angle)) * 0.5;
  vec3 sky = vec3(0.045, 0.035, 0.085);

  // stars: a few bright points, fixed to the sky
  vec2 cell = floor(gl_FragCoord.xy / 3.0);
  float star = step(0.9962, hash(vec3(cell, 1.0)));
  vec3 colour = sky + star * (0.5 + 0.5 * hash(vec3(cell, 2.0))) * vec3(0.85, 0.9, 1.0);
  // a soft glow around the moon, stronger when it is fuller
  float edge = sqrt(r2);
  colour += vec3(0.55, 0.62, 0.95) * exp(-max(edge - 1.0, 0.0) * 5.0) * (0.05 + 0.22 * illum) * step(0.0, edge - 0.9);

  if (r2 < 1.0) {
    vec3 n = vec3(q, sqrt(1.0 - r2));          // facing us
    mat3 spin = rotX(turn.y) * rotY(turn.x);   // surface -> view
    vec3 p = rotY(-turn.x) * rotX(-turn.y) * n;   // where we are on the surface
    float e = 0.02;
    float h0 = height(p);
    vec3 grad = vec3(height(p + vec3(e, 0, 0)) - h0, height(p + vec3(0, e, 0)) - h0, height(p + vec3(0, 0, e)) - h0) / e;
    grad = clamp(grad, -5.0, 5.0);
    vec3 bumpy = normalize(n - 0.03 * (spin * (grad - dot(grad, p) * p)));
    vec3 light = normalize(vec3(sin(angle), 0.0, -cos(angle)));
    // The real moon stays bright right up to the terminator (no cosine fade), so
    // mostly use a crisp edge and keep a little cosine for the relief.
    float d = dot(bumpy, light);
    float lit = 0.35 * max(d, 0.0) + 0.65 * smoothstep(0.0, 0.16, d);

    float seas = smoothstep(0.42, 0.62, fbm(p * 1.7 + 4.2));
    vec3 rock = mix(vec3(0.74, 0.72, 0.68), vec3(0.31, 0.30, 0.35), seas);   // bright highlands, dark seas
    rock *= 0.82 + 0.5 * clamp(h0 * 0.8 + 0.2, 0.0, 1.0);
    // faint earthshine so the dark side is not a hole
    vec3 shade = rock * lit * 1.25 + vec3(0.012, 0.018, 0.04) * (0.4 + 0.6 * (1.0 - illum));
    colour = mix(shade, colour, smoothstep(0.985, 1.0, edge));
  }
  gl_FragColor = vec4(colour, 1.0);
}
`;

export function createMoon(canvas) {
  const gl = canvas.getContext("webgl", { antialias: true, alpha: false });
  const view = { phase: 0.0, target: 0.0, yaw: -0.3, pitch: 0.15 };
  let wanted = true;
  let program, uniforms;

  const api = {
    /** Set the phase (0..1). It glides there by the shortest way round. */
    setPhase(fraction) {
      view.target = fraction + Math.round(view.phase - fraction);
      wanted = true;
    },
    draw: () => {},
  };

  if (!gl) return flat(canvas, api, view);

  const compile = (type, source) => {
    const shader = gl.createShader(type);
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(shader));
    return shader;
  };
  try {
    program = gl.createProgram();
    gl.attachShader(program, compile(gl.VERTEX_SHADER, VERT));
    gl.attachShader(program, compile(gl.FRAGMENT_SHADER, FRAG));
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program));
  } catch (error) {
    console.warn("Moon shader failed, drawing a flat moon:", error);
    return flat(canvas, api, view);
  }
  gl.useProgram(program);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
  const position = gl.getAttribLocation(program, "p");
  gl.enableVertexAttribArray(position);
  gl.vertexAttribPointer(position, 2, gl.FLOAT, false, 0, 0);
  uniforms = {
    res: gl.getUniformLocation(program, "res"),
    angle: gl.getUniformLocation(program, "angle"),
    turn: gl.getUniformLocation(program, "turn"),
  };

  function resize() {
    const ratio = Math.min(window.devicePixelRatio || 1, 2);
    const size = Math.max(64, Math.round(canvas.clientWidth * ratio));
    if (canvas.width !== size) { canvas.width = size; canvas.height = size; wanted = true; }
  }

  function frame() {
    resize();
    // glide towards the target phase
    const gap = view.target - view.phase;
    if (Math.abs(gap) > 0.0004) { view.phase += gap * 0.18; wanted = true; } else view.phase = view.target;
    if (wanted) {
      wanted = false;
      gl.viewport(0, 0, canvas.width, canvas.height);
      gl.uniform2f(uniforms.res, canvas.width, canvas.height);
      gl.uniform1f(uniforms.angle, view.phase * 2 * Math.PI);
      gl.uniform2f(uniforms.turn, view.yaw, view.pitch);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    }
    requestAnimationFrame(frame);
  }
  requestAnimationFrame(frame);
  drag(canvas, view, () => { wanted = true; });
  return api;
}

/** Drag to turn the moon. Arrow keys work too. */
function drag(canvas, view, changed) {
  let last = null;
  canvas.addEventListener("pointerdown", (e) => { last = e; canvas.setPointerCapture(e.pointerId); });
  canvas.addEventListener("pointerup", () => { last = null; });
  canvas.addEventListener("pointermove", (e) => {
    if (!last) return;
    view.yaw += (e.clientX - last.clientX) * 0.01;
    view.pitch = Math.max(-1.2, Math.min(1.2, view.pitch + (e.clientY - last.clientY) * 0.01));
    last = e;
    changed();
  });
  canvas.tabIndex = 0;
  canvas.addEventListener("keydown", (e) => {
    const step = 0.15;
    if (e.key === "ArrowLeft") view.yaw -= step;
    else if (e.key === "ArrowRight") view.yaw += step;
    else if (e.key === "ArrowUp") view.pitch = Math.max(-1.2, view.pitch - step);
    else if (e.key === "ArrowDown") view.pitch = Math.min(1.2, view.pitch + step);
    else return;
    e.preventDefault();
    changed();
  });
}

/** No WebGL: a flat moon, same phase. */
function flat(canvas, api, view) {
  const ctx = canvas.getContext("2d");
  const paint = () => {
    const size = Math.max(64, canvas.clientWidth);
    canvas.width = size; canvas.height = size;
    ctx.fillStyle = "#0d0a16"; ctx.fillRect(0, 0, size, size);
    const c = size / 2, r = size * 0.37;
    ctx.fillStyle = "#2a2342"; ctx.beginPath(); ctx.arc(c, c, r, 0, 2 * Math.PI); ctx.fill();
    ctx.fillStyle = "#e4e2f0"; ctx.fill(new Path2D(litPath(((view.target % 1) + 1) % 1, c, c, r)));
  };
  api.setPhase = (fraction) => { view.target = fraction; paint(); };
  window.addEventListener("resize", paint);
  paint();
  return api;
}
