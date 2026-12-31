"""Compare trusted untrimmed fixtures via the nurbs example and nurbs_probe.

Compare the sampled attributes at each knot UV and count oriented triangles.
A tied diagonal can round in either direction, so the exact triangle list
is recorded separately from agreement on the sampled grid.
"""
import argparse
import collections
import math
from pathlib import Path
import subprocess


def corners(probe, path, detail, obj):
    text = subprocess.check_output([probe, path, str(detail)], text=True)
    parsed = {"v": [], "vn": [], "vt": []}
    name = None
    for line in text.splitlines():
        tag, *items = line.split()
        if tag == "o":
            name, = items
        elif obj and tag in parsed:
            parsed[tag].append(tuple(map(float, items)))
        elif obj and tag == "l":
            for vertex in items:
                i = int(vertex)-1
                assert i >= 0
                yield name, parsed["v"][i]
        elif obj:
            assert tag == "f" and len(items) == 3
            for vertex in items:
                p, t, n = [int(x) - 1 for x in vertex.split("/")]
                assert p == t == n and p >= 0
                yield name, parsed["v"][p] + parsed["vn"][n] + parsed["vt"][t]
        else:
            yield name, tuple(map(float, line.split()))


def read(rows):
    samples = {}
    curves = collections.defaultdict(list)
    counts = collections.Counter()
    triangles = []
    face = []
    for name, point in rows:
        assert name and all(map(math.isfinite, point))
        if name.startswith("Curve_"):
            assert len(point) == 3
            curves[name].append(point)
            continue
        assert len(point) == 8
        key = name, round(point[6], 12), round(point[7], 12)
        assert samples.setdefault(key, point) == point
        face.append(key)
        if len(face) == 3:
            a, b, c = face
            area = (b[1]-a[1])*(c[2]-a[2]) - (c[1]-a[1])*(b[2]-a[2])
            assert area > 0, (name, face)
            counts[name] += 1
            triangles.append(tuple(face))
            face = []
    assert not face and (triangles or curves)
    return samples, counts, triangles, curves


def compare(args, path):
    rust, rc, rt, curves = read(corners(args.example, path, args.detail, True))
    ref, cc, ct, lines = read(corners(args.probe, path, args.detail, False))
    assert rc == cc, (path, rc, cc)
    assert rust.keys() == ref.keys(), (path, list(rust.keys() ^ ref.keys())[:8])
    assert curves.keys() == lines.keys()
    for name in lines:
        assert len(curves[name]) == len(lines[name])
        diff = max(abs(a-b) for p,q in zip(curves[name], lines[name]) for a,b in zip(p,q))
        print(path.name, name, len(lines[name]), format(diff, ".4g"), flush=True)
        assert diff <= args.tolerance
    if not rust:
        return
    delta = [max(abs(rust[k][i]-ref[k][i]) for k in rust) for i in range(8)]
    worst = max(delta[:3]), max(delta[3:6]), max(delta[6:])
    print(path.name, len(rust), len(rt), *(format(d, ".4g") for d in worst),
          sum(a != b for a, b in zip(rt, ct)), flush=True)
    assert max(worst) <= args.tolerance, (path, worst)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("example", type=Path)
    parser.add_argument("probe", type=Path)
    parser.add_argument("files", nargs="+", type=Path)
    parser.add_argument("--detail", type=int, default=4, choices=range(1, 65))
    parser.add_argument("--tolerance", type=float, default=1e-10)
    options = parser.parse_args()
    print("file samples triangles max_position max_normal max_uv changed_triangles")
    for fixture in options.files:
        compare(options, fixture)
