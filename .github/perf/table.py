"""Each round's figures of the heavy frame by build, then the median over the rounds: table.py <runs>."""
import collections, glob, re, statistics, sys

rows = collections.defaultdict(lambda: collections.defaultdict(dict))
names = []
for f in sorted(glob.glob(sys.argv[1] + "/larp-gpu.time_heavy_frame.*.txt")):
    name, turn = re.search(r"time_heavy_frame\.(.+)\.(\d+)\.txt", f.replace("\\", "/")).groups()
    if name not in names:
        names.append(name)
    for l in open(f, errors="replace"):
        p = [x.strip() for x in l.split("|")]
        if not l.startswith("HEAVY") or len(p) < 4:
            continue
        what = re.match(r"(.*?)\s+([\d.]+)\s+([\d.]+)\s+([\d.]+)$", p[1])
        own = [float(x) for x in p[2].split()[1:]]
        rows[(p[0].split()[1], what[1])][name][int(turn)] = ([float(what[i]) for i in (2, 3, 4)] + own, p[3])
first = next((n for n in ("base", "lookup") if n in names), names[0])
for key, by in rows.items():
    print("\n#", *key, "(us: median, p99, longest; the thread's own: median, p99, longest)")
    for name in sorted(by, key=lambda n: (n != first, n)):
        for turn, (v, longest) in sorted(by[name].items()):
            print(f"{name:10} {turn} " + " ".join(f"{x:9.0f}" for x in v) + "  " + longest)
    middle = {n: [statistics.median(v[0][i] for v in by[n].values()) for i in range(6)] for n in by}
    for name in sorted(by, key=lambda n: (n != first, n)):
        print(f"{name:10} = " + " ".join(f"{x:9.0f}" for x in middle[name])
              + "  against " + first + ": " + " ".join(f"{100 * (x / b - 1):+5.0f}%" for x, b in zip(middle[name], middle[first])))
