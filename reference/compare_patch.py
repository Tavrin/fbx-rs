"""Compare static source-space Patch samples in a trusted SDK control file.

Pass the OBJ from the Rust nurbs example and its matching FBX2glTF geometry.
Expects one untransformed centimetre-space control grid, one glTF primitive,
a sibling buffer.bin and FBX2glTF 0.9.7's UV convention. Does not read
paths from glTF data, apply skinning, or assume identical quad diagonals.
"""
import argparse
import json
import math
from pathlib import Path
import struct


def grid(xyz, normals, uv, faces):
    samples = {}
    assert len(xyz) == len(normals) == len(uv) > 0
    for p, n, pair in zip(xyz, normals, uv):
        key = tuple(round(v, 6) for v in pair)
        value = tuple(p) + tuple(n) + tuple(pair)
        assert len(value) == 8 and all(map(math.isfinite, value))
        assert key not in samples
        samples[key] = value
    assert faces
    for face in faces:
        assert all(0 <= i < len(uv) for i in face)
        (a, b), (c, d), (e, f) = [uv[i] for i in face]
        assert (c-a)*(f-b) < (d-b)*(e-a), "unexpected patch winding"
    return samples, len(faces)


def rust_mesh(path):
    vertices = {"v": [], "vn": [], "vt": []}
    faces = []
    for line in path.read_text().splitlines():
        tag, *items = line.split()
        if tag in vertices:
            vertices[tag].append(tuple(map(float, items)))
        elif tag == "f":
            face = []
            for group in items:
                i, j, k = map(int, group.split("/"))
                assert i == j == k
                face.append(i-1)
            faces.append(face)
    return grid(vertices["v"], vertices["vn"], vertices["vt"], faces)


def sdk_mesh(path):
    doc = json.loads(path.read_text())
    data = (path.parent / "buffer.bin").read_bytes()
    mesh, = doc["meshes"]
    part, = mesh["primitives"]

    def read(index):
        accessor = doc["accessors"][index]
        view = doc["bufferViews"][accessor["bufferView"]]
        assert view["buffer"] == 0
        start = view.get("byteOffset", 0) + accessor.get("byteOffset", 0)
        code = {5123: "H", 5125: "I", 5126: "f"}[accessor["componentType"]]
        width = {"SCALAR": 1, "VEC2": 2, "VEC3": 3}[accessor["type"]]
        layout = struct.Struct("<" + code * width)
        stride = view.get("byteStride", layout.size)
        return [layout.unpack_from(data, start + i*stride) for i in range(accessor["count"])]

    attr = part["attributes"]
    xyz = [tuple(x*100 for x in p) for p in read(attr["POSITION"])]
    uv = [(u, 1-v) for u, v in read(attr["TEXCOORD_0"])]
    indices = [i for i, in read(part["indices"])]
    faces = [indices[i:i+3] for i in range(0, len(indices), 3)]
    return grid(xyz, read(attr["NORMAL"]), uv, faces)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("obj", type=Path)
    parser.add_argument("gltf", type=Path)
    args = parser.parse_args()
    candidate, triangles = rust_mesh(args.obj)
    reference, expected = sdk_mesh(args.gltf)
    assert triangles == expected
    assert candidate.keys() == reference.keys()
    delta = [max(abs(candidate[k][i]-reference[k][i]) for k in reference) for i in range(8)]
    worst = max(delta[:3]), max(delta[3:6]), max(delta[6:])
    print(args.obj.name, len(candidate), triangles, *worst)
    assert worst[0] <= 5e-6 and max(worst[1:]) <= 1e-6
