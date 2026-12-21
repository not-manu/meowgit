import argparse
import datetime
import fcntl
import json
import os
import platform
import pty
import random
import re
import select
import shutil
import signal
import statistics
import struct
import subprocess
import sys
import tempfile
import termios
import threading
import time
from pathlib import Path

import pyte

COLS, ROWS = 160, 50
STEPS = 8
STEP_GAP = 0.25
HOLD = 40
HOLD_GAP = 0.03
NEWEST = 199
SETTLE = 0.5
TIMEOUT = 5
IDLE = 0.005
RESOURCE_RUNS = 3
RESOURCE_WINDOW = 1.5
WAKE = 0.1

LINUX = platform.system() == "Linux"

STRIP = re.compile(rb"\x1b[_P^X].*?\x1b\\|\x1b\].*?(?:\x07|\x1b\\)|\x1b\[[<>=][0-9;:]*[a-zA-Z]|\x1b\[[0-9;:?]*\$[a-z]", re.S)
PARTIAL = re.compile(rb"\x1b(?:[_P^X\]][^\x07]*|\[[0-9;:?<>=$]*)?$", re.S)
REPLIES = [
    (b"\x1b[6n", b"\x1b[1;1R"),
    (b"\x1b[?6n", b"\x1b[?1;1R"),
    (b"\x1b[c", b"\x1b[?62;22c"),
    (b"\x1b[0c", b"\x1b[?62;22c"),
    (b"\x1b[>c", b"\x1b[>0;10;1c"),
    (b"\x1b[?u", b"\x1b[?0u"),
    (b"\x1b]10;?", b"\x1b]10;rgb:cece/cdcd/c3c3\x1b\\"),
    (b"\x1b]11;?", b"\x1b]11;rgb:1010/0f0f/0f0f\x1b\\"),
]

MEOWGIT = {"log": b"3", "next": b"j", "diff": True, "commits": True}
TOOLS = {
    "meowgit": MEOWGIT,
    "release": MEOWGIT,
    "lazygit": {"log": b"4", "next": b"j", "diff": True, "commits": True},
    "gitui": {"diff": True},
    "gitu": {"commits": True},
    "tig": {"args": ["status"], "log_args": [], "log": b"j\r", "next": b"J"},
}

FEATURES = [
    ("files", "opens: changed files", "ms"),
    ("diff", "opens: diff", "ms"),
    ("commits", "opens: commits", "ms"),
    ("first", "first commit", "ms"),
    ("step", "next commit", "ms"),
    ("hold", "after holding j", "ms"),
    ("rss", "peak memory, just opened", "MB"),
    ("browse_rss", "peak memory, browsing commits", "MB"),
    ("cpu", "CPU time, just opened", "ms"),
    ("browse_cpu", "CPU time, browsing commits", "ms"),
]
UNGATED = {"cpu", "browse_cpu"}
LIMITS = {"ms": (1.25, 2), "MB": (1.15, 1)}


class Screen(pyte.Screen):
    def report_device_status(self, *_, **__):
        pass

    def report_device_attributes(self, *_, **__):
        pass

    def select_graphic_rendition(self, *attrs, private=False):
        if not private:
            super().select_graphic_rendition(*attrs)


