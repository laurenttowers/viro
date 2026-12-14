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

Keep an offline backup of the key. If it is lost, ship one last release signed with the old key whose `RELEASE_KEY` is the new key; copies older than that must then be updated by hand. If it leaks, rotate the same way and say so in the release notes.

## Each release

```powershell
# bump version in Cargo.toml, commit to main, then:
git tag v0.2.0
git push origin v0.2.0
```

The `build` job runs on Windows with a read-only token, no cache and no secrets, checks that the tag is on `main` and matches `Cargo.toml`, tests and builds with the toolchain in `rust-toolchain.toml`. The `publish` job waits for your approval, then on a fresh Ubuntu runner checks that the secret matches `RELEASE_KEY`, signs and verifies, attests provenance, creates a draft release with every asset and only then marks it as the latest.

## Not done yet

The binaries are not Authenticode-signed, so SmartScreen and Smart App Control may warn on first download. Adding it needs a code-signing certificate (for example Azure Trusted Signing) and a signing step in the `publish` job.
