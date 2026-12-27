"""Runs `strategy-game --perf` and compares runs (src/cdlod/perf.rs).

  perf.py show a.json                 GPU ms per pass, by zoom and move
  perf.py ab a.json b.json [...]      B against A: times, and frames whose pixels differ
  perf.py run OUT A_EXE[@SHADERS] B_EXE[@SHADERS] [--rounds 3] [perf options]
                                      runs A and B turn about, then `ab`; the least time of
                                      the rounds stands, so other work on the GPU weighs little
"""
import json, os, statistics as st, subprocess, sys
from collections import defaultdict


TIE = 4


MOVES = ["still", "build", "pan", "climb", "circle", "zoom", "zoom-in", "turn", "stop", "fling", "dive", "rise", "yoyo", "keys", "whip"]


def load(paths):
    """{(site, half, move, frame): {"gpu": {pass: least ms}, "cpu": ms, "hash": set}}"""
    out = {}
    for p in paths:
        for r in json.load(open(p))["frames"]:
            k = (r["site"], r["half"], r["move"], r["f"])
            o = out.setdefault(k, {"gpu": dict(r["gpu"]), "cpu": r["cpu"], "wall": r.get("wall", 0.0), "hash": set()})
            o["gpu"] = {n: min(v, o["gpu"][n]) for n, v in r["gpu"].items()}
            o["cpu"] = min(o["cpu"], r["cpu"])
            o["wall"] = min(o["wall"], r.get("wall", 0.0))
            o["hash"].add(r["hash"])
    return out


def tiles_off(a, b):
    """How many 32 px squares differ between two frames, at the nearest of their runs."""
    if a & b:
        return 0
    return min(sum(x[i:i + 4] != y[i:i + 4] for i in range(0, len(x), 4)) for x in a for y in b)


def by_scene(run):
    g = defaultdict(list)
    for (site, half, move, _), r in run.items():
        g[(half, move)].append(r)
    return dict(sorted(g.items(), key=lambda kv: (kv[0][0], MOVES.index(kv[0][1]))))


def show(paths):
    run = by_scene(load(paths))
    names = [n for n in next(iter(run.values()))[0]["gpu"] if n not in ("forest map", "frame")]
    print(f"{'half m':>7} {'move':<6}" + "".join(f"{n[:11]:>12}" for n in names) + f"{'FRAME':>9}{'worst':>8}{'cpu':>7}{'wall':>8}")
    for (half, move), rs in run.items():
        cells = "".join(f"{st.mean(r['gpu'][n] for r in rs):12.2f}" for n in names)
        fr = [r["gpu"]["frame"] for r in rs]
        print(f"{half:7g} {move:<6}{cells}{st.mean(fr):9.2f}{max(fr):8.2f}{st.mean(r['cpu'] for r in rs):7.2f}{st.mean(r['wall'] for r in rs):8.2f}")


def ab(a_paths, b_paths):
    a, b = load(a_paths), load(b_paths)
    off = {k: tiles_off(a[k]["hash"], b[k]["hash"]) for k in a if k in b}
    # Up to TIE squares: two tree parts at one depth, which the GPU settles either way.
    bad = [k for k, n in off.items() if n > TIE]
    ga, gb = by_scene(a), by_scene(b)
    print(f"{'half m':>7} {'move':<6}{'A ms':>8}{'B ms':>8}{'saved':>8}{'':>3}{'A worst':>8}{'B worst':>8}{'cpu A':>7}{'cpu B':>7}{'differ':>8}")
    for k in ga:
        if k not in gb:
            continue
        fa, fb = ([r["gpu"]["frame"] for r in g[k]] for g in (ga, gb))
        ma, mb = st.mean(fa), st.mean(fb)
        n = sum(1 for q in bad if (q[1], q[2]) == k)
        print(f"{k[0]:7g} {k[1]:<6}{ma:8.2f}{mb:8.2f}{100 * (1 - mb / ma):7.0f}%   {max(fa):8.2f}{max(fb):8.2f}"
              f"{st.mean(r['cpu'] for r in ga[k]):7.2f}{st.mean(r['cpu'] for r in gb[k]):7.2f}{n:5d}/{len(fa)}")
    names = [n for n in next(iter(a.values()))["gpu"] if n != "forest map"]
    print("mean ms by pass:")
    for n in names:
        ma, mb = (st.mean(r["gpu"][n] for r in x.values()) for x in (a, b))
        print(f"  {n:<16}{ma:8.3f} -> {mb:8.3f}")
    print("  {:<16}{:8.3f} -> {:8.3f}".format("(wall clock)", *(st.mean(r["wall"] for r in x.values()) for x in (a, b))))
    ties = sum(0 < n <= TIE for n in off.values())
    print(f"{len(bad)} of {len(off)} frames differ; {ties} by a depth tie (1-{TIE} squares of 32 px)")
    for k in sorted(bad, key=lambda k: -off[k])[:12]:
        print(f"  {off[k]:5d} squares:", *k)


def run(argv):
    out, sides, rest = argv[0], argv[1:3], argv[3:]
    rounds = 3
    if "--rounds" in rest:
        i = rest.index("--rounds")
        rounds = int(rest[i + 1])
        del rest[i:i + 2]
    os.makedirs(out, exist_ok=True)
    paths = [[], []]
    for n in range(rounds):
        for s, side in enumerate(sides):
            side, *extra = side.split("+")  # EXE[@SHADERS][+--option+value...]
            exe, _, shaders = side.partition("@")
            env = dict(os.environ)
            env.pop("VIEWER_SHADER_DIR", None)
            if shaders:
                # (The viewer falls back to its built-in shaders where a file is missing.)
                if not os.path.exists(os.path.join(shaders, "src/cdlod/synth.wgsl")):
                    sys.exit(f"no viewer shaders in {shaders}")
                env["VIEWER_SHADER_DIR"] = shaders
            p = os.path.join(out, f"{'ab'[s]}{n}.json")
            subprocess.run([exe, "--perf", p, *rest, *extra], check=True, env=env, stdout=subprocess.DEVNULL)
            paths[s].append(p)
    ab(*paths)


if __name__ == "__main__":
    cmd, args = sys.argv[1], sys.argv[2:]
    if cmd == "show":
        show(args)
    elif cmd == "ab":
        half = len(args) // 2
        ab(args[:half], args[half:])
    elif cmd == "run":
        run(args)
