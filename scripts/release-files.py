#!/usr/bin/env python3
"""The files of a release: those a green CI run made and tested, not new ones.

    scripts/release-files.py run      v0.1.0
    scripts/release-files.py sign     v0.1.0 <folder>
    scripts/release-files.py assemble v0.1.0 <folder>
    scripts/release-files.py prepare  v0.1.0 <CI run> <release.jks>

release.yml runs the first three, each in a job of its own:

`run` finds the CI run to release: green, and of this very code.

`sign` is the only one with the key of the Android app, in the secrets
ANDROID_KEYSTORE_BASE64 and ANDROID_KEYSTORE_PASSWORD. It signs that run's
packages and writes `files.json` (the run, its commit, every file and its
SHA-256) and the signature of each Android package, which is public: anyone
can take it out of the package.

`assemble` fetches the same packages, puts the signatures of
docs/releases/<tag>/ in and stops unless every file is the one in
`files.json`, the run was green, and nothing but documents has changed since
its commit.

`prepare` is `sign` by hand, where the key is a file: it writes to
docs/releases/<tag>/ and reads the password from the file that
KINORA_KEY_PASSWORD_FILE names.

All need `gh`. See docs/RELEASING.md.
"""
import base64
import binascii
import hashlib
import json
import os
import pathlib
import struct
import subprocess
import sys
import tempfile
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
REPO = os.environ.get("GITHUB_REPOSITORY", "felixarvid2/Kinora")
# The same tools everywhere, so that they make the same bytes.
BUILD_TOOLS = "36.1.0"
SIGNER = "606476dc2025c3722940dc0eecc729761c7bf2528710977a66c52076d576c2e7"
# Android reads the packages' signatures as v2 and v3, in a block of their own.
BLOCK = b"APK Sig Block 42"
# GitHub often has no Mac to lend, and there is no package for macOS.
NOT_NEEDED = ("windows-macos (macos-latest)",)
# What may change between the run and the release.
DOCUMENTS = (":(exclude)docs", ":(exclude,glob)*.md", ":(exclude).github/workflows/release.yml", ":(exclude)scripts/release-files.py")


def files(version):
    """Name in the release -> artifact of the run, and whether it is signed here."""
    return {
        f"Kinora_{version}_android-arm64.apk": ("kinora-android-arm64-v8a-unsigned", True),
        f"Kinora_{version}_android-arm32.apk": ("kinora-android-armeabi-v7a-unsigned", True),
        f"Kinora_{version}_android-x86_64.apk": ("kinora-android-x86_64-unsigned", True),
        f"Kinora_{version}_x64-setup.exe": ("kinora-windows-x64-setup", False),
        f"Kinora_{version}_amd64.deb": ("kinora-linux-amd64-deb", False),
        f"Kinora_{version}_x86_64.flatpak": ("kinora-linux-x86_64-flatpak", False),
        f"kinora-server_{version}_amd64.deb": ("kinora-server-linux-amd64-deb", False),
        f"kinora-server_{version}_linux-arm64": ("kinora-server-linux-arm64", False),
    }


def gh(path, raw=False):
    out = subprocess.run(["gh", "api", f"repos/{REPO}/{path}"], check=True, stdout=subprocess.PIPE).stdout
    return out if raw else json.loads(out)


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def tool(name, *args):
    path = pathlib.Path(os.environ["ANDROID_HOME"], "build-tools", BUILD_TOOLS, name)
    return subprocess.run([path, *map(str, args)], check=True, stdout=subprocess.PIPE, text=True).stdout


def check_run(run):
    """Every job was green, on the commit the run says."""
    info = gh(f"actions/runs/{run}")
    # A pull request, also from a stranger's fork, brings its own idea of what CI does.
    if info["event"] not in ("push", "workflow_dispatch") or info["head_repository"]["full_name"] != REPO:
        sys.exit(f"CI run {run} is not of a branch in {REPO}")
    jobs = gh(f"actions/runs/{run}/jobs?per_page=100")["jobs"]
    bad = [f"{j['name']}: {j['conclusion'] or j['status']}" for j in jobs if j["conclusion"] != "success" and j["name"] not in NOT_NEEDED]
    if bad or not jobs or info["path"] != ".github/workflows/ci.yml":
        sys.exit(f"CI run {run} is not green:\n  " + "\n  ".join(bad))
    return info["head_sha"]


def changed_since(commit):
    """What differs from the code of a commit, documents aside."""
    git = ["git", "-C", str(ROOT)]
    if subprocess.run([*git, "cat-file", "-e", f"{commit}^{{commit}}"], stderr=subprocess.DEVNULL).returncode:
        subprocess.run([*git, "fetch", "-q", "origin", commit], check=True)
    return subprocess.run([*git, "diff", "--name-only", commit, "HEAD", "--", ".", *DOCUMENTS], check=True, stdout=subprocess.PIPE, text=True).stdout


def find_run(tag):
    """The newest CI run that is green and of this very code."""
    version = json.loads((ROOT / "src-tauri/tauri.conf.json").read_text())["version"]
    if tag != f"v{version}":
        sys.exit(f"this code is version {version}, not {tag}")
    why = "no CI run is of this code: push it, and wait until its run is green"
    for info in gh("actions/workflows/ci.yml/runs?status=completed&per_page=50")["workflow_runs"]:
        if info["event"] == "pull_request" or changed_since(info["head_sha"]):
            continue
        try:
            check_run(info["id"])
            return info["id"]
        except SystemExit as e:
            why = e.code
    sys.exit(why)


