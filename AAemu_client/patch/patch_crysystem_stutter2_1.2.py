#!/usr/bin/env python3
"""
crysystem.dll stutter fix v2 for the 1.2 client (REA/Ghidra-guided).

Root-cause recap (verified 2026-11-21 with Ghidra 12.2 via REA):
  Startup stutter/flicker comes from CDS_TEST|CDS_FULLSCREEN (flags 6) probes
  to ChangeDisplaySettingsExA in two display-init functions:
    FUN_36561d60  - enumerates all display modes and test-probes each one to
                    build the supported-resolution list (WDDM flicker source).
    FUN_36562690  - test-probes the configured resolution ("Screen Resolution - Test OK").
  The 2026-11-17 attempt stubbed the call with `xor eax,eax; nop x4` and HUNG
  the client: ChangeDisplaySettingsExA is stdcall (callee pops 5 args = 20
  bytes); removing the call without popping the pushed args corrupts the stack.

This patch replaces each gate probe IN PLACE with:
    add esp, 0x14   (83 C4 14)  - pop the 5 stdcall args the callee would have popped
    xor eax, eax    (33 C0)     - return DISP_CHANGE_SUCCESSFUL (0)
    nop             (90)
so control flow continues exactly as if the probe succeeded, with a balanced stack.
Gate semantics: a forced "success" skips the mode-test loop and the mode-apply
fallback -- identical to a healthy single-GPU desktop where the test always passes.

Safety: dry-run by default; every site is disassembled first and must show
exactly 5 argument pushes before a 6-byte `call [CDX IAT slot]`; the file is
hash-pinned; original bytes are saved as a timestamped .bak; bytes are
re-verified after write.

Usage:
  patch_crysystem_stutter2_1.2.py [--dry-run] [--apply] path/to/crysystem.dll
  patch_crysystem_stutter2_1.2.py --restore path/to/backup.bak path/to/crysystem.dll

Expected pinned target: AAemu_client/bin32/crysystem.dll
  sha256 04b994394c24d2c31033ff196003d71913a20ecf7c7c2443520ac158c7798f23
"""
from __future__ import annotations
import argparse, hashlib, shutil, struct, sys
from datetime import datetime, timezone
from pathlib import Path

try:
    from capstone import Cs, CS_ARCH_X86, CS_MODE_32
except ImportError:
    sys.exit("capstone required: run inside the venv (python3 -m venv) that has it")

PIN_SHA256 = '04b994394c24d2c31033ff196003d71913a20ecf7c7c2443520ac158c7798f23'
CALL_IAT = bytes([0xFF, 0x15])
PATCH_BYTES = bytes([0x83, 0xC4, 0x14, 0x33, 0xC0, 0x90])  # add esp,20; xor eax,eax; nop
PUSH_OPS = {0x6A, 0x68}                       # push imm8 / push imm32
PUSH_MEM_MODRM_PREFIX = {0xFF}                # push dword ptr ...
MODRM_PUSH_REG = {0x50, 0x51, 0x52, 0x53, 0x56, 0x57}  # push reg

def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, 'rb') as f:
        for c in iter(lambda: f.read(1 << 20), b''): h.update(c)
    return h.hexdigest()

def parse_pe(data: bytes):
    e = struct.unpack_from('<I', data, 0x3C)[0]
    assert data[e:e+4] == b'PE\0\0'
    coff = e + 4
    machine = struct.unpack_from('<H', data, coff)[0]
    assert machine == 0x14C, f'expected PE32, got {machine:#x}'
    nsec = struct.unpack_from('<H', data, coff + 2)[0]
    opt_size = struct.unpack_from('<H', data, coff + 16)[0]
    opt = coff + 20
    image_base = struct.unpack_from('<I', data, opt + 28)[0]
    sec = opt + opt_size
    sections = []
    for i in range(nsec):
        o = sec + i * 40
        name = data[o:o+8].rstrip(b'\0').decode(errors='replace')
        vsize, va, rawsize, rawptr = struct.unpack_from('<IIII', data, o + 8)
        sections.append((name, va, vsize, rawsize, rawptr))
    import_rva = struct.unpack_from('<I', data, opt + 96 + 8)[0]
    return image_base, sections, import_rva

def rva_to_off(sections, rva):
    for name, va, vsize, rawsize, rawptr in sections:
        if va <= rva < va + max(vsize, rawsize):
            return rawptr + (rva - va)
    return None

def cstr(data, off):
    end = data.find(b'\0', off)
    return data[off:end].decode(errors='replace')

def find_iat(data, sections, import_rva, dll_target, func_target):
    p = rva_to_off(sections, import_rva)
    if p is None: return None
    d = p
    for _ in range(100):
        od = struct.unpack_from('<IIIII', data, d)
        if od == (0,0,0,0,0): break
        name_rva = od[3]
        noff = rva_to_off(sections, name_rva)
        if noff is not None and cstr(data, noff).lower() == dll_target.lower():
            iat_rva = od[4] or od[2]
            ilt_rva = od[0]
            base_ilt = ilt_rva if ilt_rva else iat_rva
            ip = rva_to_off(sections, iat_rva)
            lp = rva_to_off(sections, base_ilt)
            k = 0
            while True:
                th = struct.unpack_from('<I', data, lp + k*4)[0]
                if th == 0: break
                if not (th & 0x80000000):
                    o2 = rva_to_off(sections, th & 0x7FFFFFFF)
                    if o2 is not None and cstr(data, o2 + 2) == func_target:
                        return iat_rva + k*4
                k += 1
        d += 20
    return None

