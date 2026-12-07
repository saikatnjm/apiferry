/* Shared page behaviour. Animations run once when scrolled into view, then stop: the page idles at ~0% CPU. */
(function () {
  const R = window.RESULTS;
  const $ = (s, r = document) => r.querySelector(s);
  const us = R.apps.find((a) => a.us);
  const others = R.apps.filter((a) => !a.us);
  const fmt = (v, d = 0) => (v == null ? "—" : Number(v).toLocaleString("en-US", { minimumFractionDigits: d, maximumFractionDigits: d }));
  const best = (k) => { const v = others.map((a) => a[k]).filter((x) => x != null); return v.length ? Math.min(...v) : null; };
  /** How many times better Apiferry is than `vs` (default: the best of the others, so we never overstate). */
  const times = (k, vs) => { const o = vs ? vs[k] : best(k); return us[k] && o ? o / us[k] : null; };
  const x = (r) => (r == null ? "—" : r >= 10 ? Math.round(r) + "×" : r.toFixed(1) + "×");
  const app = (name) => R.apps.find((a) => a.name === name);
  window.AF = { R, us, others, fmt, times, x, app };

  /* [data-x="metric"] or [data-x="metric:Postman"] → "3.1×" */
  document.querySelectorAll("[data-x]").forEach((el) => {
    const [k, n] = el.dataset.x.split(":");
    const r = times(k, n && app(n));
    el.dataset.count = r ?? "";
    el.textContent = x(r);
  });
  /* [data-v="metric:App:decimals"] → the raw value */
  document.querySelectorAll("[data-v]").forEach((el) => {
    const [k, n, d] = el.dataset.v.split(":");
    el.textContent = fmt(app(n || "Apiferry")?.[k], +(d || 0));
  });

  /* real-time race */
  let raf;
  function race() {
    const host = $("#lanes"); if (!host) return;
    cancelAnimationFrame(raf);
    const apps = R.apps.filter((a) => a.ready != null).sort((a, b) => a.ready - b.ready);
    if (!apps.length) { host.innerHTML = '<p class="small">Timing runs are being redone on a quiet machine.</p>'; return; }
    const max = Math.max(...apps.map((a) => a.ready));
    host.innerHTML = apps.map((a, i) => `<div class="lane ${a.us ? "us" : ""}" id="lane${i}"><div class="n">${a.name}<small>${a.version}</small></div><div class="track"><div class="fill"><span class="flag">READY</span></div></div><div class="t">…</div></div>`).join("");
    const t0 = performance.now();
    const tick = (now) => {
      const t = (now - t0) / 1000;
      $("#clock").textContent = `${Math.min(t, max).toFixed(2)} s`;
      apps.forEach((a, i) => {
        const lane = $("#lane" + i);
        lane.querySelector(".fill").style.width = `${(Math.min(t, a.ready) / max) * 100}%`;
        if (t >= a.ready && !lane.classList.contains("done")) { lane.classList.add("done"); lane.querySelector(".t").textContent = `${fmt(a.ready, 1)} s`; }
      });
      if (t < max) raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
  }
  window.AF.race = race;

  /* bar charts: <div class="charts" data-metrics="idle,disk,cpu,peak"> */
  const DEFS = {
    idle: ["Memory at idle", "MB (PSS, whole process tree, after 30 s)", 0],
    peak: ["Peak memory while starting", "MB (summed RSS, an upper bound)", 0],
    disk: ["Installed size", "MB on disk", 0],
    download: ["Download size", "MB", 0],
    cpu: ["CPU while idle", "% of one core, window open, untouched", 1],
    ready: ["Time to ready", "seconds, launch → window up and settled", 1],
    procs: ["Processes", "running while idle", 0],
  };
  document.querySelectorAll(".charts[data-metrics]").forEach((host) => {
    host.innerHTML = host.dataset.metrics.split(",").filter((k) => R.apps.some((a) => a[k] != null)).map((k) => {
      const [title, hint, d] = DEFS[k];
      const max = Math.max(...R.apps.map((a) => a[k] || 0));
      const r = times(k);
      return `<div class="card chart rv"><h3>${title}</h3><div class="hint">${hint}</div>` +
        R.apps.map((a) => { const w = Math.max(((a[k] || 0) / max) * 100, a[k] ? 1.5 : 0); return `<div class="bar ${a.us ? "us" : ""}"><div class="n">${a.name}</div><div class="rail"><div class="b" data-w="${w}"></div><span class="v" data-w="${w}">${fmt(a[k], d)}</span></div></div>`; }).join("") +
        (r ? `<div class="x">Apiferry: <b class="grad">${x(r)}</b> ${k === "ready" ? "faster" : "less"} than the next best</div>` : "") + `</div>`;
    }).join("");
  });

  /* server stats */
  const stats = $("#stats");
  if (stats) stats.innerHTML = R.server.map(([v, u, k]) => `<div class="stat rv"><div class="v" data-count="${v}" data-dec="${v.includes(".") ? 1 : 0}">0<small>${u}</small></div><div class="k">${k}</div></div>`).join("");

  /* memory breakdown */
  const bd = $("#breakdown");
  if (bd) {
    const total = R.breakdown.reduce((s, [, v]) => s + v, 0);
    bd.innerHTML = R.breakdown.map(([k, v]) => `<div class="bar ${/Apiferry/.test(k) ? "us" : ""}"><div class="n" style="grid-column:1/-1;margin-bottom:-6px">${k}</div><div class="rail" style="grid-column:1/-1"><div class="b" data-w="${(v / total) * 100}"></div><span class="v" data-w="${(v / total) * 100}">${v} MB</span></div></div>`).join("");
  }

  /* full results table */
  const mt = $("#method-table");
  if (mt) {
    const cols = [["version", "Version", 0], ["window", "First window (s)", 2], ["ready", "Ready (s)", 1], ["idle", "Idle memory (MB)", 0], ["peak", "Peak (MB)", 0], ["cpu", "Idle CPU (%)", 1], ["procs", "Processes", 0], ["disk", "On disk (MB)", 0], ["download", "Download (MB)", 0]];
    mt.innerHTML = `<div class="scroll"><table class="cmp"><tr><th></th>${cols.map(([, h]) => `<th>${h}</th>`).join("")}</tr>` +
      R.apps.map((a) => `<tr><td${a.us ? ' class="us"' : ""}><b>${a.name}</b></td>${cols.map(([k, , d]) => `<td${a.us ? ' class="us"' : ""}>${k === "version" ? a[k] : fmt(a[k], d)}</td>`).join("")}</tr>`).join("") + `</table></div>`;
  }
  document.querySelectorAll("[data-machine]").forEach((el) => (el.textContent = `${R.date} · ${R.machine} · median of ${R.runs} launches`));

  /* count-up */
  function countUp(el) {
    const target = parseFloat(el.dataset.count); if (!isFinite(target)) return;
    const dec = el.dataset.dec != null ? +el.dataset.dec : target < 10 ? 1 : 0;
    const unit = el.querySelector("small")?.outerHTML || (el.hasAttribute("data-x") ? "×" : "");
    const t0 = performance.now(), dur = 1300;
    const step = (now) => { const p = Math.min((now - t0) / dur, 1), e = 1 - Math.pow(1 - p, 3); el.innerHTML = (target * e).toFixed(dec) + unit; if (p < 1) requestAnimationFrame(step); };
    requestAnimationFrame(step);
  }

  /* terminal typing: <pre data-term="name"> uses window.TERMS[name] = [[class, text], ...] */
  function terminal(pre) {
    const lines = (window.TERMS || {})[pre.dataset.term] || [];
    let i = 0, j = 0, html = "";
    const esc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;");
    const go = () => {
      if (i >= lines.length) { pre.innerHTML = html + '<span class="caret"></span>'; return; }
      const [cls, text] = lines[i], cmd = cls === "p";
      if (j <= text.length) { pre.innerHTML = html + `<span class="${cls}">${esc(text.slice(0, j))}</span><span class="caret"></span>`; j += cmd ? 1 : 6; setTimeout(go, cmd ? 34 : 10); }
      else { html += `<span class="${cls}">${esc(text)}</span>\n`; i++; j = 0; setTimeout(go, cmd ? 320 : 70); }
    };
    go();
  }
  window.AF.bar = (v, max, w = 22) => "█".repeat(Math.max(1, Math.round((v / max) * w)));

  /* reveal-on-scroll drives every one-shot animation */
  const seen = new WeakSet();
  const io = new IntersectionObserver((es) => es.forEach((e) => {
    if (!e.isIntersecting || seen.has(e.target)) return;
    seen.add(e.target);
    const t = e.target;
    t.classList.add("in");
    [t, ...t.querySelectorAll("[data-count]")].filter((n) => n.dataset?.count).forEach(countUp);
    t.querySelectorAll(".b").forEach((b) => (b.style.width = b.dataset.w + "%"));
    t.querySelectorAll(".v[data-w]").forEach((b) => (b.style.left = b.dataset.w + "%"));
    if (t.querySelector("#lanes")) race();
    [t, ...t.querySelectorAll("pre[data-term]")].filter((n) => n.dataset?.term).forEach(terminal);
  }), { threshold: 0.2 });
  document.querySelectorAll(".rv").forEach((el) => io.observe(el));
  $("#replay")?.addEventListener("click", race);
  document.querySelectorAll(".feature").forEach((f) => f.addEventListener("pointermove", (e) => {
    const r = f.getBoundingClientRect();
    f.style.setProperty("--mx", `${e.clientX - r.left}px`); f.style.setProperty("--my", `${e.clientY - r.top}px`);
  }));
  const here = location.pathname.split("/").pop() || "index.html";
  document.querySelectorAll("nav.top .links a").forEach((a) => a.getAttribute("href") === here && a.classList.add("on"));

  console.log("%c\n   _          _  __\n  /_\\  _ __  (_)/ _|___ _ _ _ _ _  _\n / _ \\| '_ \\ | |  _/ -_) '_| '_| || |\n/_/ \\_\\ .__/ |_|_| \\___|_| |_|  \\_, |\n      |_|                       |__/\n   (\\_/)  slow sloth, fast client  🦀\n   (o.o)  https://buymeacoffee.com/njmsaikat\n", "color:#22d3ee;font-family:monospace");
})();

/* guides: copy buttons on commands, OS tabs (preselects your OS) */
(function () {
  document.querySelectorAll(".cmd").forEach((pre) => {
    const b = document.createElement("button");
    b.className = "copy"; b.type = "button"; b.textContent = "Copy";
    b.onclick = async () => {
      const text = pre.textContent.trim();
      try { await navigator.clipboard.writeText(text); } catch { const t = document.createElement("textarea"); t.value = text; document.body.append(t); t.select(); document.execCommand("copy"); t.remove(); }
      b.textContent = "Copied ✓"; setTimeout(() => (b.textContent = "Copy"), 1500);
    };
    const w = document.createElement("div"); w.className = "cmdwrap";
    pre.before(w); w.append(pre, b);
  });
  const ua = navigator.userAgent, mine = /Windows/.test(ua) ? "windows" : /Mac/.test(ua) ? "mac" : "linux";
  document.querySelectorAll("[data-ostabs]").forEach((group) => {
    const panels = document.querySelectorAll(`.ospanel[data-group="${group.dataset.ostabs}"]`);
    const show = (os) => {
      group.querySelectorAll("button").forEach((b) => b.classList.toggle("on", b.dataset.os === os));
      panels.forEach((p) => p.classList.toggle("on", p.dataset.os === os));
    };
    group.querySelectorAll("button").forEach((b) => (b.onclick = () => show(b.dataset.os)));
    show(group.querySelector(`[data-os="${mine}"]`) ? mine : group.querySelector("button").dataset.os);
  });
})();
