#!/usr/bin/env python3
"""
Backport of patch_crysystem_display_flicker.py for the 1.2 client.

Same goal: skip the ChangeDisplaySettingsExA CDS_TEST|CDS_FULLSCREEN probe so
multi-monitor WDDM stacks don't flicker/freeze on boot. On the 10.0.2.13 build
the three probe VAs are fixed; the 1.2 crysystem.dll (32-bit, runtime-resolved
imports) has a different layout, so the sites must be found dynamically:

  1. resolve the ChangeDisplaySettingsExA IAT slot from the import directory,
  2. scan .text for `call dword ptr [slot]` (FF 15 disp32) whose argument
     setup pushes flags == 6 (CDS_TEST|CDS_FULLSCREEN, 6A 06) within 32 bytes
     before the call,
  3. replace those 6 bytes with `xor eax, eax; nop x4` so the probe reports
     DISP_CHANGE_SUCCESSFUL without touching the display mode.

Verified against the 1.2 client file: 1 probe site, 0x36561F15.

Usage:
  python3 patch_crysystem_display_flicker_1.2.py path/to/crysystem.dll
  python3 patch_crysystem_display_flicker_1.2.py --dry-run path/to/crysystem.dll
  python3 patch_crysystem_display_flicker_1.2.py --restore path/to/crysystem.dll

Close archeage.exe before patching.
"""

from __future__ import annotations

import argparse
import hashlib
import shutil
import struct
import sys
from datetime import datetime, timezone
from pathlib import Path

CALL_IAT = bytes([0xFF, 0x15])          # call qword/dword ptr [IAT slot]
PUSH_FLAG6 = bytes([0x6A, 0x06])        # push 6  (CDS_TEST | CDS_FULLSCREEN)
PATCH = bytes([0x33, 0xC0, 0x90, 0x90, 0x90, 0x90])  # xor eax, eax; nop x4
DEFAULT_BACKUP_ROOT = Path(__file__).resolve().parent / 'backups'


def md5_file(path: Path) -> str:
    h = hashlib.md5()
    with path.open('rb') as f:
        for chunk in iter(lambda: f.read(1 << 20), b''):
            h.update(chunk)
    return h.hexdigest()


def parse_pe(data: bytes):
    e_lfanew = struct.unpack_from('<I', data, 0x3C)[0]
    if data[e_lfanew:e_lfanew + 4] != b'PE\0\0':
        raise ValueError('not a PE file')
    coff = e_lfanew + 4
    machine = struct.unpack_from('<H', data, coff)[0]
    if machine != 0x14C:
        raise ValueError(f'expected 32-bit PE (0x14C), got {machine:#x}')
    nsec = struct.unpack_from('<H', data, coff + 2)[0]
    opt_size = struct.unpack_from('<H', data, coff + 16)[0]
    opt = coff + 20
    image_base = struct.unpack_from('<I', data, opt + 28)[0]
    sec = opt + opt_size
    sections = []
    for i in range(nsec):
        o = sec + i * 40
        name = data[o:o + 8].rstrip(b'\0').decode(errors='replace')
        vsize, va, rawsize, rawptr = struct.unpack_from('<IIII', data, o + 8)
        sections.append((name, va, vsize, rawsize, rawptr))
    import_rva = struct.unpack_from('<I', data, opt + 96 + 8)[0]  # data dir #1 = Import
    return image_base, sections, import_rva


def rva_to_off(sections, rva):
    for name, va, vsize, rawsize, rawptr in sections:
        if va <= rva < va + max(vsize, rawsize):
            return rawptr + (rva - va)
    return None


def cstr(data, off):
    end = data.find(b'\0', off)
    return data[off:end].decode(errors='replace')