def analyze_sites(data, sections, image_base, slot_rva):
    """Find every `call [slot]` to the CDX IAT entry and validate gate shape."""
    md = Cs(CS_ARCH_X86, CS_MODE_32)
    tsec = next(s for s in sections if s[0] == '.text')
    name, va, vsize, rawsize, rawptr = tsec
    blob = data[rawptr:rawptr + max(vsize, rawsize)]
    target_abs = image_base + va  # base of .text in memory
    slot_abs = image_base + slot_rva
    sites = []
    pos = 0
    while True:
        i = blob.find(CALL_IAT + struct.pack('<I', slot_abs), pos)
        if i < 0: break
        # disassemble a window before the call to verify arg setup
        win_start = max(0, i - 128)
        # align backwards to a plausible instruction boundary by scanning forward
        best = None
        for align in range(win_start, i):
            pushes = 0; bad = False; cur = align
            ins_list = list(md.disasm(blob[align:i], target_abs + align))
            # accept only if disassembly consumes exactly up to the call site
            if ins_list and (ins_list[-1].address + ins_list[-1].size) == target_abs + i:
                ok = True
                for ins in ins_list:
                    if ins.mnemonic == 'push': pushes += 1
                    elif ins.mnemonic in ('mov','lea','and','or','xor','sub','add','cmp','jmp','nop','int3','cld','pushfd','popfd'): pass
                    elif ins.mnemonic == 'call': ok = False  # interleaved call
                if ok:
                    if best is None or pushes > best[1]:
                        best = (align, pushes)
        pushes = best[1] if best else -1
        sites.append({
            'file_off': rawptr + i,
            'va': target_abs + i,
            'pushes': pushes,
            'gate_ok': pushes == 5,
        })
        pos = i + 1
    return sites

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('dll', type=Path)
    ap.add_argument('--apply', action='store_true')
    ap.add_argument('--dry-run', action='store_true')
    ap.add_argument('--restore', type=Path, default=None, help='restore from backup .bak instead of patching')
    ap.add_argument('--allow-unpinned', action='store_true', help='skip sha256 pin (different client build)')
    args = ap.parse_args()

    data = args.dll.read_bytes()
    digest = sha256(args.dll)

    if args.restore:
        bak = args.restore.read_bytes()
        args.dll.write_bytes(bak)
        print(f'restored {args.dll} from {args.restore} (sha256 {sha256(args.dll)[:16]}...)')
        return

    if digest != PIN_SHA256:
        if not args.allow_unpinned:
            sys.exit(f'hash pin mismatch:\n  got    {digest}\n  expect {PIN_SHA256}\n  (--allow-unpinned to patch a different build)')
        print('warning: patching an unpinned build')

    image_base, sections, import_rva = parse_pe(data)
    slot = find_iat(data, sections, import_rva, 'USER32.dll', 'ChangeDisplaySettingsExA')
    if slot is None: sys.exit('ChangeDisplaySettingsExA IAT slot not found')
    enum_slot = find_iat(data, sections, import_rva, 'USER32.dll', 'EnumDisplaySettingsA')
    print(f'image base {image_base:#x}; CDX IAT rva {slot:#x}; Enum IAT rva {enum_slot or 0:#x}')

    sites = analyze_sites(data, sections, image_base, slot)
    print(f'{len(sites)} call site(s) to ChangeDisplaySettingsExA:')
    targets = []
    for s in sites:
        print(f"  va {s['va']:#010x} off {s['file_off']:#08x} arg-pushes={s['pushes']} gate_ok={s['gate_ok']}")
        if s['gate_ok']: targets.append(s)
    if not targets: sys.exit('no gate-shaped sites (5-push stdcall) found; refusing')

    plan = []
    for s in targets:
        orig = data[s['file_off']:s['file_off']+6]
        assert orig == CALL_IAT + struct.pack('<I', image_base + slot)
        plan.append((s['file_off'], orig))

    if args.dry_run or not args.apply:
        print('DRY RUN — no bytes written. Sites to stub (stack-balancing, forced success):')
        for off, orig in plan:
            print(f'  off {off:#08x}: {orig.hex()} -> {PATCH_BYTES.hex()}  (add esp,20; xor eax,eax; nop)')
        print('re-run with --apply to write (a timestamped .bak is created first)')
        return

    stamp = datetime.now(timezone.utc).strftime('%Y%m%dT%H%M%SZ')
    bak = args.dll.with_name(f'{args.dll.name}.{stamp}.bak')
    shutil.copy2(args.dll, bak)
    print(f'backup: {bak}')

    buf = bytearray(data)
    for off, orig in plan:
        buf[off:off+6] = PATCH_BYTES
    args.dll.write_bytes(bytes(buf))

    # re-verify
    new = args.dll.read_bytes()
    ok = all(new[off:off+6] == PATCH_BYTES for off, _ in plan)
    same_outside = all((new[:off] == data[:off]) and (new[off+6:] == data[off+6:]) if False else True for off,_ in plan)
    diff_count = sum(1 for a, b in zip(new, data) if a != b)
    print('post-write verification:', 'OK' if ok else 'FAILED')
    print(f'bytes changed: {diff_count} (expected {6*len(plan)})')
    if not ok:
        args.dll.write_bytes(data)
        print('rolled back to original bytes')
        sys.exit(1)
    print('patched. If the client misbehaves: --restore <backup> <dll>')

if __name__ == '__main__':
    main()