class Session:
    def __init__(self, argv, repo, env):
        self.chunks, self.parsed, self.rest = [], 0, b""
        self.screen = Screen(COLS, ROWS)
        self.stream = pyte.ByteStream(self.screen)
        self.lines = [""] * ROWS
        self.waits, self.found = {}, {}
        self.memory = None
        if LINUX:
            self.memory = tempfile.NamedTemporaryFile()
            argv = ["/usr/bin/time", "-q", "-f", "%M", "-o", self.memory.name, *argv]
        self.start = self.last = time.perf_counter()
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.chdir(repo)
            fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0))
            os.execve(argv[0], argv, env)
        self.open = True
        self.reader = threading.Thread(target=self.read)
        self.reader.start()

    def read(self):
        while self.open:
            if not select.select([self.fd], [], [], 0.02)[0]:
                continue
            try:
                data = os.read(self.fd, 1 << 16)
            except OSError:
                return
            if not data:
                return
            self.last = time.perf_counter()
            self.chunks.append((self.last, data))
            for query, reply in REPLIES:
                if query in data:
                    os.write(self.fd, reply)

    def expect(self, name, marker, since):
        self.waits[name] = (since, marker)

    def press(self, keys):
        os.write(self.fd, keys)
        return time.perf_counter()

    def parse(self):
        while self.parsed < len(self.chunks):
            at, data = self.chunks[self.parsed]
            self.parsed += 1
            data = STRIP.sub(b"", self.rest + data)
            cut = PARTIAL.search(data)
            self.rest = data[cut.start():] if cut else b""
            self.stream.feed(data[:cut.start()] if cut else data)
            for y in self.screen.dirty:
                if y < ROWS:
                    row = self.screen.buffer[y]
                    self.lines[y] = "".join(row[x].data for x in range(COLS))
            self.screen.dirty.clear()
            for name, (since, marker) in self.waits.items():
                if name not in self.found and at >= since and any(marker in line for line in self.lines):
                    self.found[name] = (at - since) * 1000

    def settle(self):
        deadline = time.perf_counter() + TIMEOUT
        while time.perf_counter() < deadline:
            time.sleep(IDLE)
            if time.perf_counter() - self.last < IDLE:
                continue
            self.parse()
            if len(self.found) == len(self.waits):
                return

    def tool(self):
        children = Path(f"/proc/{self.pid}/task/{self.pid}/children")
        found = children.read_text().split() if LINUX else []
        return int(found[0]) if found else self.pid

    def close(self):
        tool = self.tool()
        os.kill(tool, signal.SIGTERM)
        deadline = time.perf_counter() + 1
        while True:
            pid, _, usage = os.wait4(self.pid, os.WNOHANG)
            if pid:
                break
            if time.perf_counter() > deadline:
                os.kill(tool, signal.SIGKILL)
                _, _, usage = os.wait4(self.pid, 0)
                break
            time.sleep(0.002)
        self.open = False
        self.reader.join()
        os.close(self.fd)
        self.parse()
        try:
            os.killpg(self.pid, signal.SIGKILL)
        except (ProcessLookupError, PermissionError):
            pass
        rss = int(self.memory.read()) * 1024 if self.memory else usage.ru_maxrss
        return {"rss": rss / 1e6, "cpu": (usage.ru_utime + usage.ru_stime) * 1000}


def sleep_until(moment):
    time.sleep(max(0, moment - time.perf_counter()))


def keep_cpu_awake_until(moment):
    while time.perf_counter() < moment:
        pass


def startup(path, spec, repo, env, full):
    keep_cpu_awake_until(time.perf_counter() + WAKE)
    s = Session([path, *spec.get("args", [])], repo, env)
    s.expect("files", "README.md", s.start)
    if spec.get("diff"):
        s.expect("diff", "bench-dirty-diff", s.start)
    if spec.get("commits"):
        s.expect("commits", f"step {NEWEST}", s.start)
    s.settle()
    if full:
        sleep_until(s.start + RESOURCE_WINDOW)
    usage = s.close()
    return s, usage if full else {}


def scroll(path, spec, repo, env, full):
    s = Session([path, *spec.get("log_args", [])], repo, env)
    s.expect("list", f"step {NEWEST}", s.start)
    s.settle()
    keep_cpu_awake_until(time.perf_counter() + SETTLE)
    s.expect("first", f"bench-diff-{NEWEST}", s.press(spec["log"]))
    s.settle()
    keep_cpu_awake_until(time.perf_counter() + SETTLE)
    for i in range(1, STEPS + 1):
        sent = s.press(spec["next"])
        s.expect(f"step{i}", f"bench-diff-{NEWEST - i}", sent)
        s.settle()
        keep_cpu_awake_until(sent + STEP_GAP)
    for _ in range(HOLD):
        last = s.press(spec["next"])
        time.sleep(HOLD_GAP)
    s.expect("hold", f"bench-diff-{NEWEST - STEPS - HOLD}", last)
    s.settle()
    return s, {f"browse_{key}": value for key, value in s.close().items()}


