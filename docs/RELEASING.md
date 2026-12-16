# Releasing Viro

Installed copies of Viro install a release only if `SHA256SUMS.txt.sig` is a valid Ed25519 signature, by the key in `RELEASE_KEY` for stable versions or `MAIN_KEY` for numbered main builds (`src/ui/update.rs`), over:

```text
viro-release
<version without the leading v>
<the exact bytes of SHA256SUMS.txt>
```

A hash file from the same release only proves the download is intact. The signature proves the release was made by whoever holds the private key, and binding the version stops an old, vulnerable build from being republished under a newer tag.

## Signed updates from main

The Windows setup workflow embeds the GitHub run ID and attempt in the desktop version, for example `0.1.1+12345.1`. Always increase the base version for new stable releases. The sign job runs separately without a checkout. Its Ed25519 key is the environment secret `VIRO_MAIN_SIGNING_KEY` in `main-updates`, restricted to the main branch. Keep the stable key separate. Protect main and workflow edits because main can authorize updates. The public key must match both the sign job and `MAIN_KEY`.

The publisher uploads both executables, sums and signature under versioned filenames before changing the update marker on `0.0.0-main`. It retains the previous set for in-flight downloads. Retry by rerunning **all jobs** on current main. For a regression revert the code on main and let a newer run publish the correction. In an incident disable signing, remove the affected secret and distribute a trusted replacement through the stable channel.

Legacy clients discover the one-time 0.1.1 upgrade via GitHub Latest. Its manifest uses the stable key and version 0.1.1 over the same executable hashes as the corresponding main build. New clients also read the rolling release by tag. Run `cargo test --locked --bin viro live_signed_updates -- --ignored --nocapture` after publishing to verify both feeds in disposable directories.

## One-time setup for stable releases

1. **Keep the private key off GitHub's runners except in the publish job.** It is an Ed25519 PEM file. To make a new one:

   ```bash
   openssl genpkey -algorithm ed25519 -out viro-release-key.pem
   openssl pkey -in viro-release-key.pem -pubout -outform DER | tail -c 32 | od -An -tx1 | tr -d ' \n'
   ```

   The second command prints the public key as hex. Put it in `RELEASE_KEY` and update the signature in the test `release_signatures_bind_the_key_version_and_sums` (sign `viro-release\n0.0.0\ntest\n` with `openssl pkeyutl -sign -rawin`).

2. **Create the `release` environment** under *Settings → Environments*. Add yourself as a required reviewer and limit deployment to tags matching `v*`.

3. **Store the key as an environment secret** named `VIRO_RELEASE_KEY`, holding the whole PEM file:

   ```bash
   gh secret set VIRO_RELEASE_KEY --env release < viro-release-key.pem
   ```

4. **Protect tags.** Add a tag ruleset for `v*` that only maintainers can create, update or delete.

Keep an offline backup of the key.

## Rotating the release key

### Planned rotation (old key is still held and uncompromised)

Existing installed copies only accept signatures made with the old key, while the bridge build must embed the new `RELEASE_KEY` so upgraded copies trust the new key for future releases.

1. Generate the new Ed25519 key pair offline and record its 64-character lowercase hex public key.
2. In a reviewed commit on `main` for the exact bridge version (for example `v0.3.0`):
   - Set `RELEASE_KEY` in `src/ui/update.rs` to the **new** public key and update the test signature in `release_signatures_bind_the_key_version_and_sums`.
   - Set `.github/release-key-rotation.json` to bind that exact tag:
     ```json
     {
       "bridge": {
         "tag": "v0.3.0",
         "signer_key": "<old 64-hex public key>",
         "embedded_key": "<new 64-hex public key>"
       }
     }
     ```
   - Keep `VIRO_RELEASE_KEY` in the `release` environment set to the **old** private key for this bridge release.
3. Tag and release `v0.3.0`. The workflow verifies that the tag matches `bridge.tag`, `RELEASE_KEY` matches `bridge.embedded_key`, and `VIRO_RELEASE_KEY` matches `bridge.signer_key`, then signs `SHA256SUMS.txt` with the old key so existing copies can upgrade to the bridge client.
4. Immediately after `v0.3.0` publishes:
   - Replace the `VIRO_RELEASE_KEY` secret in the `release` environment with the **new** private key.
   - Reset `.github/release-key-rotation.json` on `main` back to `{"bridge": null}` before the next tag. (The workflow rejects any later tag if a stale bridge entry remains.)

### Lost or compromised key (manual recovery)

- If the old private key is **lost**, you cannot sign a bridge release with it.
- If the old private key is **compromised**, do **not** rely on an old-key bridge (anyone holding the leaked key can also sign arbitrary releases under it).

