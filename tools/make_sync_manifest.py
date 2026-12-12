#!/usr/bin/env python3
"""make_sync_manifest.py — generate sync_manifest.json for the Live Client repo.

Run AFTER committing/pushing client changes; commit the manifest afterwards
(so the launcher Sync button always reads a manifest that matches a pushed tree).

Manifest format (read by the launcher's Sync button):
{
  "repo": "gameaaUK/aaemu-1.2-Live-Client",
  "branch": "main",
  "generated": "<iso8601>",
  "patch": "<from CHANGES.txt last patch_N, or 'unknown'>",
  "files": [ {"path": "...", "sha256": "...", "size": N, "lfs": bool, "lfsOid": "..."} , ... ]
}

Rules:
- Includes every git-TRACKED file except sync_manifest.json itself and
  .git* metadata. Works from any checkout (uses `git ls-files`).
- LFS files: sha256 = content hash (= the LFS oid); lfsOid recorded so the
  launcher can fetch via media.githubusercontent.com.
- Normal files: fetched via raw.githubusercontent.com.
"""
import hashlib, json, os, re, subprocess, sys, datetime

REPO = os.path.dirname(os.path.abspath(__file__))
# walk up to the client root (dir containing CHANGES.txt or .git) — the tool lives in tools/
while REPO != os.path.dirname(REPO):
    if os.path.exists(os.path.join(REPO, "CHANGES.txt")) or os.path.isdir(os.path.join(REPO, ".git")):
        break
    REPO = os.path.dirname(REPO)
os.chdir(REPO)
OWNER_REPO = "gameaaUK/aaemu-1.2-Live-Client"
BRANCH = os.environ.get("SYNC_BRANCH") or subprocess.run(
    ["git", "rev-parse", "--abbrev-ref", "HEAD"], capture_output=True, text=True).stdout.strip() or "main"

EXCLUDE_PREFIXES = (".git/",)
EXCLUDE_EXACT = {"sync_manifest.json"}

def sha256_of(path, chunk=1 << 22):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for c in iter(lambda: f.read(chunk), b""):
            h.update(c)
    return h.hexdigest()

def is_lfs(path):
    r = subprocess.run(["git", "check-attr", "filter", "--", path], capture_output=True, text=True)
    return ": filter: lfs" in r.stdout

def last_patch():
    try:
        txt = open("CHANGES.txt", encoding="utf-8", errors="replace").read()
        m = re.findall(r"^patch_(\d+)", txt, re.M)
        return f"patch_{max(int(x) for x in m)}" if m else "unknown"
    except OSError:
        return "unknown"

files = subprocess.run(["git", "ls-files", "-z"], capture_output=True).stdout.decode().split("\0")
tracked = sorted(x for x in files
                 if x and not x.startswith(EXCLUDE_PREFIXES) and os.path.basename(x) not in EXCLUDE_EXACT)

# Group chunks/<base>.NNN files into one virtual entry per base (GitHub LFS caps
# objects at 2 GiB, so the 25 GB game_pak is stored as 12 chunk objects; the
# launcher reassembles them and verifies the whole-file sha256).
chunk_groups = {}
normal = []
for p in tracked:
    m = re.match(r"^chunks/(.+)\.(\d{3})$", p)
    if m:
        chunk_groups.setdefault(m.group(1), []).append(p)
    else:
        normal.append(p)

def sha256_stream(paths):
    h = hashlib.sha256()
    for p in paths:
        with open(p, "rb") as f:
            for c in iter(lambda: f.read(1 << 22), b""):
                h.update(c)
    return h.hexdigest()

entries = []
for p in normal:
    if not os.path.exists(p):
        print(f"WARN missing on disk, skipped: {p}", file=sys.stderr)
        continue
    lfs = is_lfs(p)
    entries.append({"path": p, "sha256": sha256_of(p), "size": os.path.getsize(p),
                    "lfs": lfs, **({"lfsOid": sha256_of(p)} if lfs else {})})
    if os.path.getsize(p) > 1 << 30:
        print(f"  hashed large: {p}")

for base, paths in sorted(chunk_groups.items()):
    paths.sort()
    missing = [p for p in paths if not os.path.exists(p)]
    if missing:
        print(f"WARN chunk group {base} missing on disk: {missing}", file=sys.stderr)
        continue
    total = sum(os.path.getsize(p) for p in paths)
    # whole-file sha256: working file when present and size-matching, else stream chunks
    if os.path.exists(base) and os.path.getsize(base) == total:
        whole = sha256_of(base)
        print(f"  whole-file hash from working {base}")
    else:
        whole = sha256_stream(paths)
        print(f"  whole-file hash streamed from {len(paths)} chunks")
    chunk_entries = []
    for p in paths:
        chunk_entries.append({"path": p, "lfsOid": sha256_of(p), "size": os.path.getsize(p)})
        print(f"  hashed chunk: {p}")
    entries.append({"path": base, "sha256": whole, "size": total, "lfs": True,
                    "chunks": chunk_entries})
    print(f"  VIRTUAL {base}: {total / 2**30:.2f} GiB in {len(chunk_entries)} chunks")

man = {"repo": OWNER_REPO, "branch": BRANCH,
       "generated": datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"),
       "patch": last_patch(), "files": entries}
with open("sync_manifest.json", "w", encoding="utf-8") as f:
    json.dump(man, f, indent=1)
tot = sum(e["size"] for e in entries)
print(f"MANIFEST {len(entries)} files, {tot/2**30:.2f} GiB, patch={man['patch']} -> sync_manifest.json")
