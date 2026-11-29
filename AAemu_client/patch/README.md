# Ayanad client patch (req 53 -> 50)

Server side was patched 2026-11-21; the 1.2 client keeps its own copy in
`game/db/compact.sqlite3` and blocks equipping with "level too low" from its
local rows. This directory brings the client copy in line.

- ayanad_client_manifest.csv - the 287 item rows, id/name/old/new
- ayanad_req50.sql           - the UPDATE (scoped to the 287 Ayanad ids; the 13
                               non-Ayanad req-53 rows are intentionally untouched)
- apply_patch.py             - applies ayanad_req50.sql + verifies
- compact.sqlite3.bak-ayanad-req53 - backup of the client db before patching

Already applied to this machine's client copy (game/db/compact.sqlite3).
To patch a Windows install: copy this folder next to its game/db and run
`python3 apply_patch.py` or `sqlite3 game\db\compact.sqlite3 < patch\ayanad_req50.sql`.
