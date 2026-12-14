# Releasing Viro

Installed copies of Viro install a release only if `SHA256SUMS.txt.sig` is a valid Ed25519 signature, by the key in `RELEASE_KEY` (`src/ui/update.rs`), over:

```text
viro-release
<version without the leading v>
<the exact bytes of SHA256SUMS.txt>
```

A hash file from the same release only proves the download is intact. The signature proves the release was made by whoever holds the private key, and binding the version stops an old, vulnerable build from being republished under a newer tag.

## One-time setup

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
