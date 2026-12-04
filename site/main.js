/* =========================================================================
   MoliCompressor — site engine
   Shader background, particles, custom cursor, HUD telemetry, console typing.
   Nessun blocco su prefers-reduced-motion: le animazioni girano sempre, ma
   costano poco (transform/opacity, canvas leggeri, pausa a tab nascosto).
   ========================================================================= */

document.documentElement.classList.add("js");

const reduceWork = window.matchMedia("(max-width: 720px)").matches;

/* ------------------------------------------------------------------ boot */
(function boot() {
  const bar = document.getElementById("bootBar");
  const log = document.getElementById("bootLog");
  const steps = [
    "mounting nvenc kernel",
    "probing ffprobe · track map",
    "loading 11 presets",
    "linking update manifest",
    "ready",
  ];

  if (!bar) return;

  let i = 0;
  const tick = () => {
    bar.style.width = Math.min(100, ((i + 1) / steps.length) * 100) + "%";
    if (log) log.textContent = steps[i];
    i += 1;
    if (i < steps.length) setTimeout(tick, 190);
    else setTimeout(() => document.body.classList.add("ready"), 320);
  };

  setTimeout(tick, 120);
  // rete di sicurezza: non lasciare mai la pagina coperta
  setTimeout(() => document.body.classList.add("ready"), 2400);
})();

/* --------------------------------------------------------- WebGL shader bg */
(function shaderBackground() {
  const canvas = document.getElementById("shader");
  if (!canvas) return;

  const gl = canvas.getContext("webgl", {
    antialias: false,
    alpha: false,
    depth: false,
    stencil: false,
    powerPreference: "high-performance",
  });

  if (!gl) {
    canvas.remove();
    return;
  }

  const vert = "attribute vec2 p;void main(){gl_Position=vec4(p,0.0,1.0);}";

  const frag = `
    precision highp float;
    uniform vec2 u_res;
    uniform float u_time;

    float hash(vec2 p){ return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }

    float noise(vec2 p){
      vec2 i = floor(p), f = fract(p);
      vec2 u = f * f * (3.0 - 2.0 * f);
      return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), u.x),
                 mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), u.x), u.y);
    }

    float fbm(vec2 p){
      float v = 0.0, a = 0.55;
      for (int i = 0; i < 4; i++) { v += a * noise(p); p *= 2.03; a *= 0.5; }
      return v;
    }

    void main(){
      vec2 uv = gl_FragCoord.xy / u_res.xy;
      vec2 p = (gl_FragCoord.xy - 0.5 * u_res) / u_res.y;
      float t = u_time * 0.045;

      vec2 q = p * 2.1;
      float warp = fbm(q * 1.7 + vec2(-t, t * 0.8));
      float n = fbm(q + vec2(t * 1.4, -t) + warp * 1.2);

      float veins = pow(1.0 - abs(n * 2.0 - 1.0), 3.0);
      float hot = pow(veins, 7.0);

      vec3 col = vec3(0.0);
      col += vec3(0.02, 0.10, 0.34) * veins * 0.85;
      col += vec3(0.16, 0.52, 1.0) * hot * 0.75;
      col += vec3(0.42, 0.88, 1.0) * pow(hot, 3.0) * 0.55;

      // griglia tecnica che scorre
      vec2 g = abs(fract(p * 14.0 + vec2(t * 2.0, 0.0)) - 0.5);
      float grid = smoothstep(0.49, 0.5, max(g.x, g.y));
      col += vec3(0.05, 0.16, 0.36) * grid * 0.22;

      // vignette
      float d = length(p * vec2(1.0, 0.85));
      col *= smoothstep(1.45, 0.15, d);

      gl_FragColor = vec4(col, 1.0);
    }
  `;

  const compile = (type, src) => {
    const s = gl.createShader(type);
    gl.shaderSource(s, src);
    gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) {
      gl.deleteShader(s);
      return null;
    }
    return s;
  };

  const vs = compile(gl.VERTEX_SHADER, vert);
  const fs = compile(gl.FRAGMENT_SHADER, frag);
  if (!vs || !fs) {
    canvas.remove();
    return;
  }

  const prog = gl.createProgram();
  gl.attachShader(prog, vs);
  gl.attachShader(prog, fs);
  gl.linkProgram(prog);
  if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
    canvas.remove();
    return;
  }
  gl.useProgram(prog);

  const buf = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, buf);
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
  const loc = gl.getAttribLocation(prog, "p");
  gl.enableVertexAttribArray(loc);
  gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);

  const uRes = gl.getUniformLocation(prog, "u_res");
  const uTime = gl.getUniformLocation(prog, "u_time");

  const scale = reduceWork ? 0.4 : 0.55;
  let w = 0;
  let h = 0;

  const resize = () => {
    const dpr = Math.min(window.devicePixelRatio || 1, 1.6) * scale;
    w = Math.max(1, Math.floor(canvas.clientWidth * dpr));
    h = Math.max(1, Math.floor(canvas.clientHeight * dpr));
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
      gl.viewport(0, 0, w, h);
    }
    gl.uniform2f(uRes, w, h);
  };

  resize();
  window.addEventListener("resize", resize);

  // shader attivo: le blob sono solo fallback
  const aurora = document.querySelector(".aurora");
  if (aurora) aurora.classList.add("hide");

  let start = performance.now();
  let last = 0;
  let pausedAt = 0;
  const FRAME = reduceWork ? 50 : 33; // ~20fps mobile, ~30fps desktop

  const frame = (now) => {
    requestAnimationFrame(frame);
    if (document.hidden) {
      pausedAt = now;
      return;
    }
    if (pausedAt) {
      start += now - pausedAt;
      pausedAt = 0;
    }
    if (now - last < FRAME) return;
    last = now;

    gl.uniform1f(uTime, (now - start) / 1000);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  };

  requestAnimationFrame(frame);
})();

