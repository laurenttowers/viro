"""Publish the wizard and a complete, signed in-app update. Runs on a fresh runner, never executes the artifact."""
import hashlib
import json
import os
import re
from pathlib import Path
import subprocess
import tempfile

REPO = os.environ["GITHUB_REPOSITORY"]
SHA = os.environ["GITHUB_SHA"]
TAG = "0.0.0-main"  # Stable URL. A prerelease SemVer is ignored by the signed updater.
EXE = "Viro-Setup-x64.exe"
TITLE = "Viro Windows installer"
MARKER = "<!-- viro-windows-setup -->"


def gh(*args):
    return subprocess.check_output(["gh", *args], text=True, encoding="utf-8")


def api(path, *args):
    result = gh("api", f"repos/{REPO}/{path}", *args)
    return json.loads(result) if result else None


def current():
    return api("git/ref/heads/main")["object"]["sha"] == SHA


def rename(asset, name):
    api(f"releases/assets/{asset['id']}", "-X", "PATCH", "-f", f"name={name}")


def remove(asset):
    api(f"releases/assets/{asset['id']}", "-X", "DELETE")


UPDATE = os.environ["UPDATE_VERSION"]
FILES = ("viro.exe", "viro-mcp.exe", "SHA256SUMS.txt", "SHA256SUMS.txt.sig")
PATTERN = re.compile(r"main-(\d+\.\d+\.\d+-\d+\.\d+)-(.+)")


def upload_update(endpoint, old):
    # Versioned filenames prevent an in-flight download from mixing releases.
    if not re.fullmatch(r"\d+\.\d+\.\d+\+\d+\.\d+", UPDATE):
        raise ValueError("Invalid build version")
    with tempfile.TemporaryDirectory() as tmp:
        for name in FILES:
            path = Path(tmp, "main-" + UPDATE.replace("+", "-") + "-" + name)
            data = Path("update", name).read_bytes()
            expected = "sha256:" + hashlib.sha256(data).hexdigest()
            asset = old.get(path.name)
            if not asset:
                path.write_bytes(data)
                gh("release", "upload", TAG, str(path), "--repo", REPO)
                asset = next(a for a in api(endpoint)["assets"] if a["name"] == path.name)
            if asset["digest"] != expected or asset["state"] != "uploaded":
                raise RuntimeError(f"Invalid update asset {path.name}")


def prune(old, previous_body):
    # Keep the last advertised set as well as the newly published one.
    for name, asset in old.items():
        match = PATTERN.fullmatch(name)
        if not match or match[2] not in FILES:
            continue
        version = match[1].replace("-", "+")
        if version != UPDATE and f"<!-- viro-update:{version} -->" not in previous_body:
            remove(asset)


def publish():
    source = Path("dist", EXE)
    with source.open("rb") as handle:
        digest = hashlib.file_digest(handle, "sha256").hexdigest()
    if Path("dist/SHA256SUMS.txt").read_text().strip().lower() != f"{digest}  {EXE.lower()}":
        raise ValueError("Installer checksum mismatch")
    if not current():
        print("A newer main commit superseded this build.")
        return

    latest = api("releases/latest")
    # Never displace a signed stable release from the in-app update channel.
    preview = latest["tag_name"] == "v0.1.0" and latest["name"] == "Viro 0.1.0 Windows Installer Preview"
    promote = preview or latest["tag_name"] == TAG
    pages = json.loads(gh("api", "--paginate", "--slurp", f"repos/{REPO}/releases?per_page=100"))
    release = next((r for page in pages for r in page if r["tag_name"] == TAG), None)
    if release is None:
        release = api("releases", "-f", f"tag_name={TAG}", "-f", f"target_commitish={SHA}",
                      "-f", f"name={TITLE}", "-f", f"body={MARKER}", "-F", "draft=true")
    if MARKER not in (release["body"] or "") or release.get("immutable"):
        raise RuntimeError("Unexpected or immutable setup release")

    url = f"https://github.com/{REPO}"
    body = (f"{MARKER}\n<!-- viro-update:{UPDATE} -->\n[Download the Windows 11 x64 setup wizard]({url}/releases/download/{TAG}/{EXE})\n\n"
            f"Built from [main at {SHA[:12]}]({url}/commit/{SHA}). "
            "This rolling installer includes Viro, the MCP helper and the CPU runtime. "
            "Semantic search is optional.\n\n"
            "Unsigned installer. Windows may show an unknown publisher warning. "
            f"In-app updates are signed separately. Build {UPDATE}.\n\n"
            f"SHA-256 for `{EXE}`\n\n```text\n{digest}\n```")
    endpoint = f"releases/{release['id']}"
    old = {a["name"]: a for a in release["assets"]}
    upload_update(endpoint, old)
    # Recover an interrupted swap before preparing the next one.
    backup = "previous-" + EXE
    if backup in old:
        if EXE in old:
            remove(old[backup])
        else:
            rename(old[backup], EXE)
            old[EXE] = old[backup]
    stage = "pending-" + EXE
    if stage in old:
        remove(old[stage])
    with tempfile.TemporaryDirectory() as tmp:
        pending = Path(tmp, stage)
        pending.write_bytes(source.read_bytes())
        gh("release", "upload", TAG, str(pending), "--repo", REPO)
    asset = next(a for a in api(endpoint)["assets"] if a["name"] == stage)
    if asset["digest"] != "sha256:" + digest or asset["state"] != "uploaded":
        raise RuntimeError("GitHub did not confirm the installer digest")
    if not current():
        remove(asset)
        return

    previous = old.get(EXE)
    if previous:
        rename(previous, backup)
    try:
        rename(asset, EXE)
    except Exception:
        if previous:
            rename(previous, EXE)
        raise
    api(endpoint, "-X", "PATCH", "-f", f"name={TITLE} ({SHA[:8]})", "-f", f"body={body}",
        "-F", "draft=false", "-F", f"prerelease={str(not promote).lower()}",
        "-f", f"make_latest={str(promote).lower()}")
    if previous:
        remove(previous)
    prune(old, release["body"])
    print(f"{url}/releases/download/{TAG}/{EXE}  SHA-256 {digest}")


if __name__ == "__main__":
    publish()
