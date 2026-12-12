# AAEmu 1.2 Live Client

Distribution repository for the live ArcheAge 1.2 client used by this server's players.
**Workflow: changes are made in `AAemu_Live_client` on the server → pushed here → players press
Sync in the launcher → everyone runs the identical patched client.**

## For players

1. Install/keep your client folder (the tree in this repo: `AAEmu.Launcher/`, `bin32/`, `game/`, `game_pak`).
2. Run `AAEmu.Launcher\AAEmu.Launcher.exe`.
3. **Right-click the AAEmu button → "Sync Client Files (GitHub)"** — the launcher downloads
   `sync_manifest.json`, compares every file against your local tree, and replaces only what
   differs (sha256-verified). The progress dialog shows per-file status; `sync_log.txt` records
   each run. The 24.9 GB `game_pak` re-downloads only when it actually changed.
4. Play. Your personal config (`AAEmu.Launcher\settings.aelcf` — paths, saved password) is
   gitignored and never touched by sync.

If the repo is private, put a fine-grained PAT (Contents: read-only) in
`settings.aelcf` as `"syncGithubToken": "***"`; public repos need no token.
Optional settings keys: `syncRepoOwnerRepo` (default `gameaaUK/aaemu-1.2-Live-Client`),
`syncBranch` (default `main`).

## For the operator (push workflow)

```bash
cd AAemu_Live_client
# 1. make changes (assets, DB, launcher, ...); document them in CHANGES.txt as patch_N
# 2. git add -A && git commit && git push          (git-lfs required: game_pak + *.sqlite3)
# 3. python tools/make_sync_manifest.py            (regenerates sync_manifest.json; hashes ~25 GB, minutes)
# 4. git add sync_manifest.json && git commit -m "manifest for patch_N" && git push
```

Players then press Sync. The manifest lists every tracked file with sha256/size/LFS-oid;
the launcher fetches normal files via raw.githubusercontent.com and LFS files via
media.githubusercontent.com — no git needed on player machines.

## Repository layout

```
AAEmu.Launcher/     launcher (custom build with the GitHub Sync button) + player-local settings.aelcf (gitignored)
bin32/              game executables
game/               db + worlds
game_pak            24.9 GB WIBO pak (git-lfs)
CHANGES.txt         changelog — one patch_N entry per content change (baseline: official 2026-11-21.2)
tools/              make_sync_manifest.py (operator-side manifest generator)
sync_manifest.json  generated manifest read by the launcher Sync button
server-legacy branch: the pre-client server repo content (rust/, SQL/, ...) — preserved at a07901c
```

## Launcher build provenance

Built from `ZeromusXYZ/AAEmu-Launcher` (public) + the GitHub Sync feature
(`GitHubSync.cs`, menu item `syncFromGitHubToolStripMenuItem`, SDK-style net48 csproj conversion;
commit `9390812` in the operator's clone — source not yet pushed to a gameaaUK repo).
Built on Linux: `dotnet build -c Release` (net48, Costura-embedded single exe).
The original classic exe is preserved as `AAEmu.Launcher.exe.classic-backup`.
Requires .NET Framework 4.8 on Windows (the game already requires it).

## Current patch level

See `CHANGES.txt` — currently **patch_1** (Baium statue test character, 2026-12-12).
