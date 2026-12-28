"""Publish a reviewed GitHub prerelease draft from the three trusted dist builds."""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
import zipfile

REPO = "haaihond/NuvioDesktop-rs"
DESKTOP = Path("apps/desktop-gpui")
PLATFORMS = {
    "windows": ("windows-installer.yml", "windows-x64-installer", "Nuvio RD-{}-x64-Setup.exe"),
    "linux": ("linux-native.yml", "linux-amd64-deb", "nuvio-rd_{}_amd64.deb"),
    "macos": ("build-macos.yml", "macos-arm64-dmg", "Nuvio RD-{}-arm64.dmg"),
}


def check(condition, message):
    if not condition:
        raise SystemExit(message)


def api(path, *args):
    return json.loads(subprocess.check_output(["gh", "api", f"repos/{REPO}/{path}", *args]))


def checksum(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def validate_source(source, tests):
    # Allow a passing test-only follow-up on the same application and packaging code.
    run = api(f"actions/runs/{tests}")
    check(run["path"] == ".github/workflows/run-tests.yml" and run["event"] == "push"
          and run["head_branch"] == "main" and run["head_repository"]["full_name"] == REPO
          and run["conclusion"] == "success", "Expected successful main CI")
    for sha in {run["head_sha"], os.environ["GITHUB_SHA"]}:
        if sha == source:
            continue
        diff = api(f"compare/{source}...{sha}")
        check(diff["status"] == "ahead" and len(diff["files"]) < 300, "Unexpected source revision")
        for file in diff["files"]:
            for name in {file["filename"], file.get("previous_filename", file["filename"])}:
                check(name in {".github/beta.json", ".github/workflows/publish-beta.yml",
                               ".github/scripts/publish-beta.py", "docs/publishing.md",
                               "tools/desktop-smoke/verify-startup-wayland.sh"}
                      or re.fullmatch(r"crates/[^/]+/tests/[^/]+\.rs", name),
                      f"Rebuild after changing {name}")


def inspect_package(platform, file, version):
    with file.open("rb") as stream:
        if platform == "windows":
            # The NSIS bootstrap can be a 32-bit process with a 64-bit payload.
            check(stream.read(2) == b"MZ", "Invalid Windows installer")
            stream.seek(60)
            stream.seek(int.from_bytes(stream.read(4), "little"))
            check(stream.read(4) == b"PE\0\0", "Invalid PE header")
        elif platform == "macos":
            stream.seek(-512, 2)
            check(stream.read(4) == b"koly", "Invalid DMG trailer")
        else:
            def field(key):
                return subprocess.check_output(["dpkg-deb", "-f", file, key], text=True).strip()
            check(field("Package") == "nuvio-rd" and field("Version") == version
                  and field("Architecture") == "amd64" and "libmpv2" in field("Depends"),
                  "Unexpected Debian package metadata")


def collect(base, platform, run_id, source, version):
    workflow, stem, template = PLATFORMS[platform]
    run = api(f"actions/runs/{run_id}")
    check(run["head_sha"] == source and run["head_branch"] == "main"
          and run["head_repository"]["full_name"] == REPO and run["event"] == "workflow_dispatch"
          and run["path"] == ".github/workflows/" + workflow, f"Unexpected {platform} build")
    if run["conclusion"] != "success":
        # The account-screen check is repeated against this exact DEB on a read-only runner.
        check(platform == "linux" and run["conclusion"] == "failure", f"Unsuccessful {platform} build")
        job, = api(f"actions/runs/{run_id}/jobs")["jobs"]
        failed = [s["name"] for s in job["steps"] if s["conclusion"] not in {"success", "skipped"}]
        check(failed == ["Check the expected start screen and shutdown on Wayland"], "Other Linux failure")
    entries = api(f"actions/runs/{run_id}/artifacts")["artifacts"]
    artifact, = [a for a in entries if a["name"] == f"{stem}-account-dist-{source}" and not a["expired"]]
    zip_path = base / (platform + ".zip")
    with zip_path.open("wb") as target:
        subprocess.run(["gh", "api", f"repos/{REPO}/actions/artifacts/{artifact['id']}/zip"],
                       check=True, stdout=target)
    check("sha256:" + checksum(zip_path) == artifact["digest"], f"Wrong {platform} artifact digest")
    name = template.format(version)
    file = base / name
    # Copy only the expected installer, never execute anything from the archive.
    with zipfile.ZipFile(zip_path) as z:
        check(sorted(z.namelist()) == sorted([name, "SHA256SUMS"]), "Unexpected archive entries")
        check(z.getinfo("SHA256SUMS").file_size < 4096 and 0 < z.getinfo(name).file_size < 500_000_000,
              "Unexpected archive size")
        sums = z.read("SHA256SUMS").decode("utf-8-sig").strip()
        match = re.fullmatch(r"([a-fA-F0-9]{64})\s+\*?(?:\./)?" + re.escape(name), sums)
        with z.open(name) as src, file.open("xb") as dest:
            shutil.copyfileobj(src, dest)
    check(match and match[1].lower() == checksum(file), "Wrong checksum for " + name)
    inspect_package(platform, file, version)
    print(f"Verified {name}   {file.stat().st_size} bytes   SHA256 {checksum(file)}", flush=True)
    return file


def publish(base, spec):
    version, source, runs = spec["version"], spec["source"], spec["runs"]
    check(re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+-beta\.[1-9][0-9]*", version), "Expected a numbered beta")
    check(re.fullmatch(r"[0-9a-f]{40}", source), "Expected a full commit SHA")
    check(set(runs) == {"tests", *PLATFORMS.keys()} and all(
        type(n) is int and n > 0 for n in [spec["draft_id"], *runs.values()]), "Invalid GitHub IDs")
    tag = "v" + version
    confirm = tag if os.environ["GITHUB_EVENT_NAME"] == "workflow_dispatch" else "Publish beta " + tag
    check(os.environ["CONFIRMATION"].strip() == confirm, "Confirm the exact tag to publish")
    manifest = tomllib.loads((DESKTOP / "Cargo.toml").read_text())
    check(manifest["package"]["version"] == version, "Different desktop version")
    path = f"releases/{spec['draft_id']}"

    def draft_assets():
        draft = api(path)
        check(draft["draft"] and draft["prerelease"] and draft["tag_name"] == tag
              and draft["target_commitish"] == source and draft["body"], "Unexpected prerelease draft")
        return {a["name"]: a for a in draft["assets"]}

    existing = draft_assets()
    validate_source(source, runs["tests"])
    packages = {p: collect(base, p, runs[p], source, version) for p in PLATFORMS}
    check(checksum(packages["linux"]) == os.environ["VERIFIED_DEB"], "Linux package changed after verification")
    out = base / "release"
    stage = DESKTOP / "tools/package-native/stage_release.py"
    subprocess.run([sys.executable, "-B", stage, "--output", out, *packages.values()], check=True)
    metadata = out / "gpui-release.json"
    data = json.loads(metadata.read_text())
    data.update(authorization="manual-download-only", channel="beta", tag=tag, source_commit=source)
    metadata.write_text(json.dumps(data, indent=2) + "\n")
    subprocess.run(["sha256sum", "--check", "SHA256SUMS"], cwd=out, check=True)
    files = {f.name: f for f in out.iterdir()}
    check(set(files) == {*(p.name for p in packages.values()), "SHA256SUMS", metadata.name},
          "Unexpected staged assets")

    def verify(assets):
        check(assets.keys() <= files.keys(), "Unexpected release asset")
        for name, asset in assets.items():
            f = files[name]
            check(asset["state"] == "uploaded" and asset["size"] == f.stat().st_size
                  and asset["digest"] == "sha256:" + checksum(f), "Incorrect uploaded bytes for " + name)

    verify(existing)
    for name in sorted(files.keys() - existing.keys()):
        subprocess.run(["gh", "release", "upload", tag, files[name], "--repo", REPO], check=True)
    ready = draft_assets()
    verify(ready)
    check(ready.keys() == files.keys(), "Incomplete upload")
    # Never retarget an existing tag. A new one is created by GitHub at publication.
    tags = api(f"git/matching-refs/tags/{tag}")
    for ref in tags:
        if ref["ref"] == "refs/tags/" + tag:
            check(ref["object"]["sha"] == source, "Existing tag points elsewhere")
    release = api(path, "--method", "PATCH", "-F", "draft=false", "-F", "prerelease=true",
                  "-f", "make_latest=false", "-f", "target_commitish=" + source)
    check(not release["draft"] and release["prerelease"], "Expected a published prerelease")
    check(api("git/ref/tags/" + tag)["object"]["sha"] == source, "Unexpected published tag")
    print(release["html_url"])


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        config = json.loads(Path(".github/beta.json").read_text())
        if sys.argv[1:] == ["--linux-only"]:
            run_id = config["runs"]["linux"]
            check(type(run_id) is int and run_id > 0, "Invalid Linux run ID")
            package = collect(Path(work), "linux", run_id, config["source"], config["version"])
            shutil.copyfile(package, Path(os.environ["RUNNER_TEMP"]) / "installer.deb")
        else:
            publish(Path(work), config)
