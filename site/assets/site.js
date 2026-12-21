/* Shared page behaviour.
   The HTML already has the final layout with a dash where a number goes; this file fills the numbers in from
   window.RESULTS (assets/data.js), so nothing moves when it runs. Animations are one-shot replays that run when
   their block scrolls into view and then stop: the page idles at ~0% CPU. With prefers-reduced-motion none run. */
(function () {
  const D = document, R = window.RESULTS;
  const $ = (s, r = D) => r.querySelector(s), $$ = (s, r = D) => [...r.querySelectorAll(s)];
  const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
  let race = () => {};

  if (R) {
    const us = R.apps.find((a) => a.us), others = R.apps.filter((a) => !a.us);
    const app = (name) => R.apps.find((a) => a.name === name);
    const fmt = (v, d = 0) => (v == null ? "—" : typeof v === "string" ? v : Number(v).toLocaleString("en-US", { minimumFractionDigits: d, maximumFractionDigits: d }));
    const best = (k) => { const v = others.map((a) => a[k]).filter((x) => x != null); return v.length ? Math.min(...v) : null; };
    /** How many times better Apiferry is than `vs` (default: the best of the others, so we never overstate). */
    const times = (k, vs) => { const o = vs ? vs[k] : best(k); return us[k] && o ? o / us[k] : null; };
    const whole = (r) => r >= 9.95;
    const x = (r) => (r == null ? "—" : whole(r) ? Math.round(r) + "×" : r.toFixed(1) + "×");
    /** A value as a share of the largest one for that metric, 0..1 (a sliver at least, so tiny values still show). */
    const share = (k, a) => (a && a[k] ? Math.max(a[k] / Math.max(...R.apps.map((b) => b[k] || 0)), 0.012) : 0);
    /** Make `host` hold one child per item (cloning its first child as the template), then fill each. */
    const each = (host, list, fill) => {
      const kids = host.children;
      while (kids.length > list.length && kids.length > 1) host.lastElementChild.remove();
      while (kids.length < list.length) host.append(kids[0].cloneNode(true));
      list.forEach((item, i) => fill(kids[i], item));
    };
    const put = (el, f, text) => ($(`[data-f=${f}]`, el).textContent = text);
    /** Remember what a readout counts up to; the count itself runs when it scrolls into view. */
    const counts = (el, to, dec, unit) => (el._n = [to, dec, unit, el.textContent]);
    /** Take a line out of a terminal, with its line break. */
    const cut = (el) => { const n = el.nextSibling; if (n && n.nodeType === 3) n.data = n.data.slice(1); el.remove(); };

    /* The pages have a row for every app we compare; drop the rows of any app data.js doesn't list,
       and sections whose data isn't there (data-need="breakdown"). */
    $$("[data-app]").forEach((el) => app(el.dataset.app) || el.remove());
    $$("[data-need]").forEach((el) => (R[el.dataset.need] || []).length || el.remove());
    /* [data-vers] → "Apiferry 0.2.0 · Postman 11.71.7 · …"; [data-best="disk"] → the best of the others by that metric */
    $$("[data-vers]").forEach((el) => (el.textContent = R.apps.map((a) => `${a.name} ${a.version || ""}`.trim()).join(" · ")));
    $$("[data-best]").forEach((el) => {
      const k = el.dataset.best, o = others.filter((a) => a[k] != null).sort((a, b) => a[k] - b[k])[0];
      if (o) el.textContent = o.name;
    });
    /* [data-r="key"] → a top-level value of data.js (e.g. wasmKB) */
    $$("[data-r]").forEach((el) => (el.textContent = fmt(R[el.dataset.r])));

    /* [data-x="metric"] or [data-x="metric:Postman"] → "3.1×" */
    $$("[data-x]").forEach((el) => {
      const [k, n] = el.dataset.x.split(":"), r = times(k, n && app(n));
      /* Apiferry measured 0 (idle CPU): no ratio exists, so the host's data-zero says it plainly */
      const host = us[k] === 0 && el.closest("[data-zero]");
      if (host) { host.innerHTML = host.dataset.zero; return; }
      el.textContent = x(r);
      if (r != null) counts(el, r, whole(r) ? 0 : 1, "×");
    });
    /* [data-v="metric:App:decimals"] → the raw value */
    $$("[data-v]").forEach((el) => { const [k, n, d] = el.dataset.v.split(":"); el.textContent = fmt((n ? app(n) : us)?.[k], +d || 0); });
    /* [data-sq="metric:App"] → --q, a square's side, so its AREA is the value (honest for sizes this far apart) */
    $$("[data-sq]").forEach((el) => { const [k, n] = el.dataset.sq.split(":"), a = app(n), m = Math.max(...R.apps.map((b) => b[k] || 0)); el.style.setProperty("--q", a && a[k] && m ? Math.sqrt(a[k] / m) : 0); });
    /* [data-w="metric:App"] → --w, the bar length */
    $$("[data-w]").forEach((el) => { const [k, n] = el.dataset.w.split(":"); el.style.setProperty("--w", share(k, app(n))); });

    /* bar charts: drop a card nobody has a number for, and the "× less" line when there is nothing to compare */
    $$(".chart[data-k]").forEach((c) => {
      const k = c.dataset.k;
      if (!R.apps.some((a) => a[k] != null)) c.remove(); else if (times(k) == null) $(".x", c).remove();
    });

    /* hero terminal: one row per app and metric, then the summary */
    $$("[data-all]").forEach((el) => R.apps.every((a) => a[el.dataset.all] != null) || el.remove());
    $$("[data-row]").forEach((el) => {
      const [k, n, unit, d] = el.dataset.row.split(":"), a = app(n);
      if (a?.[k] == null) return cut(el);
      el.firstChild.data = `  ${n.toLowerCase().padEnd(9)} ${(a[k].toFixed(+d) + " " + unit).padStart(8)}  `;
      el.lastChild.style.setProperty("--w", share(k, a));
    });
    $$("[data-sum]").forEach((el) => {
      const [k, word] = el.dataset.sum.split(":"), r = times(k);
      if (r == null) cut(el); else el.firstChild.data = `  ✓ ${x(r).padStart(4)} ${word}`;
    });

    /* server stats */
    const stats = $("#stats");
    if (stats && R.server) each(stats, R.server, (el, [v, unit, label]) => {
      put(el, "v", v); put(el, "u", unit); put(el, "k", label);
      counts($("[data-f=v]", el), +v, (String(v).split(".")[1] || "").length, "");
    });

    /* memory breakdown */
    const bd = $("#breakdown");
    if (bd && R.breakdown) {
      const total = R.breakdown.reduce((s, [, v]) => s + v, 0);
      each(bd, R.breakdown, (el, [label, v]) => {
        el.classList.toggle("us", /Apiferry/.test(label));
        put(el, "k", label); put(el, "v", v);
        el.style.setProperty("--w", v / total);
      });
    }
    $$("[data-machine]").forEach((el) => (el.textContent = `${R.date} · ${R.machine} · median of ${R.runs} launches`));

    /* cold-start race: the lanes show the result; race() replays it at real speed */
    const lanes = $("#lanes");
    if (lanes) {
      const apps = R.apps.filter((a) => a.ready != null).sort((a, b) => a.ready - b.ready);
      if (!apps.length) lanes.innerHTML = '<p class="small">Timing runs are being redone on a quiet machine.</p>';
      else {
        const max = Math.max(...apps.map((a) => a.ready)), clock = $("#clock"), box = lanes.closest(".term");
        const secs = (a) => `${fmt(a.ready, 1)} s`;
        lanes.style.setProperty("--s", max);
        each(lanes, apps, (el, a) => {
          el.className = "lane done" + (a.us ? " us" : "");
          put(el, "n", a.name); put(el, "ver", a.version); put(el, "t", secs(a));
          el.style.setProperty("--w", a.ready / max);
        });
        clock.textContent = `${max.toFixed(2)} s`;
        const rows = [...lanes.children];
        let raf;
        race = () => {
          cancelAnimationFrame(raf);
          rows.forEach((el) => { el.classList.remove("done"); put(el, "t", "…"); });
          box.classList.add("busy");
          const t0 = performance.now();
          const tick = (now) => {
            const t = (now - t0) / 1000;
            clock.textContent = `${Math.min(t, max).toFixed(2)} s`;
            rows.forEach((el, i) => {
              const a = apps[i];
              $(".fill", el).style.transform = `scaleX(${Math.min(t, a.ready) / max})`;
              if (t >= a.ready && !el.classList.contains("done")) { el.classList.add("done"); put(el, "t", secs(a)); }
            });
            if (t < max) raf = requestAnimationFrame(tick); else box.classList.remove("busy");
          };
          raf = requestAnimationFrame(tick);
        };
        $("#replay").onclick = () => calm || race();
      }
    }
  }

  /* count-up: only the standalone readouts marked data-cu, never a number inside a sentence (that would re-wrap it) */
  function count(el) {
    if (!el._n) return;
    const [to, dec, unit, final] = el._n, t0 = performance.now();
    const step = (now) => {
      const p = Math.min((now - t0) / 1200, 1);
      el.textContent = p < 1 ? (to * (1 - Math.pow(1 - p, 3))).toFixed(dec) + unit : final;
      if (p < 1) requestAnimationFrame(step);
    };
    step(t0);
  }

  /* Terminal typing. The <pre data-term> already holds every line, so its box has its final size at every width.
     Typing only reveals that text: lines not reached yet are hidden but keep their space, and the current line is
     split into a shown head and a hidden tail. Each tick moves a few characters from the tail to the head, so
     nothing but that one line is touched and the box cannot grow, shrink or re-wrap. */
  function type(pre) {
    const lines = $$(".l", pre), caret = $(".caret", pre), box = pre.closest(".term");
    const texts = lines.map((l) => l.firstChild), full = texts.map((t) => t.data);
    let i = 0, j = 0, tail;
    pre.classList.add("typing"); box.classList.add("busy");
    lines.forEach((l) => l.classList.add("w"));
    const tick = () => {
      if (i === lines.length) { pre.classList.remove("typing"); box.classList.remove("busy"); return; }
      const l = lines[i], s = full[i], cmd = l.classList.contains("p");
      if (!j) {
        l.classList.remove("w");
        tail = D.createElement("span"); tail.className = "un"; tail.textContent = s;
        texts[i].data = ""; texts[i].after(caret, tail);
      }
      j = Math.min(s.length, j + (cmd ? 1 : 6));
      texts[i].data = s.slice(0, j); tail.firstChild.data = s.slice(j);
      if (j < s.length) return setTimeout(tick, cmd ? 34 : 10);
      tail.remove(); l.classList.add("d"); i++; j = 0;
      setTimeout(tick, i === lines.length ? 0 : cmd ? 320 : 70);
    };
    tick();
  }

  /* reveal-on-scroll drives every one-shot animation. Blocks are visible by default (no script, no problem);
     only the ones below the fold are hidden, off screen, until they scroll in. */
  const show = (t) => {
    t.classList.remove("pre"); t.classList.add("in");
    if (calm) return;
    $$("[data-cu]", t).forEach(count);
    if (t.contains($("#lanes"))) race();
    $$("pre[data-term]", t).forEach(type);
  };
  const blocks = $$(".rv, .hero2");
  if (calm || !("IntersectionObserver" in window)) blocks.forEach(show);
  else {
    const io = new IntersectionObserver((es) => es.forEach((e) => { if (e.isIntersecting) { io.unobserve(e.target); show(e.target); } }), { rootMargin: "0px 0px -8% 0px" });
    const vh = innerHeight, at = blocks.map((t) => t.getBoundingClientRect());
    blocks.forEach((t, i) => {
      if (at[i].top < vh && at[i].bottom > 0) return show(t);
      if (at[i].top >= vh) t.classList.add("pre");
      io.observe(t);
    });
  }

  /* phone menu */
  const burger = $(".burger"), links = $("#nav-links");
  const menu = (open) => { links.classList.toggle("open", open); burger.setAttribute("aria-expanded", open); };
  burger.onclick = () => menu(!links.classList.contains("open"));
  D.addEventListener("keydown", (e) => e.key === "Escape" && menu(false));
  D.addEventListener("click", (e) => e.target.closest("nav.top") || menu(false));

  /* guides: a copy button on every command; OS tabs are plain radio buttons, we only preselect your OS */
  $$(".cmdw").forEach((w) => {
    const b = D.createElement("button"), pre = $("pre", w);
    b.className = "copy"; b.type = "button"; b.textContent = "copy"; b.setAttribute("aria-label", "Copy command");
    b.onclick = async () => {
      const text = pre.textContent.trim();
      let ok = true;
      try { await navigator.clipboard.writeText(text); } catch {
        const t = D.createElement("textarea"); t.value = text; D.body.append(t); t.select();
        try { ok = D.execCommand("copy"); } catch { ok = false; }
        t.remove();
      }
      if (!ok) return getSelection().selectAllChildren(pre);
      b.textContent = "copied"; b.classList.add("ok");
      setTimeout(() => { b.textContent = "copy"; b.classList.remove("ok"); }, 1500);
    };
    w.append(b);
  });
  /* animations: only while on screen, so a background tab or a scrolled-away section costs no CPU */
  if ("IntersectionObserver" in window) {
    const io = new IntersectionObserver((es) => es.forEach((e) => e.target.classList.toggle("live", e.isIntersecting)));
    $$("[data-anim]").forEach((el) => io.observe(el));
  } else $$("[data-anim]").forEach((el) => el.classList.add("live"));

  const ua = navigator.userAgent, mine = /Windows/.test(ua) ? "windows" : /Mac/.test(ua) ? "mac" : "linux";
  $$(`input.os[data-os="${mine}"]`).forEach((i) => (i.checked = true));
  // download buttons: highlight the visitor's OS and show only its extra links
  $$(".dls").forEach((d) => { d.classList.add("js"); $$(`[data-os="${mine}"]`, d).forEach((e) => e.classList.add("mine")); });
  // the home page's main button downloads the desktop app for this OS (without script: the install guide)
  const main = $("#dl-main"), pick = $(`.dl[data-os="${mine}"]`);
  if (main && pick) { main.href = pick.href; main.setAttribute("download", ""); main.textContent = $("b", pick).textContent; }
  // a link to a closed <details> (install.html#mac-open) opens it, so the reader lands on the answer
  const opened = location.hash.length > 1 && document.getElementById(location.hash.slice(1));
  if (opened && opened.tagName === "DETAILS") { opened.open = true; opened.scrollIntoView(); }

  console.log("%c\n   _          _  __\n  /_\\  _ __  (_)/ _|___ _ _ _ _ _  _\n / _ \\| '_ \\ | |  _/ -_) '_| '_| || |\n/_/ \\_\\ .__/ |_|_| \\___|_| |_|  \\_, |\n      |_|                       |__/\n   (\\_/)  slow sloth, fast client (native Rust)\n   (o.o)  https://buymeacoffee.com/njmsaikat\n", "color:#22d3ee;font-family:monospace");
})();