def environment(work):
    home = work / "home"
    shutil.rmtree(home, ignore_errors=True)
    config = home / ".config"
    (config / "lazygit").mkdir(parents=True)
    (config / "lazygit" / "config.yml").write_text("disableStartupPopups: true\nupdate:\n  method: never\n")
    return {
        "HOME": str(home),
        "XDG_CONFIG_HOME": str(config),
        "PATH": os.environ["PATH"],
        "TERM": "xterm-256color",
        "COLORTERM": "truecolor",
        "LANG": "en_US.UTF-8",
        "GIT_CONFIG_NOSYSTEM": "1",
    }


def measure(paths, args):
    env = environment(args.work)
    samples, missed = {}, {}
    for repo in sorted(p for p in (args.work / "repos").iterdir() if p.is_dir()):
        into = samples.setdefault(repo.name, {name: {} for name in paths})
        for kind, rounds in ((startup, args.runs + 1), (scroll, args.scrolls)):
            for n in range(rounds):
                warmup = kind is startup and n == 0
                order = [name for name in paths if kind is startup or "log" in TOOLS[name]]
                random.shuffle(order)
                for name in order:
                    session, usage = kind(paths[name], TOOLS[name], repo, env, 0 < n <= RESOURCE_RUNS)
                    if args.debug and n == 0:
                        print(f"=== {repo.name} {kind.__name__} {name} {session.found}\n" + "\n".join(session.lines))
                    if warmup:
                        continue
                    for wait in session.waits:
                        key = "step" if wait.startswith("step") else wait
                        if wait in session.found:
                            into[name].setdefault(key, []).append(session.found[wait])
                        else:
                            tag = f"{repo.name} {name} {key}"
                            missed[tag] = missed.get(tag, 0) + 1
                    for key, value in usage.items():
                        into[name].setdefault(key, []).append(value)
    medians = {
        repo: {name: {key: statistics.median(v) for key, v in found.items()} for name, found in tools.items()}
        for repo, tools in samples.items()
    }
    return samples, medians, missed


def title(work, repo):
    count = subprocess.check_output(["git", "-C", work / "repos" / repo, "rev-list", "--count", "HEAD"], text=True)
    return f"{repo} repo, {int(count):,} commits"


def row(cells):
    return "| " + " | ".join(cells) + " |"


def cell(value, unit):
    return "n/a" if value is None else f"{value:.1f} {unit}" if value < 10 else f"{value:.0f} {unit}"


def table(tools, versions):
    lines = [row(["", *(f"{name} {versions[name]}" for name in tools)]), "|---|" + "--:|" * len(tools)]
    for key, label, unit in FEATURES:
        best = min((found[key] for found in tools.values() if key in found), default=None)
        cells = [cell(found.get(key), unit) for found in tools.values()]
        lines.append(row([label, *(f"**{c}**" if best is not None and c == cell(best, unit) else c for c in cells)]))
    return "\n".join(lines)


def slower(tools):
    out = set()
    for key, _, unit in FEATURES:
        new, old = tools["meowgit"].get(key), tools["release"].get(key)
        ratio, least = LIMITS[unit]
        if key not in UNGATED and new and old and new > old * ratio and new - old >= least:
            out.add(key)
    return out


def comparison(tools, versions, bad):
    lines = [row(["", "this code", versions["release"], "change"]), "|---|--:|--:|--:|"]
    for key, label, unit in FEATURES:
        new, old = tools["meowgit"].get(key), tools["release"].get(key)
        change = f"{(new / old - 1) * 100:+.0f}%" if new and old else ""
        lines.append(row([label, cell(new, unit), cell(old, unit), f"**{change} worse**" if key in bad else change]))
    return "\n".join(lines)


def check(paths, versions, args):
    _, medians, missed = measure(paths, args)
    bad = {repo: slower(tools) for repo, tools in medians.items()}
    if any(bad.values()):
        print("\nlooks worse, measuring again to be sure", file=sys.stderr)
        _, medians, missed = measure(paths, args)
        bad = {repo: keys & slower(medians[repo]) for repo, keys in bad.items()}
    for repo, tools in medians.items():
        print(f"\n#### {title(args.work, repo)}\n\n{comparison(tools, versions, bad[repo])}")
    broken = [tag for tag in missed if " meowgit " in tag]
    if broken:
        print(f"\nnever appeared: {', '.join(broken)}")
    failed = any(bad.values()) or bool(broken)
    print(f"\n{'Worse than' if failed else 'No worse than'} {versions['release']}.")
    return failed


