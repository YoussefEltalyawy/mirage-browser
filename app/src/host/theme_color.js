(() => {
  const cv = document.createElement("canvas");
  cv.width = cv.height = 1;
  const ctx = cv.getContext("2d", { willReadFrequently: true });
  const parse = (s) => {
    if (!ctx || !s || s === "transparent" || s === "rgba(0, 0, 0, 0)") return null;
    ctx.clearRect(0, 0, 1, 1);
    ctx.fillStyle = "rgba(0,0,0,0)";
    ctx.fillStyle = s;
    ctx.fillRect(0, 0, 1, 1);
    const d = ctx.getImageData(0, 0, 1, 1).data;
    return d[3] === 0 ? null : [d[0], d[1], d[2], d[3] / 255];
  };
  const over = (fg, bg) => {
    const a = fg[3] + bg[3] * (1 - fg[3]);
    if (a <= 0.001) return [0, 0, 0, 0];
    return [
      (fg[0] * fg[3] + bg[0] * bg[3] * (1 - fg[3])) / a,
      (fg[1] * fg[3] + bg[1] * bg[3] * (1 - fg[3])) / a,
      (fg[2] * fg[3] + bg[2] * bg[3] * (1 - fg[3])) / a,
      a,
    ];
  };
  const canvasBase = () => {
    const root = document.documentElement;
    const cs = root ? getComputedStyle(root).colorScheme || "" : "";
    const dark = cs.includes("dark") && (!cs.includes("light") || matchMedia("(prefers-color-scheme: dark)").matches);
    return dark ? [15, 15, 15, 1] : [255, 255, 255, 1];
  };
  const vh = window.innerHeight || 600;
  const stackColorAt = (x, y) => {
    const els = document.elementsFromPoint(x, y);
    if (!els.length) return null;
    const layers = [];
    for (const el of els) {
      const st = getComputedStyle(el);
      if (st.visibility === "hidden" || parseFloat(st.opacity) < 0.05) continue;
      const c = parse(st.backgroundColor);
      if (!c || c[3] <= 0.02) continue;
      // Ignore translucent full-screen modal scrims so the site's real header colour wins.
      if (st.position === "fixed" && c[3] < 0.9 && el.getBoundingClientRect().height > vh * 0.8) continue;
      layers.push(c);
      if (c[3] >= 0.97) break;
    }
    let acc = canvasBase();
    for (let i = layers.length - 1; i >= 0; i--) acc = over(layers[i], acc);
    return [Math.round(acc[0]), Math.round(acc[1]), Math.round(acc[2]), layers.length > 0];
  };

  let metaRgb = null;
  for (const m of document.querySelectorAll('meta[name="theme-color" i][content]')) {
    if (m.media && !matchMedia(m.media).matches) continue;
    const c = parse((m.getAttribute("content") || "").trim());
    if (c && c[3] > 0.5) {
      metaRgb = [c[0], c[1], c[2]];
      break;
    }
  }

  const w = window.innerWidth || 800;
  const pts = [0.22, 0.5, 0.78].map((k) => stackColorAt(Math.floor(w * k), 4)).filter(Boolean);
  const close = (a, b) => Math.abs(a[0] - b[0]) + Math.abs(a[1] - b[1]) + Math.abs(a[2] - b[2]) < 36;
  if (pts.length >= 2) {
    const pick = close(pts[0], pts[1]) ? pts[0] : pts[2] && close(pts[1], pts[2]) ? pts[1] : pts[2] && close(pts[0], pts[2]) ? pts[0] : null;
    if (pick && (pick[3] || !metaRgb)) return [pick[0], pick[1], pick[2]];
  }
  if (metaRgb) return metaRgb;
  const base = pts[0] || canvasBase();
  return [base[0], base[1], base[2]];
})()
