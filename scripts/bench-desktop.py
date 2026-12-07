#!/usr/bin/env python3
"""Compare desktop API clients on the same machine (Linux, X11 or XWayland).

  python3 scripts/bench-desktop.py "Apiferry" ./Apiferry.AppImage
  python3 scripts/bench-desktop.py "Postman"  snap run postman
  python3 scripts/bench-desktop.py "Insomnia" ./Insomnia.AppImage

For each of RUNS cold-ish launches it records:
  window   - launch -> first top-level window whose title contains the name
  ready    - launch -> the window exists and the whole process tree has settled
             (average CPU under SETTLE of one core over the next 1.5 s; Electron apps
             never drop to zero, so the bar is "settled", not "silent")
  idle mem - total PSS of the process tree after IDLE_S seconds of idling
             (PSS splits shared pages fairly, so shared libraries are not double-counted)
  peak RSS - largest summed RSS seen during the run (an upper bound)
The app is closed after each run. Use the same account state / empty workspace for every
app, close other heavy programs, and keep the machine on AC power.
Only the Python standard library and `xwininfo` are used.
"""
import os, signal, subprocess, sys, time, statistics

RUNS = int(os.environ.get("RUNS", "3"))
IDLE_S = int(os.environ.get("IDLE_S", "30"))
SETTLE = float(os.environ.get("SETTLE", "0.10"))  # cores
POLL = 0.25  # seconds; light polling so the measurer doesn't skew the result
TIMEOUT_S = 90
TICK = os.sysconf("SC_CLK_TCK")


def children_map():
    kids = {}
    for p in os.listdir("/proc"):
        if not p.isdigit():
            continue
        try:
            with open(f"/proc/{p}/stat") as f:
                fields = f.read().rsplit(")", 1)[1].split()
            kids.setdefault(int(fields[1]), []).append(int(p))
        except OSError:
            pass
    return kids


def tree(root):
    kids, out, stack = children_map(), [], [root]
    while stack:
        p = stack.pop()
        out.append(p)
        stack.extend(kids.get(p, []))
    return out


def rollup(pid, key):
    try:
        with open(f"/proc/{pid}/smaps_rollup") as f:
            for line in f:
                if line.startswith(key + ":"):
                    return int(line.split()[1])  # kB
    except OSError:
        pass
    return 0


def cpu_ticks(pids):
    t = 0
    for p in pids:
        try:
            with open(f"/proc/{p}/stat") as f:
                fields = f.read().rsplit(")", 1)[1].split()
            t += int(fields[11]) + int(fields[12])
        except OSError:
            pass
    return t


def has_window(name):
    try:
        out = subprocess.run(["xwininfo", "-root", "-tree"], capture_output=True, text=True, timeout=5).stdout
    except Exception:
        return False
    name = name.lower()
    return any(name in line.lower() and "has no name" not in line for line in out.splitlines())


def run_once(name, cmd):
    env = dict(os.environ)
    env.setdefault("GDK_BACKEND", "x11")  # Tauri/GTK apps: make the window visible to xwininfo
    t0 = time.monotonic()
    proc = subprocess.Popen(cmd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
    window = ready = None
    peak_rss = 0
    samples = []  # (seconds since launch, cores busy over the last poll)
    last_cpu, last_t = 0, t0
    while time.monotonic() - t0 < TIMEOUT_S:
        time.sleep(POLL if window is not None else 0.1)
        now = time.monotonic()
        pids = tree(proc.pid)
        peak_rss = max(peak_rss, sum(rollup(p, "Rss") for p in pids))
        if window is None and has_window(name):
            window = now - t0
        cpu = cpu_ticks(pids)
        samples.append((last_t - t0, (cpu - last_cpu) / TICK / max(now - last_t, 1e-3)))
        last_cpu, last_t = cpu, now
        if window is not None:
            # earliest moment after the window appeared where the next 1.5 s average under SETTLE
            for i, (ts, _) in enumerate(samples):
                if ts < window - 0.1:
                    continue
                win = [b for (u, b) in samples[i:] if u < ts + 1.5]
                if samples[-1][0] >= ts + 1.5 and win and sum(win) / len(win) < SETTLE:
                    ready = ts
                    break
        if ready is not None:
            break
    # idle CPU: how much the app burns while you are not touching it (laptop battery, fans)
    pids = tree(proc.pid)
    c0, i0 = cpu_ticks(pids), time.monotonic()
    time.sleep(IDLE_S)
    pids = tree(proc.pid)
    idle_cpu = (cpu_ticks(pids) - c0) / TICK / max(time.monotonic() - i0, 1e-3) * 100  # % of one core
    idle_pss = sum(rollup(p, "Pss") for p in pids)
    peak_rss = max(peak_rss, sum(rollup(p, "Rss") for p in pids))
    nproc = len(pids)
    try:
        os.killpg(proc.pid, signal.SIGTERM)
        proc.wait(10)
    except Exception:
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except Exception:
            pass
    for p in pids:  # snap / zygote helpers that left the group
        try:
            os.kill(p, signal.SIGKILL)
        except OSError:
            pass
    time.sleep(3)
    with open(os.environ.get("BENCH_LOG", "/dev/null"), "a") as log:
        import json
        log.write(json.dumps({"app": name, "window": window, "ready": ready, "idle_pss_mb": idle_pss / 1024,
                              "peak_rss_mb": peak_rss / 1024, "processes": nproc, "idle_cpu_pct": idle_cpu, "settle": SETTLE, "idle_s": IDLE_S}) + "\n")
    return window, ready, idle_pss / 1024, peak_rss / 1024, nproc, idle_cpu


def main():
    if len(sys.argv) < 3:
        print(__doc__)
        sys.exit(1)
    name, cmd = sys.argv[1], sys.argv[2:]
    rows = []
    for i in range(RUNS):
        r = run_once(name, cmd)
        rows.append(r)
        w, rd, pss, rss, n, ic = r
        print(f"run {i + 1}: window {w and f'{w:.2f}s'}  ready {rd and f'{rd:.2f}s'}  idle PSS {pss:.0f} MB  peak RSS {rss:.0f} MB  processes {n}  idle CPU {ic:.1f}%", flush=True)

    def med(xs):
        xs = [x for x in xs if x is not None]
        return statistics.median(xs) if xs else None

    w, rd = med(r[0] for r in rows), med(r[1] for r in rows)
    print(f"\n{name} (median of {RUNS}): window {w and f'{w:.2f}s'}, ready {rd and f'{rd:.2f}s'}, "
          f"idle memory {med(r[2] for r in rows):.0f} MB PSS, peak {med(r[3] for r in rows):.0f} MB RSS, "
          f"{med(r[4] for r in rows):.0f} processes, idle CPU {med(r[5] for r in rows):.1f}% of a core")


if __name__ == "__main__":
    main()
