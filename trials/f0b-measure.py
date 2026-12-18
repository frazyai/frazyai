# SPDX-License-Identifier: AGPL-3.0-only
"""F0b: measure the Tauri and SwiftUI trial windows the same way.

Each run launches the app the way a user does (`open`, which activates it; WebKit holds back frames for
an app started in the background) with FRAZY_AUTOPROMPT set (the app sends it once the engine is
ready), reads the timing marks the app writes, samples CPU while the reply streams, then memory at idle
(the app plus, for Tauri, the WebKit helper processes it started; llama-server is reported apart), then
sends SIGTERM and checks that no process is left.

    python3 -I trials/f0b-measure.py [runs]
"""
import os
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
APPS = {
    "tauri": HERE / "screens-tauri/src-tauri/target/release/bundle/macos/Frazy Tauri Trial.app/Contents/MacOS/frazy-screens-tauri",
    "swiftui": HERE / "screens-swiftui/build/Frazy SwiftUI Trial.app/Contents/MacOS/FrazySwiftUI",
}
MARKS = Path(tempfile.gettempdir()) / "frazy-f0b"
PROMPT = "Write about 200 words on why rivers meander."


def pids(pattern):
    out = subprocess.run(["pgrep", "-f", pattern], capture_output=True, text=True).stdout
    return {int(p) for p in out.split()}


def footprint_mib(pid):
    out = subprocess.run(["footprint", str(pid)], capture_output=True, text=True).stdout
    for line in out.splitlines():
        if line.strip().startswith("phys_footprint:"):
            n, unit = line.split()[1:3]
            return float(n) * {"KB": 1 / 1024, "MB": 1, "GB": 1024}.get(unit, 1)
    return 0.0


def cpu_seconds(pid_list):
    if not pid_list:
        return 0.0
    out = subprocess.run(["ps", "-o", "time=", "-p", ",".join(map(str, pid_list))], capture_output=True, text=True).stdout
    total = 0.0
    for t in out.split():
        parts = [float(x) for x in t.split(":")]
        total += sum(v * 60 ** i for i, v in enumerate(reversed(parts)))
    return total


def marks(app):
    f = MARKS / f"{app}.marks"
    d = {}
    if f.exists():
        for line in f.read_text().splitlines():
            parts = line.split()
            if len(parts) == 2 and parts[1].isdigit():  # skip a line the app is still writing
                d.setdefault(parts[0], int(parts[1]))
    return d


def wait_mark(app, name, timeout=60):
    t = time.time()
    while time.time() - t < timeout:
        m = marks(app)
        if name in m:
            return m
        time.sleep(0.01)
    raise TimeoutError(f"{app}: no '{name}' mark")


def run(app, exe):
    (MARKS / f"{app}.marks").unlink(missing_ok=True)
    webkit_before = pids("com.apple.WebKit")
    t0 = int(time.time() * 1000)
    bundle = exe.parents[2]
    subprocess.run(["open", "-n", str(bundle), "--env", f"FRAZY_AUTOPROMPT={PROMPT}"], check=True)
    m = wait_mark(app, "first_token")
    pid = max(pids(str(exe)))
    helpers = sorted(pids("com.apple.WebKit") - webkit_before)
    ui = [pid] + helpers
    c0, w0 = cpu_seconds(ui), time.time()
    time.sleep(1.5)  # the reply is streaming (about 270 tokens at ~140 tok/s)
    stream_cpu = (cpu_seconds(ui) - c0) / (time.time() - w0) * 100
    time.sleep(6)  # reply done; let it settle
    idle_cpu0, iw0 = cpu_seconds(ui), time.time()
    time.sleep(2)
    idle_cpu = (cpu_seconds(ui) - idle_cpu0) / (time.time() - iw0) * 100
    app_mem = footprint_mib(pid)
    helper_mem = sum(footprint_mib(p) for p in helpers)
    server = pids("llama-server")
    server_mem = sum(footprint_mib(p) for p in server)
    os.kill(pid, 15)
    t = time.time()
    while pid in pids(str(exe)) and time.time() - t < 10:
        time.sleep(0.05)
    time.sleep(1.0)
    left = pids("llama-server") | pids("frazy-engine-guard") | (set(helpers) & pids("com.apple.WebKit"))
    return {
        "window_ms": wait_mark(app, "window")["window"] - t0,
        "engine_ready_ms": m["engine_ready"] - t0,
        "first_token_ms": m["first_token"] - m["sent"],
        "stream_cpu_pct": stream_cpu,
        "idle_cpu_pct": idle_cpu,
        "app_mib": app_mem,
        "helpers": len(helpers),
        "helper_mib": helper_mem,
        "ui_total_mib": app_mem + helper_mem,
        "server_mib": server_mem,
        "left": sorted(left),
    }


def main():
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 5
    for app, exe in APPS.items():
        results = []
        for i in range(n):
            results.append(run(app, exe))
            time.sleep(1)
        print(f"== {app} ({n} warm launches)")
        for k in results[0]:
            vals = [r[k] for r in results]
            if k == "left":
                print(f"  {'stray processes':<18} {sum(len(v) for v in vals)}")
            else:
                print(f"  {k:<18} median {statistics.median(vals):8.1f}   min {min(vals):8.1f}   max {max(vals):8.1f}")


if __name__ == "__main__":
    main()