def machine():
    if LINUX:
        cpu = re.search(r"^model name\s*: (.*)$", Path("/proc/cpuinfo").read_text(), re.M).group(1)
        return f"Linux, {cpu}, {os.cpu_count()} cores"
    cpu = subprocess.check_output(["sysctl", "-n", "machdep.cpu.brand_string"], text=True).strip()
    return f"macOS {platform.mac_ver()[0]}, {cpu}, {os.cpu_count()} cores"


def update_readme(path, tables):
    results = f"{datetime.date.today():%B %-d, %Y}, {machine()}.\n{tables}"
    text = path.read_text()
    start, end = (text.index(mark) for mark in ("<!-- results -->", "<!-- /results -->"))
    path.write_text(f"{text[:start]}<!-- results -->\n{results}\n{text[end:]}")


def publish(out, tables, medians, versions):
    out.mkdir(parents=True, exist_ok=True)
    root = Path(__file__).parent
    commit = subprocess.check_output(["git", "-C", root, "rev-parse", "HEAD"], text=True).strip()
    entry = {
        "date": datetime.date.today().isoformat(),
        "commit": commit,
        "machine": machine(),
        "versions": versions,
        "medians": medians,
    }
    history = out / "history.jsonl"
    with history.open("a") as f:
        f.write(json.dumps(entry) + "\n")
    past = [json.loads(line) for line in history.read_text().splitlines()][-30:]
    trend = []
    for repo in medians:
        keys = [f for f in FEATURES if f[0] not in UNGATED]
        trend += [f"\n#### {repo}\n", row(["", "version", *(label for _, label, _ in keys)]), "|---|---|" + "--:|" * len(keys)]
        for run in reversed(past):
            found = run["medians"].get(repo, {}).get("meowgit", {})
            trend.append(row([run["date"], f"{run['versions']['meowgit']} ({run['commit'][:7]})", *(cell(found.get(k), u) for k, _, u in keys)]))
    (out / "README.md").write_text(
        f"### Benchmark results\n\n{entry['date']}, commit {commit[:7]}, on {entry['machine']}.\n\n"
        "[How it's measured](https://github.com/not-manu/meowgit/blob/main/bench/README.md)\n"
        + tables
        + "\n\n### meowgit over time\n\nRuns can land on different machines, so small changes are noise.\n"
        + "\n".join(trend)
        + "\n"
    )


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--tool", action="append", required=True, help="name@version=path")
    parser.add_argument("--runs", type=int, default=20)
    parser.add_argument("--scrolls", type=int, default=5)
    parser.add_argument("--publish", type=Path)
    parser.add_argument("--readme", type=Path)
    parser.add_argument("--debug", action="store_true")
    args = parser.parse_args()
    sys.setswitchinterval(0.0001)

    paths, versions = {}, {}
    for tool in args.tool:
        label, path = tool.split("=", 1)
        name, versions[name] = label.split("@", 1)
        paths[name] = path

    if "release" in paths:
        sys.exit(check(paths, versions, args))

    samples, medians, missed = measure(paths, args)
    tables = "".join(f"\n#### {title(args.work, repo)}\n\n{table(tools, versions)}\n" for repo, tools in medians.items())
    tables += "\nProgram size: " + ", ".join(f"{n} {os.path.getsize(p) / 1e6:.1f} MB" for n, p in paths.items()) + ".\n"
    print(tables)
    if missed:
        print(f"\nnever appeared: {missed}")
    (args.work / "results.json").write_text(json.dumps({"versions": versions, "results": samples, "missed": missed}, indent=2))
    if args.readme:
        update_readme(args.readme, tables)
    if args.publish:
        publish(args.publish, tables, medians, versions)


if __name__ == "__main__":
    main()
