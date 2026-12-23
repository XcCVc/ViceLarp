"""codediff.py <name=map=asm>...: functions whose code differs between the first build and each other one.
map: link.exe's /MAP; asm: llvm-objdump -d --no-show-raw-insn. Addresses and constants are left out of the compare."""
import collections, hashlib, re, sys

def functions(mapfile, asm):
    at = {}
    for l in open(mapfile, errors="replace"):
        m = re.match(r"\s*0001:[0-9a-f]{8}\s+(\S+)\s+([0-9a-f]{16})\s", l)
        if m: at.setdefault(int(m[2], 16), m[1])
    starts = sorted(at); i = -1; out = {}; h = None
    lines = collections.defaultdict(list)
    for l in open(asm, errors="replace"):
        m = re.match(r"\s*([0-9a-f]{6,16}):\s+(.*)", l)
        if not m: continue
        a = int(m[1], 16)
        while i + 1 < len(starts) and starts[i + 1] <= a: i += 1
        if i < 0: continue
        t = m[2].strip()
        if t.startswith(("int3", "nop")) : continue
        lines[starts[i]].append(re.sub(r"\$?-?0x[0-9a-f]+|<[^>]*>|#.*", "#", t))
    for s, t in lines.items():
        n = re.sub(r"17h[0-9a-f]{16}E$|\.llvm\.\d+", "", at[s])
        out.setdefault(n, []).append((len(t), hashlib.md5("\n".join(t).encode()).hexdigest()[:8], sum(x.startswith("call") for x in t)))
    return {n: sorted(v) for n, v in out.items()}, [at[s] for s in starts]

builds = [a.split("=") for a in sys.argv[1:]]
first = None
for name, mapfile, asm in builds:
    f, order = functions(mapfile, asm)
    if first is None:
        first = (name, f); print(f"{name}: {len(f)} names, {sum(x[0] for v in f.values() for x in v)} instructions"); continue
    print(f"\n##### {first[0]} -> {name}: {len(f)} names, {sum(x[0] for v in f.values() for x in v)} instructions")
    rows = []
    for n in sorted(set(f) | set(first[1])):
        a, b = first[1].get(n, []), f.get(n, [])
        if a != b:
            sa, sb = sum(x[0] for x in a), sum(x[0] for x in b)
            rows.append((abs(sa - sb), n, f"{sa:6} in {len(a)}, {sum(x[2] for x in a)} calls -> {sb:6} in {len(b)}, {sum(x[2] for x in b)} calls"))
    for _, n, t in sorted(rows, reverse=True): print(f"{t:60} {n[:230]}")
