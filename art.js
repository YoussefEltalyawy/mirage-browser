// Animated illustrations for the fictional sites. Each one draws a full frame: (ctx, width, height, seconds).
const art = {
  // Swell under a pale moon.
  tide(c, w, h, t) {
    const sky = c.createLinearGradient(0, 0, 0, h);
    sky.addColorStop(0, "#dfe9ff"); sky.addColorStop(1, "#a9c1ff");
    c.fillStyle = sky; c.fillRect(0, 0, w, h);
    c.fillStyle = "#fff";
    c.beginPath(); c.arc(w * .8, h * .3 + Math.sin(t * .3) * 5, Math.min(w, h) * .13, 0, 7); c.fill();
    const n = 9;
    for (let i = 0; i < n; i++) {
      const k = i / (n - 1), y0 = h * (.47 + k * .47), a = h * (.018 + k * .042);
      const f = (x) => y0 + Math.sin(x / w * (9 - k * 4) + t * (.35 + k * .55) + i * 1.7) * a + Math.sin(x / w * (17 - k * 6) - t * .5 + i) * a * .35;
      c.beginPath(); c.moveTo(0, h);
      for (let x = 0; x <= w + 8; x += 8) c.lineTo(x, f(x));
      c.lineTo(w, h); c.closePath();
      c.fillStyle = `hsl(${226 + k * 6} ${74 + k * 8}% ${74 - k * 50}%)`; c.fill();
      c.strokeStyle = "rgb(255 255 255 / .38)"; c.lineWidth = 1.2; c.stroke();
    }
  },

  // A pot changing shape on the wheel.
  kiln(c, w, h, t) {
    c.fillStyle = "#f3d9c6"; c.fillRect(0, 0, w, h);
    const cx = w * (w > 620 ? .74 : .5), wide = w > 620;
    const H = h * (wide ? .64 : .46), top = h * (wide ? .2 : .42), R = Math.min(w * .2, h * .27);
    const m = (Math.sin(t * .32) + 1) / 2;
    const rad = (v) => R * ((1 - m) * (.42 + .62 * Math.sin(v * 2.7 + .25) ** 2) + m * (.62 + .34 * Math.sin(v * 5.2 + 5.6) * (1 - v * .35) + v * .12));
    c.fillStyle = "#e4bb9d"; c.beginPath(); c.ellipse(cx, top + H, R * 1.65, R * .3, 0, 0, 7); c.fill();
    c.fillStyle = "#b9785440"; c.beginPath(); c.ellipse(cx, top + H, R * 1.2, R * .2, 0, 0, 7); c.fill();
    for (let i = 0; i <= 110; i++) {
      const v = i / 110, r = rad(v), y = top + v * H;
      const g = c.createLinearGradient(cx - r, 0, cx + r, 0);
      const band = Math.sin(v * 60) * 2.5;
      const glazed = v < .34 + Math.sin(t * .5) * .02;
      const hue = glazed ? 205 : 15, s = glazed ? 32 : 58;
      g.addColorStop(0, `hsl(${hue} ${s}% ${24 + band}%)`);
      g.addColorStop(.3, `hsl(${hue} ${s + 4}% ${54 + band}%)`);
      g.addColorStop(.42, `hsl(${hue} ${s}% ${66 + band}%)`);
      g.addColorStop(1, `hsl(${hue} ${s}% ${17 + band}%)`);
      c.fillStyle = g;
      c.beginPath(); c.ellipse(cx, y, r, r * .16, 0, 0, 7); c.fill();
    }
    // Slip dots travel with the wheel.
    for (let j = 0; j < 54; j++) {
      const row = j % 3, v = .42 + row * .16;
      const a = Math.floor(j / 3) / 18 * Math.PI * 2 + t * .9 + row * .17, z = Math.sin(a);
      if (z < .05) continue;
      const r = rad(v);
      c.fillStyle = `rgb(255 236 214 / ${z * .9})`;
      c.beginPath(); c.ellipse(cx + Math.cos(a) * r, top + v * H + z * r * .16, 3.4 * z + .4, 3.4, 0, 0, 7); c.fill();
    }
    const r0 = rad(0);
    c.fillStyle = "#1c2b33"; c.beginPath(); c.ellipse(cx, top, r0 * .88, r0 * .13, 0, 0, 7); c.fill();
  },

  // A sunflower head, packed by the golden angle, breathing.
  moss(c, w, h, t) {
    c.fillStyle = "#123c25"; c.fillRect(0, 0, w, h);
    const wide = w > 620;
    const cx = w * (wide ? .74 : .5), cy = h * (wide ? .5 : .72), S = Math.min(w * .52, h * .98) / 54;
    for (let i = 520; i > 0; i--) {
      const wave = Math.sin(t * 1.1 - Math.sqrt(i) * .55);
      const d = S * Math.sqrt(i) * (1 + wave * .025), a = i * 2.39996 + t * .05;
      const k = i / 520;
      c.fillStyle = `hsl(${46 + k * 82} ${84 - k * 38}% ${64 - k * 36 + wave * 7}%)`;
      c.beginPath();
      c.ellipse(cx + Math.cos(a) * d, cy + Math.sin(a) * d, S * (.42 + k * 1.1 + wave * .1), S * (.38 + k * .4), a, 0, 7);
      c.fill();
    }
  },

  // The beam goes round.
  read(c, w, h, t) {
    c.fillStyle = "#f1eada"; c.fillRect(0, 0, w, h);
    const x = w * (w > 620 ? .76 : .68), sea = h * .84, s = Math.min(h / 520, w / 380), ly = sea - 262 * s;
    const a = t * .55, z = Math.cos(a), dir = Math.sin(a), len = Math.max(w, h) * 1.2 * dir, half = 34 * s + Math.abs(z) * 90 * s;
    const g = c.createLinearGradient(x, 0, x + (Math.abs(len) < 1 ? 1 : len), 0);
    g.addColorStop(0, "rgb(245 170 60 / .95)"); g.addColorStop(1, "rgb(245 170 60 / 0)");
    c.fillStyle = g;
    c.beginPath(); c.moveTo(x, ly); c.lineTo(x + len, ly - half * 2.2); c.lineTo(x + len, ly + half * 2.2); c.fill();
    c.fillStyle = `rgb(250 180 70 / ${.25 + Math.max(0, z) * .6})`;
    c.beginPath(); c.arc(x, ly, (22 + Math.max(0, z) * 70) * s, 0, 7); c.fill();
    const ink = "#2a2720";
    c.fillStyle = ink;
    c.beginPath(); c.moveTo(x - 27 * s, sea); c.lineTo(x - 15 * s, ly + 22 * s); c.lineTo(x + 15 * s, ly + 22 * s); c.lineTo(x + 27 * s, sea); c.fill();
    c.fillRect(x - 22 * s, ly + 16 * s, 44 * s, 6 * s);
    c.fillRect(x - 12 * s, ly - 14 * s, 3 * s, 32 * s); c.fillRect(x + 9 * s, ly - 14 * s, 3 * s, 32 * s);
    c.beginPath(); c.moveTo(x - 17 * s, ly - 13 * s); c.lineTo(x, ly - 34 * s); c.lineTo(x + 17 * s, ly - 13 * s); c.fill();
    c.fillStyle = "#f1eada";
    c.beginPath(); c.moveTo(x - 21 * s, sea - 130 * s); c.lineTo(x + 21 * s, sea - 130 * s); c.lineTo(x + 23 * s, sea - 90 * s); c.lineTo(x - 23 * s, sea - 90 * s); c.fill();
    c.fillStyle = ink;
    c.beginPath(); c.ellipse(x, sea + 16 * s, 95 * s, 34 * s, 0, Math.PI, 0); c.fill();
    c.fillStyle = "#e6dcc5"; c.fillRect(0, sea + 6 * s, w, h);
    c.strokeStyle = ink; c.lineWidth = 1.3;
    for (let i = 0; i < 6; i++) {
      c.beginPath();
      for (let px = 0; px <= w + 7; px += 7) c.lineTo(px, sea + (8 + i * 15) * s + Math.sin(px / (34 + i * 9) + t * (1 - i * .1) + i * 2) * (2 + i * .7));
      c.stroke();
    }
  },

  // Release progress as turning rings.
  orbit(c, w, h, t) {
    c.fillStyle = "#20232e"; c.fillRect(0, 0, w, h);
    const wide = w > 620, cx = w * (wide ? .72 : .5), cy = h * (wide ? .53 : .66), R = Math.min(w * .3, h * .38);
    c.lineCap = "round";
    [["#ff8a5b", .92], ["#ffc857", .74], ["#6fd3c0", .81], ["#7aa2ff", .55], ["#c79bff", .38]].forEach(([col, p], i) => {
      const r = R * (1 - i * .175), a = -Math.PI / 2 + t * (.12 + i * .05) * (i % 2 ? -1 : 1);
      c.lineWidth = R * .085;
      c.strokeStyle = "#ffffff10"; c.beginPath(); c.arc(cx, cy, r, 0, 7); c.stroke();
      const e = a + Math.PI * 2 * p * (.94 + .06 * Math.sin(t * .7 + i));
      c.strokeStyle = col; c.beginPath(); c.arc(cx, cy, r, a, e); c.stroke();
      c.fillStyle = "#fff"; c.beginPath(); c.arc(cx + Math.cos(e) * r, cy + Math.sin(e) * r, R * .022, 0, 7); c.fill();
    });
  },
};

// Draws every <canvas data-art> that is on screen.
(() => {
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  function paint(now) {
    for (const el of document.querySelectorAll("canvas[data-art]")) {
      const b = el.getBoundingClientRect(), clip = el.closest(".win, .frame").getBoundingClientRect();
      if (!b.width || b.bottom < Math.max(0, clip.top) || b.top > Math.min(innerHeight, clip.bottom)) continue;
      const w = el.clientWidth, h = el.clientHeight, k = Math.min(devicePixelRatio || 1, 1.5);
      const W = Math.round(w * k), H = Math.round(h * k);
      if (el.width !== W || el.height !== H) { el.width = W; el.height = H; }
      const c = el.getContext("2d");
      c.setTransform(k, 0, 0, k, 0, 0);
      art[el.dataset.art](c, w, h, 6 + now / 1000);
    }
  }
  window.paintArt = () => paint(still ? 0 : performance.now());
  if (still) {
    addEventListener("scroll", paintArt, { passive: true });
    addEventListener("resize", paintArt);
  } else requestAnimationFrame(function loop(now) { paint(now); requestAnimationFrame(loop); });
})();