In either case, cut over directly to a fresh key pair: update `RELEASE_KEY` in `src/ui/update.rs`, keep `.github/release-key-rotation.json` at `{"bridge": null}`, replace `VIRO_RELEASE_KEY` with the new private key, disclose the incident in the release notes, and instruct existing users to download and verify the new release manually using an independently trusted channel (such as GitHub build provenance attestations and published checksums).

## Each release

```powershell
# bump version in Cargo.toml, commit to main, then:
git tag v0.2.0
git push origin v0.2.0
```

The `build` job runs on Windows with a read-only token, no cache and no secrets, checks that the tag is on `main` and matches `Cargo.toml`, tests and builds with the toolchain in `rust-toolchain.toml`. The `publish` job waits for your approval, then on a fresh Ubuntu runner checks that the secret matches `RELEASE_KEY`, signs and verifies, attests provenance, creates a draft release with every asset and only then marks it as the latest.

## Not done yet

The binaries are not Authenticode-signed, so SmartScreen and Smart App Control may warn on first download. Adding it needs a code-signing certificate (for example Azure Trusted Signing) and a signing step in the `publish` job.

## Bundled Windows CPU runtime

The distribution build embeds Microsoft's ONNX Runtime 1.32.0 x64 CPU DLL, MIT license and third-party notices in both binaries. The release ZIP also includes readable copies under ONNXRuntime. Existing signed two-executable updates therefore carry the runtime without adding a third update asset. The model stays optional and is never bundled.

Run these commands from the checkout root in a new PowerShell session to reproduce this build.

```powershell
. ./scripts/prepare-ort.ps1
cargo test --lib --locked semantic::runtime::bundled_runtime
cargo build --release --locked
```

The preparation script downloads the [Microsoft archive](https://github.com/microsoft/onnxruntime/releases/tag/v1.32.0) only when missing from target. To prepare offline, place the original onnxruntime-win-x64-1.32.0.zip in target. Its SHA-256 is `aaa1d04fcf86bd31e84b90bc0cbde80e632bd0720dcc5d8ba05c4fe45c09d127`. The read-only build job verifies the archive and the build script independently checks every embedded file. When upgrading, update the archive URL, size and digest, build hashes, runtime directory and size, packaging workflow, and smoke test commit identity together. Run the real XS lifecycle test on a machine with the verified model.

```powershell
cargo test --locked --test semantic -- --include-ignored
```

The first opted-in inference materializes 20,944,382 bytes under `%LOCALAPPDATA%\Viro\runtime\ort-1.32.0-x64`. The desktop app and MCP reuse this directory. The DLL is compared to the embedded bytes and held read-only through loading. Runtime repair is local. Uninstalling the model leaves this shared application runtime available. An ordinary build without VIRO_ORT_DIR uses the Windows system runtime and needs no preparation. To return to ordinary builds in the same shell, run `Remove-Item Env:VIRO_ORT_DIR`.

## Windows setup builds from main

The [Windows setup workflow](https://github.com/laurenttowers/viro/actions/workflows/windows-setup.yml) runs on every push to main and on manual dispatch. The read-only build job uploads the unsigned V6 setup wizard and SHA256SUMS.txt as a commit-specific artifact. Only main in the upstream repository may publish. A separate Ubuntu runner verifies the checksum, stages the executable on GitHub, checks the server digest and replaces the rolling release asset. Publishing is serialized and superseded commits are skipped. To retry after a failure, rerun the workflow on current main.

Both website buttons use [the stable download URL](https://github.com/laurenttowers/viro/releases/download/0.0.0-main/Viro-Setup-x64.exe). The [rolling release](https://github.com/laurenttowers/viro/releases/tag/0.0.0-main) identifies the actual source commit and checksum. Its tag anchors the URL and does not move with the source. Use the commit linked in the notes to reproduce the build. Keep the release marker in the notes. A prerelease version keeps these builds out of the in-app stable updater. Once a signed release takes Latest, future wizard builds use GitHub prerelease status to preserve that channel.

To build the same installer from the repository root on Windows 11 x64, use PowerShell 7 and the normal Rust and Windows SDK prerequisites.

```powershell
. ./scripts/prepare-ort.ps1
cargo build --release --locked
if ($LASTEXITCODE) { throw "Release build failed" }
./scripts/build-installer.ps1 -FetchCompiler
```

The script verifies a pinned Inno Setup compiler archive and packages both binaries, the application license, ONNX Runtime notices and first-use instructions. Omit `-FetchCompiler` to use a local Inno Setup 7 compiler. Distribute only `target/installer/Viro-Setup-x64.exe` from the output folder. The inner installer is part of the wizard. Model installation remains optional inside Viro.