def find_slot(data, sections, import_rva, target='ChangeDisplaySettingsExA'):
    if import_rva == 0:
        return None
    p = rva_to_off(sections, import_rva)
    dir0 = p
    for _ in range(100):
        od = struct.unpack_from('<IIIII', data, dir0)
        if od == (0, 0, 0, 0, 0):
            break
        name_off = rva_to_off(sections, od[3])
        iat_rva = od[4] or od[2]
        ip = rva_to_off(sections, iat_rva)
        if ip is not None:
            while True:
                th = struct.unpack_from('<I', data, ip)[0]
                if th == 0:
                    break
                if not (th & 0x80000000):
                    o2 = rva_to_off(sections, th & 0x7FFFFFFF)
                    if o2 is not None and cstr(data, o2 + 2) == target:
                        return iat_rva + (ip - rva_to_off(sections, iat_rva))
                ip += 4
        dir0 += 20
    return None


def scan_sites(data, sections, image_base, slot):
    tsec = next(s for s in sections if s[0] == '.text')
    name, va, vsize, rawsize, rawptr = tsec
    blob = data[rawptr:rawptr + max(vsize, rawsize)]
    pat = CALL_IAT + struct.pack('<I', image_base + slot)
    sites = []
    pos = 0
    while True:
        i = blob.find(pat, pos)
        if i < 0:
            break
        back = blob[max(0, i - 64):i]
        kind = 'probe' if PUSH_FLAG6 in back else 'other'
        sites.append((image_base + va + i, rva_to_off(sections, slot) + 0, kind, back))
        pos = i + 1
    return sites


def backup_dll(dll: Path, backup_dir: Path) -> Path:
    backup_dir.mkdir(parents=True, exist_ok=True)
    stamp = datetime.now(timezone.utc).strftime('%Y%m%dT%H%M%SZ')
    dest = backup_dir / f'{dll.name}.{stamp}.bak'
    shutil.copy2(dll, dest)
    return dest


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description='1.2 backport: skip CDS_TEST flicker probes')
    ap.add_argument('dll', type=Path)
    ap.add_argument('--dry-run', action='store_true')
    ap.add_argument('--restore', metavar='BACKUP', type=Path)
    ap.add_argument('--backup-root', type=Path, default=DEFAULT_BACKUP_ROOT)
    a = ap.parse_args(argv)

    if a.restore is not None:
        if not a.restore.is_file():
            print(f'[error] backup missing: {a.restore}', file=sys.stderr)
            return 1
        shutil.copy2(a.restore, a.dll)
        print(f'[restore] {a.restore} -> {a.dll} (md5={md5_file(a.dll)})')
        return 0

    data = a.dll.read_bytes()
    image_base, sections, import_rva = parse_pe(data)
    slot = find_slot(data, sections, import_rva)
    if slot is None:
        print('[error] ChangeDisplaySettingsExA not found in the import table', file=sys.stderr)
        return 1
    sites = scan_sites(data, sections, image_base, slot)
    probes = [s for s in sites if s[2] == 'probe']
    print(f'[dll] {a.dll}')
    print(f'      md5={md5_file(a.dll)} size={a.dll.stat().st_size}')
    print(f'      ChangeDisplaySettingsExA IAT slot: {image_base + slot:#x}')
    print(f'      call sites: {len(sites)} ({len(probes)} CDS_TEST probes)')
    for va, _, kind, back in sites:
        print(f'      {va:#x} [{kind}]{" push-flag6 before call" if kind == "probe" else ""}')
    if not probes:
        print('      no probe sites to patch')
        return 0

    if a.dry_run:
        print(f'      dry-run: would backup + patch {len(probes)} probe site(s)')
        return 0

    bak = backup_dll(a.dll, a.backup_root)
    print(f'      backup -> {bak}')
    data = bytearray(data)
    tsec = next(s for s in sections if s[0] == '.text')
    name, va, vsize, rawsize, rawptr = tsec
    blob = data[rawptr:rawptr + max(vsize, rawsize)]
    for va_site, _, kind, _ in sites:
        if kind != 'probe':
            continue
        off = va_site - image_base - va
        data[rawptr + off:rawptr + off + 6] = PATCH
    a.dll.write_bytes(bytes(data))
    print(f'      patched {len(probes)} probe site(s); new md5={md5_file(a.dll)}')
    print('Restart the client so it reloads crysystem.dll.')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
