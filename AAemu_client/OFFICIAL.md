# Official 1.2 client — build 2026-11-21.2

Pre-patched reference client for the AAEmu 1.2 server. Everyone should use
this build so clients are identical.

Applied patches:
1. game/db/compact.sqlite3: 287 Ayanad items level_requirement 53 -> 50
   (manifest: patch/ayanad_client_manifest.csv)
2. bin32/crysystem.dll: startup stutter/flicker fix at VA 0x36561f15 — the
   mode-enumeration CDS_TEST probe is replaced with a stack-balancing stub
   (add esp,20; xor eax,eax; nop) so no display test probes run; the supported
   resolution list is populated from EnumDisplaySettingsA only.
   Original file backup: bin32/crysystem.dll.20261121T151137Z.bak
   Rollback: python3 patch/patch_crysystem_stutter2_1.2.py --restore <bak> bin32/crysystem.dll
   Patch script: patch/patch_crysystem_stutter2_1.2.py (capstone-based, hash-pinned)

Integrity hashes in PATCH_HASHES.txt. Unzip over your install folder and run bin32/archeage.exe.
