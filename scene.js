// The live sea and sky behind the whole page: sunset at the top, night while you read, sunrise at the end.
// One fragment shader. app.js feeds it through window.scene.
(() => {
const FRAG = `
precision highp float;
uniform vec2 R;       // resolution
uniform float T;      // seconds
uniform float H;      // horizon height, 0..1 from the bottom
uniform vec3 D;       // weights: dusk, night, dawn
uniform float S;      // sun height relative to the horizon
uniform vec3 SP;      // colour of the current Space (aurora)
uniform vec3 TI;      // colour of the site on screen (light on the water)
uniform vec4 W;       // window: left, right, bottom, strength
uniform vec3 P[8];    // cursor ripples: x, y, age

float hash(vec2 p){ p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }
float noise(vec2 p){
  vec2 i = floor(p), f = fract(p); f = f * f * (3. - 2. * f);
  return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), f.x), f.y);
}
float fbm(vec2 p){ float a = .5, s = 0.; for (int i = 0; i < 4; i++) { s += a * noise(p); p = p * 2.03 + 17.1; a *= .5; } return s; }
vec3 ramp(float y, vec3 a, vec3 b, vec3 c, vec3 d){
  vec3 k = mix(a, b, smoothstep(0., .15, y));
  k = mix(k, c, smoothstep(.08, .34, y));
  return mix(k, d, smoothstep(.26, .72, y));
}

vec3 sky(vec2 q, float r){
  float y = q.y, side = exp(-q.x * q.x * 1.1);
  vec3 dusk = ramp(y * mix(1.7, 1., side), vec3(1., .5, .27), vec3(.80, .22, .43), vec3(.25, .10, .42), vec3(.035, .045, .17));
  vec3 dawn = ramp(y * mix(1.5, 1., side), vec3(1., .68, .38), vec3(.93, .33, .42), vec3(.42, .16, .50), vec3(.10, .07, .30));
  vec3 night = ramp(y, vec3(.075, .13, .30), vec3(.045, .075, .21), vec3(.028, .045, .14), vec3(.015, .022, .075));
  vec3 c = dusk * D.x + night * D.y + dawn * D.z;
  float warm = D.x + D.z;

  // Hot air near the horizon bends the sun into slipping layers, as in a real mirage.
  float low = exp(-y * 11.);
  float rows = noise(vec2(y * 75. - T * .35, T * .22)) - .5;
  float dx = rows * .062 * low + sin(y * 260. - T * 2.2) * .0035 * low;
  float dy = (noise(vec2(q.x * 7., T * .5)) - .5) * .018 * low;
  float d = length(vec2(q.x + dx, y + dy - S));
  float disc = smoothstep(r + .0022, r - .0022, d);
  float up = clamp((y - S) / r * .5 + .5, 0., 1.);
  vec3 body = mix(vec3(1., .33, .27), vec3(1., .80, .44), smoothstep(.05, .75, up));
  body = mix(body, vec3(1., .96, .78), smoothstep(.6, 1., up));
  float vis = smoothstep(-r * 1.3, -r * .2, S);
  c += vec3(1., .42, .2) * (exp(-max(d - r, 0.) * 6.5) * .30 + exp(-max(d - r, 0.) * 22.) * .22) * vis * warm;

  // Long thin clouds, lit from below.
  float f = fbm(vec2(q.x * 1.5 + T * .012, y * 11. + sin(q.x * 1.3) * .35 - T * .006));
  float cl = smoothstep(.47, .78, f) * smoothstep(.015, .10, y) * smoothstep(.62, .16, y);
  c = mix(c, mix(vec3(1., .47, .36), vec3(.42, .17, .46), smoothstep(.05, .4, y)), cl * .55 * warm);
  c = mix(c, body, disc * warm * (1. - cl * .5));

  // Stars.
  vec2 g = q * 95.; vec2 id = floor(g); float h = hash(id);
  if (h > .93) {
    vec2 o = fract(g) - .5 - (vec2(hash(id + 3.), hash(id + 7.)) - .5) * .6;
    float tw = .55 + .45 * sin(T * (1. + h * 3.) + h * 90.);
    c += vec3(.85, .9, 1.) * exp(-dot(o, o) * 130.) * tw * (D.y + D.x * .55 * smoothstep(.3, .6, y)) * smoothstep(.03, .3, y);
  }

  // Aurora curtains in the colour of the Space.
  if (D.y > .01) {
    for (int i = 0; i < 3; i++) {
      float k = float(i);
      float bx = q.x * (.9 + k * .35) + k * 4.7;
      float base = .27 + k * .12 + (fbm(vec2(bx + T * .04, T * .06 + k)) - .47) * .42;
      float up2 = y - base;
      float ray = .35 + .65 * noise(vec2(bx * 16. + fbm(vec2(bx * 3., T * .12)) * 5., T * .25 + k));
      // Soft on both sides and broken into patches, so it reads as light and never as a skyline.
      float cur = smoothstep(-.13, .05, up2) * exp(-max(up2, 0.) * 6.5) * ray;
      cur *= smoothstep(.28, .72, noise(vec2(bx * 1.15 - T * .05, k * 9. + T * .03)));
      vec3 tone = mix(SP, SP.brg, smoothstep(-.02, .26, up2) * .8);
      c += tone * cur * (.72 - k * .12) * D.y;
    }
  }
  return c;
}

void main(){
  vec2 uv = gl_FragCoord.xy / R.y;
  vec2 p = vec2(uv.x - .5 * R.x / R.y, uv.y - H);
  float r = min(.152, .26 * R.x / R.y);
  vec2 q = p; float sea = 0., glint = 0., w1 = 0.;

  if (p.y < 0.) {
    sea = 1.;
    float y = -p.y, z = 1. / (y + .045);
    float fade = smoothstep(0., .05, y);
    w1 = fbm(vec2(p.x * z * 1.1, z * 1.6 + T * .42)) - .47;
    float w2 = noise(vec2(p.x * z * 3.4 + T * .3, z * 5.2 + T * 1.05)) - .5;
    float ring = 0.;
    for (int i = 0; i < 8; i++) {
      if (P[i].z < 0. || P[i].z > 3.2) continue;
      float e = length((p - P[i].xy) * vec2(1., 2.6));
      ring += sin(e * 95. - P[i].z * 11.) * exp(-abs(e - P[i].z * .13) * 26.) * exp(-P[i].z * 1.5);
    }
    float amp = .012 + y * .30;
    q.x = p.x + (w1 * .8 + w2 * .35) * amp + ring * .03;
    q.y = abs(y * .92 + (w1 * 1.1 + w2 * .8) * amp * fade + ring * .035);
    float path = exp(-p.x * p.x / (.012 + y * .09));
    glint = path * smoothstep(.12, .42, w2 + w1 * .5) * (1. - smoothstep(.0, .75, y)) + max(ring, 0.) * .22;
  }

  vec3 c = sky(q, r);
  if (sea > .5) {
    float y = -p.y;
    c *= mix(vec3(.97, .86, .88), vec3(.50, .24, .46), smoothstep(0., .5, y));
    float lit = smoothstep(-r * 1.2, 0., S) * (D.x + D.z);
    c += mix(SP * .35, vec3(1., .68, .38), lit) * glint * mix(.35, .75, lit);
    // The page on screen throws its colour onto the water.
    float x = p.x + w1 * .16;
    float under = smoothstep(W.x - .09, W.x + .07, x) * smoothstep(W.y + .09, W.y - .07, x);
    float down = W.z - uv.y;
    c += TI * under * smoothstep(-.01, .02, down) * exp(-max(down, 0.) * 4.5) * (.55 + w1 * 1.7) * W.w;
    c += vec3(1., .6, .4) * exp(-y * 170.) * .16 * (D.x + D.z);
  }
  c += (hash(gl_FragCoord.xy + fract(T)) - .5) / 160.;
  gl_FragColor = vec4(c, 1.);
}`;

const canvas = document.getElementById("scene");
const still = matchMedia("(prefers-reduced-motion: reduce)");
const state = window.scene = { space: [.4, .6, 1], tint: [.1, .25, .8], win: null, day: null };
const gl = canvas.getContext("webgl", { antialias: false, alpha: false, powerPreference: "low-power" });
if (!gl) return canvas.remove(); // the CSS gradient on <body> stays

const shader = (type, src) => {
  const s = gl.createShader(type);
  gl.shaderSource(s, src);
  gl.compileShader(s);
  if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) console.error(gl.getShaderInfoLog(s));
  gl.attachShader(prog, s);
};
const prog = gl.createProgram();
shader(gl.VERTEX_SHADER, "attribute vec2 a;void main(){gl_Position=vec4(a,0,1);}");
shader(gl.FRAGMENT_SHADER, FRAG);
gl.linkProgram(prog);
if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) return canvas.remove();
gl.useProgram(prog);
gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
gl.enableVertexAttribArray(0);
gl.bindAttribLocation(prog, 0, "a");
gl.vertexAttribPointer(gl.getAttribLocation(prog, "a"), 2, gl.FLOAT, false, 0, 0);
const u = Object.fromEntries(["R", "T", "H", "D", "S", "SP", "TI", "W", "P"].map((n) => [n, gl.getUniformLocation(prog, n)]));

