"""Where the sampled threads were: python profile.py <exe> <stacks.txt> -> tables on stdout."""
import collections, re, subprocess, sys

exe, stacks = sys.argv[1:3]
lines = [l.split() for l in open(stacks)]
rvas = sorted({f[4:] for l in lines for f in l[1:] if f.startswith("exe+")})
out = subprocess.run(["llvm-symbolizer", f"--obj={exe}", "--relative-address", "-i", "-f", "-C", "-s"],
                     input="\n".join("0x" + r for r in rvas) + "\n", capture_output=True, text=True).stdout
names = {}
for r, block in zip(rvas, out.replace("\r", "").split("\n\n")):
    b = [x for x in block.split("\n") if x]
    names[r] = [(re.sub(r"<[^<>]*>|::h[0-9a-f]{16}$", "", b[i]), b[i + 1].rsplit(":", 1)[0]) for i in range(0, len(b) - 1, 2)]
WAITS = re.compile(r"Wait|Barrier|park|Delay|Sleep", re.I)
def frames(l):
    chain = []
    for f in l:
        if f.startswith("exe+"):
            chain += names.get(f[4:], [("?", "?")])
        else:
            chain.append((re.sub(r"\+[0-9a-f]+$", "", f), ""))
    return chain
def short(chain):
    own = [f"{n.split('larp_gpu::')[-1]}{a[a.rindex(':'):] if ':' in a else ''}" for n, a in chain if "crates\\larp" in a and "heavy_frame" not in a][:3]
    top = [n for n, _ in chain if "!" in n]
    return " < ".join(own) + "  <-  " + (" < ".join(top[:4]) if chain and "!" in chain[0][0] else (chain[0][0] if chain else "?"))
IDLE = re.compile(r"Receiver::recv|late_helper|::lander|ahead::run|workers::closure|relay_worker  <-|released::closure|card.clock|high_precision_sleep")
spans, plain = [], []
for l in lines:
    if l[0] == "@span":
        spans.append((l[1:], collections.defaultdict(collections.Counter)))
    elif l[0].startswith("@"):
        c = frames(l[1:])
        spans[-1][1][l[0]][short(c)] += 1
    else:
        plain.append(l)
lines = plain
with open(stacks.replace("stacks-", "spans-"), "w") as o:
    for head, who in spans:
        print("\n=== span", head[0], head[1], "wall us", head[2], "cycles k", head[3], file=o)
        for w, c in sorted(who.items(), key=lambda x: not x[0].startswith("@own")):
            for name, m in c.most_common(7 if w.startswith("@own") else 3):
                if w.startswith("@own") or not IDLE.search(name) or "bury" in name:
                    print(f"  {m:4} {w[1:40]:34} {name[:330]}", file=o)
per = collections.defaultdict(lambda: [0, collections.Counter(), collections.Counter(), collections.Counter()])
for l in lines:
    t = per[l[0]]
    chain = []
    for f in l[1:]:
        if f.startswith("exe+"):
            chain += names.get(f[4:], [("?", "?")])
        else:
            chain.append((f.split("+")[0], ""))
    if any("Condvar" in n for n, _ in chain) and any("heavy_frame_tests::heavy" in n for n, _ in chain) and not any(n.endswith("::time::") or "::record" in n or "::submit" in n for n, _ in chain):
        continue
    t[0] += 1
    if not chain:
        continue
    t[1][" ".join(chain[0])] += 1
    seen = set()
    for n, at in chain:
        if n not in seen:
            seen.add(n); t[2][n] += 1
    own = next(((n, a[a.index("crates"):]) for n, a in chain if "crates\\larp" in a and "heavy_frame" not in a), None)
    if own:
        t[3][f"{own[0]} {own[1]}  <- {chain[0][0]}"] += 1
for who, (n, self_, whole, own) in per.items():
    print(f"\n===== {who}: {n} samples at work")
    few = 25 if "~" in who else 1000
    for title, c, k in (("in itself", self_, 40), ("with what it calls", whole, 130), ("innermost function of the layer, and where in it the thread was", own, 80)):
        print(f"--- {title}")
        for name, m in c.most_common(min(k, few)):
            print(f"{100 * m / max(n, 1):6.2f}%  {name[:200]}")
