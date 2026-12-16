# Desktop and MCP indexing together

Run this Windows integration check from the checkout root. The test uses Python only as a driver. Both applications perform native CPU inference. It requires a local verified Snowflake XS package, a desktop-capable Windows session and both binaries in the indicated folder.

```powershell
cargo build --release --locked
python -B -u tests/retrieval_concurrency.py
```

For the packaged build, point at the folder containing the two packaged executables and add `--bundled`. This checks the path of the DLL mapped by each live process, even when another version is available in System32.

```powershell
python -B -u tests/retrieval_concurrency.py --binaries target/packaged --bundled
```

## What the check exercises

The driver copies the release executables, tokenizer and weights into a new temporary directory. It sets LOCALAPPDATA only on its child processes, creates 1,001 synthetic Markdown notes and grants consent for that temporary space. It launches the actual desktop executable alongside the stdio server. It terminates only its own test desktop process after the checks and closes the server over stdin.

1. During desktop indexing, a second process observes a locked vault file and a growing journal. A simultaneous hybrid request returns the correct lexical hit with an explicit fallback. No partial snapshot is visible.
2. The test replaces the isolated permission file with the disabled setting, using the same file format as Settings. The desktop stops writing, the lock releases and another request remains lexical. The interrupted journal stays unchanged until consent is restored.
3. MCP resumes indexing and publishes a snapshot. A second search leaves the snapshot timestamp and digest unchanged.
4. After editing one note, the desktop watcher replaces the snapshot. MCP finds the new identifier and reuses the exact desktop snapshot.
5. A long new note forces a cold MCP indexing pass. A second edit during that pass invalidates the request. The server withholds its outdated result. The desktop waits for the competing writer, picks up the edit and publishes a snapshot containing the new passage digest. The next MCP request reads it without another write.

The desktop indexing worker retries a contended vault lock every 150 ms while checking cancellation and permission. Foreground requests use nonblocking acquisition and can fall back to keywords. This test uses the XS v3 cache key format. Update its digest check with any incompatible cache migration.

## Observations on 2026-12-16

The release run passed both contention directions. Permission revocation left 94,320 journal bytes on this run. The first completed snapshot measured 3,147,144 bytes for 1,001 notes. Journal length depends on scheduling. The test checks monotonic progress and content, not a fixed interruption point.

The packaged repeat also passed. Windows process module enumeration confirmed that both executables had mapped the ONNX Runtime DLL from the private temporary profile. Revocation left 117,900 journal bytes and the recovered snapshot again measured 3,147,144 bytes.
