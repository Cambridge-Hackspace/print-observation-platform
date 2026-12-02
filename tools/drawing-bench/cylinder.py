"""A 40 mm cylinder, 60 mm tall, as ASCII STL: 300 layers at 0.2 mm, with
curves for the drawing to keep (#95's bench).

    cylinder.py OUT.stl
"""

import math
import sys

R, H, N = 20.0, 60.0, 96
ring = [(R * math.cos(2 * math.pi * i / N), R * math.sin(2 * math.pi * i / N)) for i in range(N)]
out = ["solid cylinder"]


def facet(a, b, c):
    out.extend([" facet normal 0 0 0", "  outer loop"])
    out.extend(f"   vertex {x:.4f} {y:.4f} {z:.4f}" for x, y, z in (a, b, c))
    out.extend(["  endloop", " endfacet"])


for i in range(N):
    (x0, y0), (x1, y1) = ring[i], ring[(i + 1) % N]
    facet((0, 0, 0), (x1, y1, 0), (x0, y0, 0))
    facet((0, 0, H), (x0, y0, H), (x1, y1, H))
    facet((x0, y0, 0), (x1, y1, 0), (x1, y1, H))
    facet((x0, y0, 0), (x1, y1, H), (x0, y0, H))
out.append("endsolid cylinder")
with open(sys.argv[1], "w") as f:
    f.write("\n".join(out) + "\n")
