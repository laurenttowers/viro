"""Exercise the two release processes on Windows, using no personal vaults."""
import argparse
import ctypes as ct
import hashlib
import json
import msvcrt
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import threading
import time

from retrieval_bench import setup


def wait_for(proc, condition, message, timeout=90):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        assert proc.poll() is None, f"{proc.args[0].name} exited {proc.returncode}"
        if condition():
            return
        time.sleep(.025)
    raise TimeoutError(message)


def free(lock):
    with lock.open("r+b") as handle:
        try:
            msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
        except OSError:
            return False
        msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)
        return True


def verify_runtime(proc, base):
    # Confirm the process loaded the extracted runtime, even on hosts with a
    # separate system copy. Use the live process handle, not name matching.
    handle = ct.c_void_p(int(proc._handle))
    modules = (ct.c_void_p * 2048)()
    used = ct.c_ulong()
    api = ct.windll.psapi
    assert api.EnumProcessModules(handle, modules, ct.sizeof(modules), ct.byref(used))
    assert used.value <= ct.sizeof(modules)
    path = ct.create_unicode_buffer(32768)
    for mod in modules[:used.value // ct.sizeof(ct.c_void_p)]:
        if api.GetModuleFileNameExW(handle, ct.c_void_p(mod), path, len(path)):
            if Path(path.value).name.lower() == "onnxruntime.dll":
                assert Path(path.value).resolve().is_relative_to((base / "Viro/runtime").resolve())
                return
    raise AssertionError("Bundled ONNX runtime not loaded")


def run(base, binaries, bundled):
    vault = base / "fixture"
    vault.mkdir()
    setup(base, vault)
    state = base / "Viro/semantic"
    grant, = state.glob("*.permission")
    lock = grant.with_suffix(".lock")
    journal = grant.with_suffix(".journal")
    snapshot = grant.with_suffix(".vectors")
    desktop = base / "viro.exe"
    server = base / "viro-mcp.exe"
    for exe in desktop, server:
        shutil.copyfile(binaries / exe.name, exe)
    env = dict(os.environ, LOCALAPPDATA=str(base))
    target = vault / "Placement.md"
    target.write_text("## Furniture\nRotate a chair with a pivot on the plot.\n")
    for i in range(1000):
        (vault / f"note{i}.md").write_text(f"## Weather\nThe temperature at weather station {i} is 15 degrees.\n")

    def consent(value):
        stage = grant.with_suffix(".temp")
        stage.write_text(value)
        stage.replace(grant)

    def version():
        return snapshot.stat().st_mtime_ns, hashlib.sha256(snapshot.read_bytes()).digest()

    mcp = subprocess.Popen([server, "--space", vault], env=env,
                           stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    ui = None
    watchdog = threading.Timer(240, mcp.kill)
    watchdog.start()

    def call(method, params, stale=False):
        req = {"jsonrpc": "2.0", "id": 1, "method": method, "params": params}
        mcp.stdin.write(json.dumps(req).encode() + b"\n")
        mcp.stdin.flush()
        reply = json.loads(mcp.stdout.readline())
        if stale:
            assert reply["result"]["isError"]
            assert "Space changed" in reply["result"]["structuredContent"]["error"]
            return
        assert "result" in reply and not reply["result"].get("isError"), "MCP failure"
        return reply["result"]

    def search(query="rotate a chair"):
        args = {"mode": "hybrid", "query": query, "limit": 3}
        return call("tools/call", {"name": "search_content", "arguments": args})["structuredContent"]

    try:
        call("initialize", {"protocolVersion": "2025-06-18"})
        startup = subprocess.STARTUPINFO()
        startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
        startup.wShowWindow = subprocess.SW_HIDE
        ui = subprocess.Popen([desktop, "--space", vault], env=env, startupinfo=startup)
        wait_for(ui, lambda: journal.exists() and journal.stat().st_size > 0,
                 "desktop did not begin indexing")
        assert not free(lock)
        busy = search()
        assert busy["mode"] == "lexical" and busy["fallback"]
        assert busy["results"][0]["path"] == target.name
        assert not free(lock) and not snapshot.exists()
        print("Desktop owns lock while MCP serves lexical fallback", flush=True)
        consent("off")
        wait_for(ui, lambda: free(lock), "desktop did not release lock")
        partial = journal.stat().st_size
        assert partial > 0 and not snapshot.exists()
        assert search()["mode"] == "lexical"
        assert journal.stat().st_size == partial
        print("Revoked permission retained journal bytes", partial, flush=True)
        consent("on")
        assert search()["mode"] == "hybrid"
        assert snapshot.stat().st_size > partial and not journal.exists()
        first = version()
        assert search()["mode"] == "hybrid" and version() == first
        print("MCP recovered and reused snapshot bytes", snapshot.stat().st_size, flush=True)
        target.write_text("## Furniture\nReplace the seat using ChangeSeatFabric.\n")
        wait_for(ui, lambda: snapshot.stat().st_mtime_ns != first[0] and free(lock),
                 "desktop failed to publish incremental update")
        second = version()
        assert second[1] != first[1]
        updated = search("ChangeSeatFabric")
        assert updated["mode"] == "hybrid" and "ChangeSeatFabric" in updated["results"][0]["excerpt"]
        assert version() == second and len(list(state.glob("*.vectors"))) == 1
        assert ui.poll() is None
        print("MCP reused desktop update without rewriting snapshot", flush=True)
        # Submit the request before the desktop debounce fires. Force another
        # generation while the server holds the lock for a long cold addition.
        long_note = vault / "Climate.md"
        long_note.write_text("\n\n".join(
            f"Sensor {i}: " + "Monthly report on wind and precipitation. " * 23
            for i in range(320)
        ))
        args = {"mode": "hybrid", "query": "ChangeSeatFabric", "limit": 3}
        edited = threading.Event()

        def edit_during_inference():
            wait_for(ui, lambda: journal.exists() and journal.stat().st_size > 0,
                     "MCP did not acquire writer lock", 30)
            target.write_text("## Furniture\nChoose a cover with ReplaceSeatCover.\n")
            edited.set()

        writer = threading.Thread(target=edit_during_inference)
        writer.start()
        try:
            call("tools/call", {"name": "search_content", "arguments": args}, stale=True)
        finally:
            writer.join()
        assert edited.is_set()
        print("MCP withheld response after overlapping edit", flush=True)
        # Wait until both the server and the desktop have published. The desktop
        # snapshot must contain the input hash of the edited passage.
        seed = b"xs-int8-cls-l2-512-overlap32-v2"
        digest = hashlib.sha256((state / "selected").read_bytes() + seed +
                                b"Placement\nFurniture\n## Furniture\nChoose a cover with ReplaceSeatCover.\n").digest()
        wait_for(ui, lambda: free(lock) and digest in snapshot.read_bytes(),
                 "desktop did not recover after MCP released writer lock")
        final = version()
        data = search("ReplaceSeatCover")
        assert data["mode"] == "hybrid" and "ReplaceSeatCover" in data["results"][0]["excerpt"]
        assert version() == final and not journal.exists()
        print("Desktop picked up concurrent edit after MCP writer; final snapshot reused", flush=True)
        if bundled:
            verify_runtime(ui, base)
            verify_runtime(mcp, base)
            print("Both processes loaded the packaged private DLL", flush=True)
    finally:
        watchdog.cancel()
        mcp.stdin.close()
        if ui is not None and ui.poll() is None:
            ui.terminate()
            ui.wait(timeout=15)
        try:
            mcp.wait(timeout=15)
        except subprocess.TimeoutExpired:
            mcp.kill()
            mcp.wait()
    assert mcp.returncode == 0


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--binaries", type=Path, default=Path("target/release"))
    parser.add_argument("--bundled", action="store_true", help="require both private DLL mappings")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="viro-live-") as temp:
        run(Path(temp), args.binaries, args.bundled)