/* -------------------------------------------------------------- particles */
(function particles() {
  const canvas = document.getElementById("particles");
  if (!canvas) return;
  const ctx = canvas.getContext("2d");
  if (!ctx) return;

  const dpr = Math.min(window.devicePixelRatio || 1, 1.7);
  let w = 0;
  let h = 0;
  let dots = [];
  const pointer = { x: -999, y: -999 };
  const max = reduceWork ? 42 : 100;

  const resize = () => {
    w = canvas.clientWidth;
    h = canvas.clientHeight;
    canvas.width = Math.floor(w * dpr);
    canvas.height = Math.floor(h * dpr);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    const count = Math.min(max, Math.round((w * h) / 22000));
    dots = Array.from({ length: count }, () => ({
      x: Math.random() * w,
      y: Math.random() * h,
      vx: (Math.random() - 0.5) * 0.28,
      vy: (Math.random() - 0.5) * 0.28,
      r: Math.random() * 1.5 + 0.6,
      pulse: Math.random() * Math.PI * 2,
    }));
  };

  resize();
  window.addEventListener("resize", resize);

  window.addEventListener(
    "pointermove",
    (e) => {
      pointer.x = e.clientX;
      pointer.y = e.clientY;
    },
    { passive: true }
  );

  window.addEventListener("pointerleave", () => {
    pointer.x = -999;
    pointer.y = -999;
  });

  const draw = () => {
    ctx.clearRect(0, 0, w, h);

    for (const d of dots) {
      d.x += d.vx;
      d.y += d.vy;
      d.pulse += 0.02;
      if (d.x < 0 || d.x > w) d.vx *= -1;
      if (d.y < 0 || d.y > h) d.vy *= -1;

      const alpha = 0.35 + Math.sin(d.pulse) * 0.25;
      ctx.beginPath();
      ctx.fillStyle = `rgba(120, 205, 255, ${alpha})`;
      ctx.arc(d.x, d.y, d.r, 0, Math.PI * 2);
      ctx.fill();
    }

    ctx.lineWidth = 1;
    for (let i = 0; i < dots.length; i++) {
      const a = dots[i];
      for (let j = i + 1; j < dots.length; j++) {
        const b = dots[j];
        const dx = a.x - b.x;
        const dy = a.y - b.y;
        const dist = Math.hypot(dx, dy);
        if (dist < 118) {
          ctx.strokeStyle = `rgba(47, 123, 255, ${(1 - dist / 118) * 0.26})`;
          ctx.beginPath();
          ctx.moveTo(a.x, a.y);
          ctx.lineTo(b.x, b.y);
          ctx.stroke();
        }
      }

      const dx = a.x - pointer.x;
      const dy = a.y - pointer.y;
      const dist = Math.hypot(dx, dy);
      if (dist < 170) {
        ctx.strokeStyle = `rgba(95, 240, 255, ${(1 - dist / 170) * 0.55})`;
        ctx.beginPath();
        ctx.moveTo(a.x, a.y);
        ctx.lineTo(pointer.x, pointer.y);
        ctx.stroke();
      }
    }

    requestAnimationFrame(draw);
  };

  requestAnimationFrame(draw);
})();

