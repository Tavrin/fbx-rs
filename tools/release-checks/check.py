"""Run one release target per process, retaining its corpus across timed intervals."""
import json
import math
import os
from pathlib import Path
import re
import resource
import subprocess
import sys
import time

target = sys.argv[1]
corpus = Path("seeds") / target
corpus.mkdir(parents=True, exist_ok=True)
report = Path("reports")
out = report / f"{target}.json"
report.mkdir(exist_ok=True)
limit = int(sys.argv[2])
exe = Path("test-bin/x86_64-unknown-linux-gnu/release") / target
data = dict(target=target, source=os.environ["CANDIDATE"], run=os.environ["GITHUB_RUN_ID"],
            seeds=len(list(corpus.iterdir())), max_len=limit, intervals=[], passed=False)
cpu = quiet = executions = max_edges = 0
while cpu < 7200:
    # A worker has a single corpus. Stop when edge coverage has stayed flat
    # for ten CPU minutes, or when the two-hour CPU allowance is consumed.
    seconds = min(605, max(1, math.ceil(7200 - cpu)))
    command = [str(exe), str(corpus), "-print_final_stats=1", f"-max_len={limit}",
               f"-max_total_time={seconds}", *sys.argv[3:]]
    before = resource.getrusage(resource.RUSAGE_CHILDREN)
    log = report / f"{target}.log"
    with log.open("w") as f:
        result = subprocess.run(command, stdout=f, stderr=subprocess.STDOUT)
    after = resource.getrusage(resource.RUSAGE_CHILDREN)
    used = after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime
    text = log.read_text(errors="replace")
    matches = re.findall(r"^#(\d+)\s+\w+\s+cov: (\d+)", text, re.M)
    if result.returncode or not matches or "DONE" not in text:
        print(target, result.returncode, text[-1800:], flush=True)
        raise SystemExit(1)
    first, last = int(matches[0][1]), int(matches[-1][1])
    count = int(matches[-1][0])
    if not count or used < 0.1:
        raise SystemExit("No completed work")
    cpu += used
    executions += count
    quiet = quiet + used if last == first and last <= (max_edges or first) else 0
    max_edges = max(max_edges, last)
    data["intervals"].append(dict(cpu=round(used,3), first=first, last=last, runs=count))
    data.update(cpu=round(cpu,3), flat_cpu=round(quiet,3), executions=executions, coverage=last)
    print(target, data["intervals"][-1], flush=True)
    if cpu >= 7200 or quiet >= 600:
        data.update(stop="flat" if quiet >= 600 else "cap", passed=True)
    out.write_text(json.dumps(data, indent=2) + "\n")
    if data["passed"]:
        break
print("PASS", target, data["stop"], data["cpu"], executions, max_edges, flush=True)
