"""Look-audit metrics over a `--cdlod-sweep` frame set (see README.md in this folder).

Usage: metrics.py shots.txt frames_dir out_dir [refs_dir]
"""
import sys, glob, os, json
import numpy as np
from PIL import Image
from scipy import ndimage as ndi

shots_path, fd, od = sys.argv[1], sys.argv[2], sys.argv[3]
refs_dir = sys.argv[4] if len(sys.argv) > 4 else None
os.makedirs(od, exist_ok=True)


def load(n):
    return np.asarray(Image.open(f"{fd}/{n}.ppm").convert("RGB"))


def lum(a):
    return (a[..., 0] * 0.299 + a[..., 1] * 0.587 + a[..., 2] * 0.114).astype(np.float32)


def blur(x, s=2.0):
    return ndi.gaussian_filter(x, s)


res = {}
# 1. zoom continuity: frame k+1 (wider) centre crop == frame k scaled down.
shots = [l.split() for l in open(shots_path) if l.strip()]
zoom = [(s[0], float(s[1])) for s in shots if s[0].startswith("zoom_")]
zs = []
for (na, wa), (nb, wb) in zip(zoom, zoom[1:]):
    A, B = lum(load(na)), lum(load(nb))
    H, W = A.shape
    r = wa / wb  # <1
    small = np.asarray(Image.fromarray(A).resize((round(W * r), round(H * r)), Image.BILINEAR))
    h, w = small.shape
    y0, x0 = (H - h) // 2, (W - w) // 2
    crop = B[y0:y0 + h, x0:x0 + w]
    m = 6
    d = np.abs(blur(small, 2) - blur(crop, 2))[m:-m, m:-m]
    zs.append(dict(frm=na, to=nb, half_w=wb, err=float(d.mean()), p95=float(np.percentile(d, 95))))
med = np.median([z["err"] for z in zs])
for z in zs:
    z["pop"] = z["err"] / med
res["zoom"] = zs

# 2. pan continuity + screen-locked change heatmap.
pans = {}
for s in shots:
    if s[0].startswith("p") and s[0][1].isdigit():
        pans.setdefault(s[0].split("_")[0], []).append(s[0])
res["pan"] = {}
for tag, names in pans.items():
    frames = [lum(load(n)) for n in names]
    H, W = frames[0].shape
    # find shift sign/magnitude on the first pair by search near 0.06*W
    exp = 0.06 * W
    best = None
    for sx in range(-int(exp * 1.5), int(exp * 1.5) + 1):
        a, b = frames[0], frames[1]
        if sx >= 0:
            d = np.abs(a[:, sx:] - b[:, :W - sx])
        else:
            d = np.abs(a[:, :W + sx] - b[:, -sx:])
        e = d.mean()
        if best is None or e < best[0]:
            best = (e, sx)
    sx = best[1]
    heat = np.zeros((H, W), np.float32)
    cnt = np.zeros((H, W), np.float32)
    errs = []
    for a, b in zip(frames, frames[1:]):
        if sx >= 0:
            d = np.abs(blur(a[:, sx:], 1) - blur(b[:, :W - sx], 1))
            heat[:, :W - sx] += d
            cnt[:, :W - sx] += 1
        else:
            d = np.abs(blur(a[:, :W + sx], 1) - blur(b[:, -sx:], 1))
            heat[:, -sx:] += d
            cnt[:, -sx:] += 1
        errs.append(float(d.mean()))
    heat = heat / np.maximum(cnt, 1)
    # "screen-locked" share: change concentrated in a few pixels (seams) vs everywhere
    thr = np.percentile(heat, 99)
    res["pan"][tag] = dict(shift_px=sx, mean_err=float(np.mean(errs)), max_err=float(np.max(errs)),
                           p99_heat=float(thr), mean_heat=float(heat.mean()))
    hv = np.clip(heat / max(np.percentile(heat, 99.5), 1) * 255, 0, 255).astype(np.uint8)
    Image.fromarray(hv).save(f"{od}/panheat-{tag}.png")

# 3. per-frame image stats.
def stats(a):
    q = (a // 8).astype(np.int32)
    keys = q[..., 0] * 1024 + q[..., 1] * 32 + q[..., 2]
    l = lum(a)
    mx, mn = a.max(-1).astype(np.float32), a.min(-1).astype(np.float32)
    sat = (mx - mn) / np.maximum(mx, 1)
    g = (a[..., 1] > a[..., 0]) & (a[..., 1] > a[..., 2])
    # void: the light sky-blue outside the world
    void = (a[..., 2] > 200) & (a[..., 1] > 170) & (a[..., 0] > 140)
    gx = np.abs(np.diff(l, axis=1)) > 18
    return dict(colours=int(len(np.unique(keys))), lum_mean=float(l.mean()), lum_std=float(l.std()),
                sat=float(sat.mean()), green=float(g.mean()), void=float(void.mean()),
                edges=float(gx.mean()))

res["frames"] = {}
for s in shots:
    if s[0].startswith(("zoom_", "pitch", "turn")):
        res["frames"][s[0]] = dict(half_w=float(s[1]), yaw=float(s[2]), pitch=float(s[3]), **stats(load(s[0])))
res["refs"] = {}
for p in glob.glob(f"{refs_dir}/*.png") if refs_dir else []:
    res["refs"][os.path.basename(p)] = stats(np.asarray(Image.open(p).convert("RGB")))
json.dump(res, open(f"{od}/metrics.json", "w"), indent=1)
for z in zs:
    print(f"zoom {z['half_w']:8.0f}  err {z['err']:5.2f}  pop {z['pop']:4.1f}")
for t, v in res["pan"].items():
    print("pan", t, v)