// Cap the pixel count so integrated graphics stay smooth; lower it further if frames run slow.
let budget = 1.0e6;
function resize() {
  const w = canvas.clientWidth, h = canvas.clientHeight;
  const k = Math.min(devicePixelRatio || 1, Math.sqrt(budget / (w * h)));
  canvas.width = Math.max(1, Math.round(w * k));
  canvas.height = Math.max(1, Math.round(h * k));
  gl.viewport(0, 0, canvas.width, canvas.height);
}
addEventListener("resize", () => { resize(); if (still.matches) draw(0); });

const ripples = Array.from({ length: 8 }, () => ({ x: 0, y: 0, at: -99 }));
let next = 0, last = [0, 0], horizon = .4;
function drop(e, far) {
  if (still.matches || Math.hypot(e.clientX - last[0], e.clientY - last[1]) < far) return;
  last = [e.clientX, e.clientY];
  const h = innerHeight;
  const y = 1 - e.clientY / h - horizon;
  if (y > -.01) return;
  ripples[next++ % 8] = { x: (e.clientX - innerWidth / 2) / h, y, at: performance.now() };
}
addEventListener("pointermove", (e) => drop(e, 70), { passive: true });
addEventListener("pointerdown", (e) => drop(e, 0), { passive: true });

const mix = (a, b, t) => a + (b - a) * t;
const step = (a, b, x) => { const t = Math.min(1, Math.max(0, (x - a) / (b - a))); return t * t * (3 - 2 * t); };
const eased = { space: [...state.space], tint: [...state.tint], y: scrollY };
const dawnEl = document.getElementById("download"), readEl = document.querySelector(".keys");