def fetch(run, artifact, folder):
    """The one file of an artifact."""
    found = [a for a in gh(f"actions/runs/{run}/artifacts?per_page=100")["artifacts"] if a["name"] == artifact]
    if len(found) != 1:
        sys.exit(f"run {run} has {len(found)} artifacts called {artifact}")
    packed = folder / f"{artifact}.zip"
    packed.write_bytes(gh(f"actions/artifacts/{found[0]['id']}/zip", raw=True))
    with zipfile.ZipFile(packed) as z:
        (name,) = [n for n in z.namelist() if not n.endswith("/")]
        data = z.read(name)
    packed.unlink()
    path = folder / artifact
    path.write_bytes(data)
    return path


def block(apk):
    """Where the signatures of a package begin and end: just before its list of files."""
    end = apk.rfind(b"PK\x05\x06")
    listing = struct.unpack_from("<I", apk, end + 16)[0]
    assert apk[listing - 16 : listing] == BLOCK, "the package is not signed"
    size = struct.unpack_from("<Q", apk, listing - 24)[0]
    return listing - size - 8, listing, end


def with_signature(apk, signature):
    """The same package with another signature."""
    begin, listing, end = block(apk)
    end += len(signature) - (listing - begin)
    apk = bytearray(apk[:begin] + signature + apk[listing:])
    struct.pack_into("<I", apk, end + 16, begin + len(signature))
    return bytes(apk)


def sign_package(unsigned, signed, key, password):
    # v1 signatures are files in the package, for Androids older than Kinora runs on.
    aligned = signed.with_suffix(".aligned")
    tool("zipalign", "-P", "16", "-f", "4", unsigned, aligned)
    tool("apksigner", "sign", "--ks", key, "--ks-pass", f"file:{password}", "--v1-signing-enabled", "false", "--v4-signing-enabled", "false", "--out", signed, aligned)
    aligned.unlink()


def check_signature(apk):
    out = tool("apksigner", "verify", "--print-certs", apk)
    if f"certificate SHA-256 digest: {SIGNER}" not in out:
        sys.exit(f"{apk.name} is not signed with Kinora's key:\n{out}")


def write_signatures(tag, run, key, password, out):
    commit, version = check_run(run), tag.removeprefix("v")
    out.mkdir(parents=True, exist_ok=True)
    sums = {}
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        for name, (artifact, android) in files(version).items():
            path = fetch(run, artifact, tmp)
            if android:
                signed = tmp / name
                sign_package(path, signed, key, password)
                check_signature(signed)
                data = signed.read_bytes()
                begin, listing, _ = block(data)
                (out / f"{name}.signature").write_bytes(data[begin:listing])
                path = signed
            sums[name] = sha256(path)
            print(sums[name], name)
    (out / "files.json").write_text(json.dumps({"run": int(run), "commit": commit, "sha256": sums}, indent=2) + "\n")


def prepare(tag, run, key):
    write_signatures(tag, run, key, os.environ["KINORA_KEY_PASSWORD_FILE"], ROOT / "docs/releases" / tag)


def sign(tag, folder):
    secrets = [os.environ.pop(name, "").strip() for name in ("ANDROID_KEYSTORE_BASE64", "ANDROID_KEYSTORE_PASSWORD")]
    if not all(secrets):
        sys.exit("the environment `release` lacks ANDROID_KEYSTORE_BASE64 or ANDROID_KEYSTORE_PASSWORD: see docs/RELEASING.md")
    run = find_run(tag)
    # A folder only this user can read, gone when this is done.
    with tempfile.TemporaryDirectory() as tmp:
        key, password = pathlib.Path(tmp, "release.jks"), pathlib.Path(tmp, "password")
        try:
            key.write_bytes(base64.b64decode("".join(secrets[0].split()), validate=True))
        except binascii.Error:
            sys.exit("ANDROID_KEYSTORE_BASE64 is not the text of the key: paste the whole of it")
        password.write_text(secrets[1] + "\n")
        write_signatures(tag, run, key, password, pathlib.Path(folder))


def assemble(tag, folder):
    folder = pathlib.Path(folder)
    folder.mkdir(parents=True, exist_ok=True)
    here = ROOT / "docs/releases" / tag
    wanted = json.loads((here / "files.json").read_text())
    run, commit = wanted["run"], wanted["commit"]
    if check_run(run) != commit:
        sys.exit(f"run {run} was not made from {commit}")
    changed = changed_since(commit)
    if changed:
        sys.exit(f"changed since the packages were made:\n{changed}")
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        # Any key will do: its signature is replaced.
        password, key = tmp / "password", tmp / "throwaway.jks"
        password.write_text("throwaway\n")
        subprocess.run(["keytool", "-genkeypair", "-keystore", key, "-storepass", "throwaway", "-alias", "t", "-keyalg", "RSA", "-keysize", "2048", "-dname", "CN=t"], check=True)
        for name, (artifact, android) in files(tag.removeprefix("v")).items():
            path = fetch(run, artifact, tmp)
            target = folder / name
            if android:
                signed = tmp / name
                sign_package(path, signed, key, password)
                target.write_bytes(with_signature(signed.read_bytes(), (here / f"{name}.signature").read_bytes()))
                check_signature(target)
            else:
                target.write_bytes(path.read_bytes())
            if sha256(target) != wanted["sha256"][name]:
                sys.exit(f"{name} is not the file that was prepared")
            print("ok:", name)
    (folder / "SHA256SUMS.txt").write_text("".join(f"{s}  {n}\n" for n, s in wanted["sha256"].items()))


if __name__ == "__main__":
    commands = {"run": lambda tag: print(find_run(tag)), "sign": sign, "prepare": prepare, "assemble": assemble}
    commands[sys.argv[1]](*sys.argv[2:])