/* ----------------------------------------------------------------- cursor */
(function cursor() {
  const el = document.getElementById("cursor");
  if (!el) return;
  if (!window.matchMedia("(pointer: fine)").matches) return;

  const dot = el.querySelector("b");
  const ring = el.querySelector("i");
  let x = innerWidth / 2;
  let y = innerHeight / 2;
  let rx = x;
  let ry = y;

  window.addEventListener(
    "pointermove",
    (e) => {
      x = e.clientX;
      y = e.clientY;
      el.style.opacity = "1";
    },
    { passive: true }
  );

  const loop = () => {
    rx += (x - rx) * 0.16;
    ry += (y - ry) * 0.16;
    dot.style.transform = `translate3d(${x}px, ${y}px, 0) translate(-50%, -50%)`;
    ring.style.transform = `translate3d(${rx}px, ${ry}px, 0) translate(-50%, -50%)`;
    requestAnimationFrame(loop);
  };
  requestAnimationFrame(loop);

  const hot = "a, button, input, .preset, .shot, .card";
  document.addEventListener("pointerover", (e) => {
    if (e.target.closest(hot)) el.classList.add("hot");
  });
  document.addEventListener("pointerout", (e) => {
    if (e.target.closest(hot)) el.classList.remove("hot");
  });
})();

/* ------------------------------------------------------------- scroll UI */
(function scrollUI() {
  const nav = document.getElementById("nav");
  const bar = document.getElementById("scrollBar");
  const rails = [...document.querySelectorAll(".rail a")];

  const update = () => {
    const y = window.scrollY;
    const max = document.documentElement.scrollHeight - innerHeight;
    if (bar) bar.style.width = `${max > 0 ? (y / max) * 100 : 0}%`;
    if (nav) nav.classList.toggle("scrolled", y > 24);
  };

  update();
  window.addEventListener("scroll", update, { passive: true });
  window.addEventListener("resize", update);

  if ("IntersectionObserver" in window) {
    const io = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (!entry.isIntersecting) continue;
          const id = entry.target.id;
          rails.forEach((a) => a.classList.toggle("on", a.dataset.rail === id));
        }
      },
      { rootMargin: "-45% 0px -50% 0px" }
    );
    document.querySelectorAll("main section[id]").forEach((s) => io.observe(s));
  }
})();

/* ------------------------------------------------------------------ reveal */
(function reveal() {
  const items = [...document.querySelectorAll(".reveal")];
  if (!items.length) return;

  document.querySelectorAll("h1 .line").forEach((el, i) => el.style.setProperty("--i", i));

  if (!("IntersectionObserver" in window)) {
    items.forEach((el) => el.classList.add("in"));
    return;
  }

  const io = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        const el = entry.target;
        const siblings = [...(el.parentElement?.children || [])].filter((n) =>
          n.classList?.contains("reveal")
        );
        const idx = Math.max(0, siblings.indexOf(el));
        el.style.transitionDelay = `${Math.min(idx * 70, 280)}ms`;
        el.classList.add("in");
        io.unobserve(el);
      }
    },
    { threshold: 0.12, rootMargin: "0px 0px -40px 0px" }
  );

  items.forEach((el) => io.observe(el));
})();

/* ------------------------------------------------------------ tilt & mag */
(function interactions() {
  document.querySelectorAll(".tilt").forEach((el) => {
    el.addEventListener("pointermove", (e) => {
      const r = el.getBoundingClientRect();
      const px = (e.clientX - r.left) / r.width;
      const py = (e.clientY - r.top) / r.height;
      el.style.setProperty("--mx", `${px * 100}%`);
      el.style.setProperty("--my", `${py * 100}%`);
      const rx = (0.5 - py) * 5;
      const ry = (px - 0.5) * 6;
      el.style.transform = `perspective(900px) rotateX(${rx}deg) rotateY(${ry}deg) translateY(-2px)`;
    });
    el.addEventListener("pointerleave", () => {
      el.style.transform = "";
    });
  });

  document.querySelectorAll(".magnetic").forEach((el) => {
    el.addEventListener("pointermove", (e) => {
      const r = el.getBoundingClientRect();
      const dx = (e.clientX - (r.left + r.width / 2)) / r.width;
      const dy = (e.clientY - (r.top + r.height / 2)) / r.height;
      el.style.transform = `translate3d(${dx * 8}px, ${dy * 6}px, 0)`;
    });
    el.addEventListener("pointerleave", () => {
      el.style.transform = "";
    });
  });
})();

