"""Writes the one GLB layout that `src/draw/asset.rs` reads.

Skinned meshes whose bones have no turn at rest, 16-bit normals and texture
coordinates (KHR_mesh_quantization), one tight view for each accessor.
"""
import json
import struct

import numpy as np

# The weave repeats this often over the whole range of its coordinates, in `src/draw/figure.wgsl` too.
TILES = 128


class Glb:
    def __init__(self):
        self.bin = bytearray()
        self.json = {
            "asset": {"version": "2.0", "generator": "oxel-walker person.py"},
            "extensionsUsed": ["KHR_mesh_quantization"],
            "extensionsRequired": ["KHR_mesh_quantization"],
            "scene": 0, "scenes": [{"nodes": []}], "nodes": [], "meshes": [], "skins": [],
            "accessors": [], "bufferViews": [], "materials": [], "textures": [], "images": [],
        }

    def view(self, data, target=None):
        self.bin += b"\0" * (-len(self.bin) % 4)
        v = {"buffer": 0, "byteOffset": len(self.bin), "byteLength": len(data)}
        if target:
            v["target"] = target
        self.bin += data
        self.json["bufferViews"].append(v)
        return len(self.json["bufferViews"]) - 1

    def field(self, array, component, kind, normalized=False, target=34962, bounds=False):
        a = {"bufferView": self.view(array.tobytes(), target), "componentType": component,
             "count": len(array), "type": kind}
        if normalized:
            a["normalized"] = True
        if bounds:
            a["min"], a["max"] = array.min(0).tolist(), array.max(0).tolist()
        self.json["accessors"].append(a)
        return len(self.json["accessors"]) - 1

    def bones(self, joints):
        """joints: (name, index of the parent or None, head) in the engine's axes."""
        nodes = self.json["nodes"]
        inverse = []
        for name, parent, head in joints:
            base = joints[parent][2] if parent is not None else (0, 0, 0)
            nodes.append({"name": name, "translation": [float(a - b) for a, b in zip(head, base)]})
            if parent is not None:
                nodes[parent].setdefault("children", []).append(len(nodes) - 1)
            m = np.eye(4, dtype="<f4")
            m[3, :3] = -np.asarray(head)
            inverse.append(m)
        matrices = np.stack(inverse).reshape(len(joints), 16)
        self.json["scenes"][0]["nodes"].append(0)
        self.json["skins"].append({"joints": list(range(len(joints))), "skeleton": 0,
                                   "inverseBindMatrices": self.field(matrices, 5126, "MAT4", target=None)})

    def material(self, name, base, finish, normal, holes=False):
        """Three encoded images as (mime, bytes)."""
        def texture(image):
            self.json["images"].append({"mimeType": image[0], "bufferView": self.view(image[1])})
            self.json["textures"].append({"source": len(self.json["images"]) - 1})
            return {"index": len(self.json["textures"]) - 1}
        b, f, n = texture(base), texture(finish), texture(normal)
        m = {"name": name, "pbrMetallicRoughness": {"baseColorTexture": b, "metallicRoughnessTexture": f},
             "normalTexture": n, "occlusionTexture": dict(f)}
        if holes:
            m["alphaMode"], m["alphaCutoff"] = "MASK", 0.5
        self.json["materials"].append(m)

    def mesh(self, name, parts, skinned=True):
        """parts: dicts with kind, material, position, normal, tangent, uv, joints, weights, indices,
        and for the shader detail (texture coordinates of the weave), weave (which one) and shade (0 to 1).
        A part that cloth physics may move has its name in "loose"."""
        made = []
        for p in parts:
            short = lambda a: np.round(np.clip(a, -1, 1) * 32767).astype("<i2")
            normal = np.concatenate([p["normal"], np.zeros((len(p["normal"]), 1))], 1)
            tiny = lambda a: np.round(np.clip(a, -1, 1) * 127).astype("i1")
            weights = whole(p["weights"])
            indices = p["indices"].reshape(-1).astype("<u4" if len(p["position"]) > 65535 else "<u2")
            if len(p["detail"]) and not 0 <= p["detail"].min() <= p["detail"].max() <= TILES:
                raise ValueError(f"{name}: the weave runs from {p['detail'].min():.1f} to {p['detail'].max():.1f}, and has {TILES} tiles")
            made.append({
                "material": p["material"], "extras": {"kind": p["kind"]} | ({"loose": p["loose"]} if p.get("loose") else {}),
                "attributes": {
                    "POSITION": self.field(p["position"].astype("<f4"), 5126, "VEC3", bounds=True),
                    # Four numbers keep the stride a multiple of four.
                    "NORMAL": self.field(short(normal), 5122, "VEC4", True),
                    "TANGENT": self.field(tiny(p["tangent"]), 5120, "VEC4", True),
                    "TEXCOORD_0": self.field(np.round(np.clip(p["uv"], 0, 1) * 65535).astype("<u2"), 5123, "VEC2", True),
                    "TEXCOORD_1": self.field(np.round(p["detail"] / TILES * 65535).astype("<u2"), 5123, "VEC2", True),
                    "_COVER": self.field(np.stack([np.round(np.clip(p["shade"], 0, 1) * 255), p["weave"], 0 * p["shade"], 0 * p["shade"]], 1).astype("u1"),
                                         5121, "VEC4"),
                    "JOINTS_0": self.field(p["joints"].astype("u1"), 5121, "VEC4"),
                    "WEIGHTS_0": self.field(weights, 5121, "VEC4", True),
                },
                "indices": self.field(indices, 5125 if len(p["position"]) > 65535 else 5123, "SCALAR", target=34963),
            })
        self.json["meshes"].append({"name": name, "primitives": made})
        node = {"name": name, "mesh": len(self.json["meshes"]) - 1}
        if skinned:
            node["skin"] = 0
        self.json["nodes"].append(node)
        self.json["scenes"][0]["nodes"].append(len(self.json["nodes"]) - 1)

    def hairs(self, name, p):
        """One point for each hair, which the program makes a blade of three triangles from:
        `position` of the root, `way` to the middle and to the tip and `side` half across, metres."""
        fine = lambda a: np.round(np.clip(a / 0.02, -1, 1) * 32767).astype("<i2")
        pad = np.zeros((len(p["position"]), 1))
        self.json["meshes"].append({"name": name, "primitives": [{
            "mode": 0, "material": p["material"], "extras": {"kind": p["kind"]},
            "attributes": {
                "POSITION": self.field(p["position"].astype("<f4"), 5126, "VEC3", bounds=True),
                "NORMAL": self.field(np.round(np.concatenate([p["normal"], pad], 1) * 32767).astype("<i2"), 5122, "VEC4", True),
                "_MIDDLE": self.field(np.concatenate([fine(p["middle"]), fine(pad)], 1), 5122, "VEC4", True),
                "_TIP": self.field(np.concatenate([fine(p["tip"]), fine(pad)], 1), 5122, "VEC4", True),
                "_SIDE": self.field(np.concatenate([fine(p["side"] * 20), fine(pad)], 1), 5122, "VEC4", True),
                "TEXCOORD_0": self.field(np.round(np.clip(p["uv"], 0, 1) * 65535).astype("<u2"), 5123, "VEC2", True),
                "JOINTS_0": self.field(p["joints"].astype("u1"), 5121, "VEC4"),
                "WEIGHTS_0": self.field(whole(p["weights"]), 5121, "VEC4", True),
            }}]})

    def write(self, path):
        self.bin += b"\0" * (-len(self.bin) % 4)
        self.json["buffers"] = [{"byteLength": len(self.bin)}]
        text = json.dumps(self.json, separators=(",", ":")).encode()
        text += b" " * (-len(text) % 4)
        size = 12 + 8 + len(text) + 8 + len(self.bin)
        with open(path, "wb") as f:
            f.write(struct.pack("<4sII", b"glTF", 2, size))
            f.write(struct.pack("<I4s", len(text), b"JSON") + text)
            f.write(struct.pack("<I4s", len(self.bin), b"BIN\0") + self.bin)
        return size


def whole(weights):
    """Weights as parts of 255 that add up to it, largest first."""
    w = weights / np.maximum(weights.sum(1, keepdims=True), 1e-9)
    out = np.round(w * 255).astype(int)
    out[:, 0] += 255 - out.sum(1)
    return out.clip(0, 255).astype("u1")
