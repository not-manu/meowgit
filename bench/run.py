import argparse
import fcntl
import json
import os
import pty
import random
import re
import select
import shutil
import signal
import statistics
import struct
import subprocess
import termios
import time
from pathlib import Path

import pyte

COLS, ROWS = 160, 50
STEPS = 8
STEP_GAP = 0.6
HOLD = 40
HOLD_GAP = 0.03
NEWEST = 199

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

TOOLS = {
    "meowgit": {"log": b"3", "next": b"j", "diff": True, "commits": True},
    "lazygit": {"log": b"4", "next": b"j", "diff": True, "commits": True},
    "gitui": {"diff": True},
    "gitu": {"diff": False, "commits": True},
    "tig": {"args": ["status"], "log_args": [], "log": b"j\r", "next": b"J", "diff": False},
}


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
        self.chunks = []
        self.start = time.perf_counter()
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.chdir(repo)
            fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0))
            os.execve(argv[0], argv, env)

    def pump(self, seconds):
        end = time.perf_counter() + seconds
        while (left := end - time.perf_counter()) > 0:
            if not select.select([self.fd], [], [], left)[0]:
                return
            try:
                data = os.read(self.fd, 1 << 16)
            except OSError:
                return
            self.chunks.append((time.perf_counter(), data))
            for query, reply in REPLIES:
                if query in data:
                    os.write(self.fd, reply)

    def send(self, keys):
        os.write(self.fd, keys)
        return time.perf_counter()

    def close(self):
        os.kill(self.pid, signal.SIGTERM)
        deadline = time.perf_counter() + 1
        while True:
            pid, _, usage = os.wait4(self.pid, os.WNOHANG)
            if pid:
                break
            if time.perf_counter() > deadline:
                os.kill(self.pid, signal.SIGKILL)
                _, _, usage = os.wait4(self.pid, 0)
                break
            self.pump(0.01)
        os.close(self.fd)
        unit = 1 if os.uname().sysname == "Darwin" else 1024
        return {"rss": usage.ru_maxrss * unit / 1e6, "cpu": (usage.ru_utime + usage.ru_stime) * 1000}

    def seen(self, waits):
        screen = Screen(COLS, ROWS)
        stream = pyte.ByteStream(screen)
        found, rest = {}, b""
        for at, data in self.chunks:
            data = STRIP.sub(b"", rest + data)
            cut = PARTIAL.search(data)
            rest = data[cut.start():] if cut else b""
            stream.feed(data[:cut.start()] if cut else data)
            text = "\n".join(screen.display)
            for name, (since, marker) in waits.items():
                if name not in found and at >= since and marker in text:
                    found[name] = (at - since) * 1000
        self.screen = "\n".join(screen.display)
        return found


def startup(tool, spec, repo, env):
    s = Session([tool, *spec.get("args", [])], repo, env)
    s.pump(1.5)
    waits = {"files": (s.start, "README.md")}
    if spec["diff"]:
        waits["diff"] = (s.start, "bench-dirty-diff")
    if spec.get("commits"):
        waits["commits"] = (s.start, f"step {NEWEST}")
    usage = s.close()
    return s, waits, usage


def scroll(tool, spec, repo, env):
    s = Session([tool, *spec.get("log_args", [])], repo, env)
    s.pump(1.5)
    waits = {}
    waits["first"] = (s.send(spec["log"]), f"bench-diff-{NEWEST}")
    s.pump(1.5)
    for i in range(1, STEPS + 1):
        waits[f"step{i}"] = (s.send(spec["next"]), f"bench-diff-{NEWEST - i}")
        s.pump(STEP_GAP)
    for _ in range(HOLD):
        last = s.send(spec["next"])
        s.pump(HOLD_GAP)
    waits["hold"] = (last, f"bench-diff-{NEWEST - STEPS - HOLD}")
    s.pump(1.5)
    return s, waits, s.close()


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


def version(path, name):
    if name == "meowgit":
        manifest = (Path(__file__).parent.parent / "Cargo.toml").read_text()
        return re.search(r'^version = "(.*)"', manifest, re.M).group(1)
    out = subprocess.run([path, "--version"], capture_output=True, text=True, stdin=subprocess.DEVNULL).stdout
    return re.search(r"(?<!git )(?:, version=|gitui |gitu v?|tig version )([\w.-]+)", out).group(1)


def cell(values, unit):
    if not values:
        return "n/a"
    return f"{statistics.median(values):.0f} {unit}"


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


def table(tools, versions):
    names = list(versions)
    lines = [
        "| | " + " | ".join(f"{name} {versions[name]}" for name in names) + " |",
        "|---|" + "--:|" * len(names),
    ]
    for key, title, unit in FEATURES:
        lines.append(f"| {title} | " + " | ".join(cell(tools[name].get(key), unit) for name in names) + " |")
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--tool", action="append", required=True)
    parser.add_argument("--runs", type=int, default=20)
    parser.add_argument("--scrolls", type=int, default=5)
    parser.add_argument("--debug", action="store_true")
    args = parser.parse_args()

    paths = dict(tool.split("=", 1) for tool in args.tool)
    versions = {name: version(path, name) for name, path in paths.items()}
    env = environment(args.work)
    results, missed = {}, {}

    for repo in sorted((args.work / "repos").iterdir()):
        for kind, runs in ((startup, args.runs), (scroll, args.scrolls)):
            for round in range(runs + 1):
                order = [n for n in paths if kind is startup or "log" in TOOLS[n]]
                random.shuffle(order)
                for name in order:
                    session, waits, usage = kind(paths[name], TOOLS[name], repo, env)
                    found = session.seen(waits)
                    if args.debug and round == 0:
                        print(f"=== {repo.name} {kind.__name__} {name} {found}\n{session.screen}")
                    if round == 0:
                        continue
                    into = results.setdefault(repo.name, {}).setdefault(name, {})
                    for wait in waits:
                        key = "step" if wait.startswith("step") else wait
                        if wait in found:
                            into.setdefault(key, []).append(found[wait])
                        else:
                            tag = f"{repo.name} {name} {key}"
                            missed[tag] = missed.get(tag, 0) + 1
                    for key, value in usage.items():
                        into.setdefault(key if kind is startup else f"browse_{key}", []).append(value)

    for repo, tools in results.items():
        print(f"\n#### {repo}\n")
        print(table(tools, versions))
    print("\nbinary size: " + ", ".join(f"{n} {os.path.getsize(os.path.realpath(p)) / 1e6:.1f} MB" for n, p in paths.items()))
    if missed:
        print(f"\nnever appeared: {missed}")
    (args.work / "results.json").write_text(json.dumps({"versions": versions, "results": results, "missed": missed}, indent=2))


if __name__ == "__main__":
    main()
