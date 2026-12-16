"""Windows stdio benchmark. Run from checkout root after building viro-mcp."""
import argparse
import ctypes as ct
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import tempfile
import time

REV = "d8c86521100d3556476a063fc2342036d45c106f"
MODEL = Path("Viro/models/Snowflake/snowflake-arctic-embed-xs") / REV
clock = time.perf_counter


def setup(base, root):
    for name in ("tokenizer.json", "onnx/model_int8.onnx"):
        dest = base / MODEL / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(Path(os.environ["LOCALAPPDATA"]) / MODEL / name, dest)
    state = base / "Viro/semantic"
    state.mkdir()
    (state / "selected").write_text(REV)
    key = hashlib.sha256(("\\\\?\\" + str(root.resolve())).encode()).hexdigest()
    (state / (key + ".permission")).write_text("on")


def fixture(root, corpus):
    cases = []
    for line in Path(f"docs/RETRIEVAL_{corpus.upper()}.md").read_text(encoding="utf-8-sig").splitlines():
        if ".md |" not in line or not line.startswith("| "):
            continue
        *query, path, heading, text = line[2:-2].split(" | ")
        note = root / path
        note.parent.mkdir(parents=True, exist_ok=True)
        note.write_text(f"## {heading}\n{text}\n", encoding="utf8")
        if query:
            cases.append((query[0], path, heading))
    assert len(cases) == 12
    return cases


def metrics(proc):
    handle = ct.c_void_p(int(proc._handle))
    sizes = (ct.c_size_t * 10)()
    sizes[0] = ct.sizeof(sizes)
    assert ct.windll.psapi.GetProcessMemoryInfo(handle, sizes, ct.sizeof(sizes))
    times = [ct.c_ulonglong() for _ in range(4)]
    assert ct.windll.kernel32.GetProcessTimes(handle, *(ct.byref(t) for t in times))
    return round(sizes[1] / 2**20, 2), round((times[2].value + times[3].value) / 1e7, 3)


def report(*fields):
    print(" | ".join(map(str, fields)), flush=True)


def run(base, root, exe, cases, mode, count=0, *, housing=False):
    start = clock()
    with subprocess.Popen([exe, "--space", root], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, env=dict(os.environ, LOCALAPPDATA=str(base))) as proc:
        def call(method, params):
            req = {"jsonrpc": "2.0", "id": 1, "method": method, "params": params}
            proc.stdin.write(json.dumps(req).encode() + b"\n")
            proc.stdin.flush()
            reply = json.loads(proc.stdout.readline())
            assert "error" not in reply, reply.get("error")
            return reply["result"]

        call("initialize", {"protocolVersion": "2025-06-18"})
        startup = clock() - start
        ranks, lengths, repeats, durations = [], [], [], []
        section = 0

        def search(query):
            args = {"query": query, "limit": 10}
            tool = "search_content"
            if mode == "title":
                tool = "search_notes"
            elif mode == "context":
                tool = "build_context"
                args = {"task": query, "limit": 10, "max_notes": 10, "token_budget": 8000,
                        "max_depth": 2, "include_pitfalls": True, "include_code": True}
            else:
                args["mode"] = mode
            before = clock()
            result = call("tools/call", {"name": tool, "arguments": args})
            elapsed = clock() - before
            data = result["structuredContent"]
            assert not result["isError"], data.get("error")
            if mode != "title":
                assert data["mode"] == ("hybrid" if mode == "context" else mode), data.get("fallback")
            return data, elapsed * 1000

        _, first = search("warmup")
        for query, path, heading in cases:
            data, elapsed = search(query)
            durations.append(elapsed)
            lengths.append(math.ceil(len(json.dumps(data, separators=(",", ":")).encode()) / 3))
            rows = data["matches" if mode == "title" else "results"]
            paths = [x["path"] for x in rows]
            rank = paths.index(path) + 1 if path in paths else 0
            ranks.append(rank)
            if rank and heading in rows[rank-1].get("heading", ""):
                section += 1
            repeats.append(len(paths) - len(set(paths)))
        if count:
            with (root / cases[0][1]).open("a") as f:
                f.write("\nA newly appended implementation detail.\n")
            _, edit = search("implementation detail")
        peak, cpu = metrics(proc)
        if mode == "context" and housing:
            request = {
                "task": "Build multiplayer housing with furniture rotation, plot-local saving, server validation and mobile controls",
                "token_budget": 8000,
                "max_notes": 15,
                "max_depth": 2,
                "include_code": True,
                "include_pitfalls": True,
            }
            result = call("tools/call", {"name": "build_context", "arguments": request})
            data = result["structuredContent"]
            assert not result["isError"] and data["mode"] == "hybrid", data.get("error")
            report("housing", data["estimated_tokens"], data["omitted"], data["truncated"])
            for rank, row in enumerate(data["results"], 1):
                report(rank, row["path"], row["heading"], row["reason"], row["excerpt"].strip().replace("\n", " "))
        proc.stdin.close()
        assert proc.wait(timeout=20) == 0
    values = sorted(durations)
    common = [round(x, 2) for x in (startup * 1000, first, statistics.median(values),
                                    values[math.ceil(.95 * len(values))-1], peak, cpu)]
    if count:
        size = sum(p.stat().st_size for p in (base / "Viro/semantic").glob("*.vectors")) if mode == "hybrid" else 0
        report(count, mode, *common, round(edit, 2), size)
    else:
        hit = lambda k: sum(0 < r <= k for r in ranks) / len(cases)
        report(mode, round(hit(5), 3), round(hit(10), 3), round(hit(5)/5, 3),
               round(statistics.mean(1/r if r else 0 for r in ranks), 3), section,
               round(statistics.mean(repeats), 2), round(statistics.mean(lengths)), *common)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", default="target/release/viro-mcp.exe")
    parser.add_argument("--sizes", type=int, nargs="*", default=[1000, 10000, 50000])
    parser.add_argument("--semantic-scale", type=int, default=0)
    parser.add_argument("--corpus", choices=("cases", "second"), default="cases")
    opts = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="viro-search-") as temp:
        base = Path(temp)
        root = base / "space"
        cases = fixture(root, opts.corpus)
        exe = base / "viro-mcp.exe"
        shutil.copyfile(opts.exe, exe)
        report(opts.exe, opts.corpus, hashlib.sha256(exe.read_bytes()).hexdigest())
        for mode in ("title", "lexical", "lexical_graph"):
            run(base, root, exe, cases, mode)
        setup(base, root)
        for mode in ("semantic", "hybrid", "context"):
            run(base, root, exe, cases, mode, housing=opts.corpus == "cases")
        current = len(list(root.rglob("*.md")))
        for size in sorted(opts.sizes):
            assert size >= current
            for i in range(current, size):
                p = root / f"Archive{i//1000}" / f"Record{i}.md"
                if i == current or i % 1000 == 0:
                    p.parent.mkdir(exist_ok=True)
                p.write_text(f"## Catalog {i}\nTracking quarterly deliveries for warehouse {i}.\n")
            current = size
            run(base, root, exe, cases, "lexical", size)
            if size <= opts.semantic_scale:
                run(base, root, exe, cases, "hybrid", size)


if __name__ == "__main__":
    main()
