"""Writes the look-audit camera sweep (shots.txt) for `worldgen-viewer --cdlod-sweep`.

Lines are `name half_width_m yaw pitch dx dz`. The sweep covers what a player does:
zoom (48 steps, 200 m to 20 km half-width, about 10% apart), pan (16 steps of 6% of the view
width along the screen's x axis, at four zooms), turn (8 steps) and tilt (5 pitches).
"""
import math
import sys

lines = []
n = 48
for i in range(n):
    lines.append(f"zoom_{i:02d} {200 * 100 ** (i / (n - 1)):.1f} 45 36 0 0")
yaw, pitch = math.radians(45), math.radians(36)
# Camera right vector on the ground (see FloatingOrigin::ortho_view_proj).
fx, fz = -math.cos(pitch) * math.sin(yaw), -math.cos(pitch) * math.cos(yaw)
rx, rz = -fz, fx
norm = math.hypot(rx, rz)
rx, rz = rx / norm, rz / norm
for tag, hw in [("p300", 300), ("p1500", 1500), ("p3000", 3000), ("p9000", 9000)]:
    for k in range(16):
        d = k * 0.06 * hw
        lines.append(f"{tag}_{k:02d} {hw} 45 36 {rx * d:.2f} {rz * d:.2f}")
for hw in (300, 3000):
    for y in range(0, 360, 45):
        lines.append(f"turn{hw}_{y:03d} {hw} {y} 36 0 0")
for hw in (300, 1500):
    for p in (20, 28, 36, 45, 60):
        lines.append(f"pitch{hw}_{p} {hw} 45 {p} 0 0")
open(sys.argv[1] if len(sys.argv) > 1 else "shots.txt", "w").write("\n".join(lines) + "\n")
