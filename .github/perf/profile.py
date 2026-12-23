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
per = collections.defaultdict(lambda: [0, collections.Counter(), collections.Counter(), collections.Counter()])
for l in lines:
    t = per[l[0]]
    chain = []
    for f in l[1:]:
        if f.startswith("exe+"):
            chain += names.get(f[4:], [("?", "?")])
        else:
            chain.append((f.split("+")[0], ""))
    if any("Barrier" in n or "heavy_frame_tests::heavy" == n for n, _ in chain[:12]) and not any("record" in n or "stream" in n or "execute" in n or "detach" in n or "recycle" in n for n, _ in chain):
        continue
    t[0] += 1
    if not chain:
        continue
    t[1][" ".join(chain[0])] += 1
    seen = set()
    for n, at in chain:
        if n not in seen:
            seen.add(n); t[2][n] += 1
    own = next((c for c in chain if "larp_" in c[0] or "crates" in c[1]), None)
    own = next((c for c in chain if c[1].split(":")[0].endswith(".rs") and "larp_gpu" in c[0]), own)
    if own:
        t[3][f"{own[0]} {own[1]}  <- {chain[0][0]}"] += 1
for who, (n, self_, whole, own) in per.items():
    print(f"\n===== {who}: {n} samples at work")
    for title, c, k in (("in itself", self_, 45), ("with what it calls", whole, 110), ("innermost function of the layer, and where in it the thread was", own, 70)):
        print(f"--- {title}")
        for name, m in c.most_common(k):
            print(f"{100 * m / max(n, 1):6.2f}%  {name[:200]}")