/* --------------------------------------------------------------- telemetry */
(function telemetry() {
  const gpu = document.getElementById("telGpu");
  const gpuBar = document.getElementById("telGpuBar");
  const vram = document.getElementById("telVram");
  const vramBar = document.getElementById("telVramBar");
  const speed = document.getElementById("telSpeed");
  const speedBar = document.getElementById("telSpeedBar");
  const state = document.getElementById("cycleState");

  if (!gpu) return;

  const set = (el, bar, pct) => {
    if (bar) bar.style.width = `${pct}%`;
  };

  const tick = () => {
    const g = 88 + Math.random() * 11;
    const v = 3.6 + Math.random() * 1.6;
    const s = 2.8 + Math.random() * 1.5;

    gpu.textContent = `${Math.round(g)}%`;
    set(gpu, gpuBar, g);

    vram.textContent = `${v.toFixed(1)} GB`;
    set(vram, vramBar, (v / 12) * 100);

    speed.textContent = `${s.toFixed(1)}×`;
    set(speed, speedBar, (s / 6) * 100);
  };

  tick();
  setInterval(tick, 1400);

  if (state) {
    const phases = [
      "ENCODING 12%",
      "ENCODING 28%",
      "ENCODING 41%",
      "ENCODING 63%",
      "ENCODING 79%",
      "DONE · 3.8 GB",
      "REQUEUE",
    ];
    let i = 0;
    setInterval(() => {
      i = (i + 1) % phases.length;
      state.textContent = phases[i];
    }, 1700);
  }
})();

/* ----------------------------------------------------------- console typing */
(function consoleTyping() {
  const body = document.getElementById("consoleBody");
  const count = document.getElementById("consoleCount");
  if (!body) return;

  const lines = [
    ["cmd", "$ molicompressor encode ./Videos --preset max"],
    ["info", "probe  · 42 files · 18.70 GB"],
    ["dim", "ffmpeg -hwaccel cuda -i input.mkv -c:v hevc_nvenc"],
    ["warn", "warn  · cuda decode failed, retrying in software"],
    ["ok", "ok    · 0042_edit.mkv  −81.4%  3.74 GB  22m 20s"],
    ["info", "queue · 6 files · eta 3h 41m 12s"],
  ];

  let started = false;
  let stopped = false;
  let timer = null;
  const seedCount = 3;

  const append = (cls, text) => {
    const span = document.createElement("span");
    span.className = cls;
    span.textContent = text;
    body.appendChild(span);
    body.appendChild(document.createTextNode("\n"));
  };

  // storico già visibile: il terminale non è mai vuoto
  const seed = () => {
    body.textContent = "";
    lines.slice(0, seedCount).forEach(([cls, text]) => append(cls, text));
  };

  const typeLine = (idx) => {
    if (stopped) return;
    if (idx >= lines.length) {
      if (count) count.textContent = "DONE";
      timer = setTimeout(() => {
        if (count) count.textContent = "LIVE";
        seed();
        typeLine(seedCount);
      }, 3600);
      return;
    }

    const [cls, text] = lines[idx];
    const span = document.createElement("span");
    span.className = cls;
    body.appendChild(span);

    let i = 0;
    const step = () => {
      if (stopped) return;
      span.textContent = text.slice(0, i);
      i += 1;
      if (i <= text.length) {
        timer = setTimeout(step, 9);
      } else {
        body.appendChild(document.createTextNode("\n"));
        timer = setTimeout(() => typeLine(idx + 1), 170);
      }
    };
    step();
  };

  const start = () => {
    if (started) return;
    started = true;
    seed();
    typeLine(seedCount);
  };

  if ("IntersectionObserver" in window) {
    const io = new IntersectionObserver(
      (entries) => {
        entries.forEach((entry) => {
          if (entry.isIntersecting) {
            start();
            stopped = false;
          }
        });
      },
      { threshold: 0.2 }
    );
    io.observe(body);
  } else {
    start();
  }
})();

/* ------------------------------------------------------------ size slider */
(function sizeSlider() {
  const input = document.getElementById("sizeSlider");
  const after = document.getElementById("afterSize");
  const afterBar = document.getElementById("afterBar");
  if (!input) return;

  const before = 18.7;

  const update = () => {
    const v = Number(input.value);
    const ratio = 0.92 - 0.009 * v;
    const gb = before * ratio;
    if (after) after.textContent = `${gb.toFixed(2)} GB`;
    if (afterBar) afterBar.style.width = `${Math.max(2, ratio * 100)}%`;
  };

  input.addEventListener("input", update);
  update();
})();

/* ------------------------------------------------------------ scene parallax */
(function parallax() {
  const scene = document.getElementById("scene");
  if (!scene) return;

  const stage = scene.closest(".stage3d");
  if (!stage) return;

  const target = { x: 0, y: 0 };
  const current = { x: 0, y: 0 };

  window.addEventListener(
    "pointermove",
    (e) => {
      target.x = (e.clientX / innerWidth - 0.5) * 2;
      target.y = (e.clientY / innerHeight - 0.5) * 2;
    },
    { passive: true }
  );

  const loop = () => {
    current.x += (target.x - current.x) * 0.06;
    current.y += (target.y - current.y) * 0.06;
    stage.style.setProperty("--ry", `${current.x * 7}deg`);
    stage.style.setProperty("--rx", `${-current.y * 5}deg`);
    requestAnimationFrame(loop);
  };

  requestAnimationFrame(loop);
})();