function draw(now, dt = 1) {
  const h = innerHeight, k = 1 - Math.exp(-dt * 5);
  eased.y = mix(eased.y, scrollY, still.matches ? 1 : 1 - Math.exp(-dt * 9));
  for (const c of ["space", "tint"]) eased[c] = eased[c].map((v, i) => mix(v, state[c][i], k));
  const end = dawnEl.getBoundingClientRect().top / h;
  const night = step(.25, 1.35, eased.y / h);
  const dawn = step(1.05, .15, end);
  const sea = innerWidth < h * .7 ? .31 : .345;
  horizon = mix(mix(sea, .2, night), sea, dawn);
  const dim = 1 - .55 * step(.7, .1, readEl.getBoundingClientRect().top / h); // quieter sky behind long text
  const sun = dawn > 0 ? mix(-.24, .022, dawn) : mix(.022, -.27, step(0, 1.1, eased.y / h));

  gl.uniform2f(u.R, canvas.width, canvas.height);
  gl.uniform1f(u.T, 40 + now / 1000);
  gl.uniform1f(u.H, horizon);
  gl.uniform3f(u.D, (1 - night) * (1 - dawn), night * (1 - dawn), dawn);
  gl.uniform1f(u.S, sun);
  gl.uniform3fv(u.SP, eased.space.map((v) => v * dim));
  gl.uniform3fv(u.TI, eased.tint);
  const b = state.win?.getBoundingClientRect();
  if (b && b.bottom > 0 && b.top < h) gl.uniform4f(u.W, (b.left - innerWidth / 2) / h, (b.right - innerWidth / 2) / h, 1 - b.bottom / h, .75);
  else gl.uniform4f(u.W, 0, 0, 0, 0);
  gl.uniform3fv(u.P, ripples.flatMap((r) => [r.x, r.y, r.at < 0 ? -1 : (now - r.at) / 1000]));
  gl.drawArrays(gl.TRIANGLES, 0, 3);
}

let prev = 0, slow = 0;
function loop(now) {
  const dt = Math.min(.1, (now - prev) / 1000);
  prev = now;
  slow = dt > .03 ? slow + 1 : Math.max(0, slow - 1);
  if (slow > 45 && budget > 3e5) { budget *= .6; slow = 0; resize(); }
  draw(now, dt);
  requestAnimationFrame(loop);
}
resize();
draw(0);
if (still.matches) {
  addEventListener("scroll", () => draw(0), { passive: true });
  state.redraw = () => draw(0);
} else requestAnimationFrame(loop);
})();
