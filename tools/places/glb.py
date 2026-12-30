"""The glTF container shared by the baked scenery and the measured obstacles."""
import io
import json
import struct

from PIL import Image


class Glb:
    def __init__(self, name, generator="oxel tools/places/pack.py"):
        self.data = bytearray()
        self.json = {"asset": {"version": "2.0", "generator": generator}, "scene": 0,
                     "scenes": [{"name": name, "nodes": []}], "nodes": [], "meshes": [], "accessors": [],
                     "bufferViews": [], "materials": [], "textures": [], "images": [],
                     "samplers": [{"magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 10497}]}

    def view(self, data, target=None):
        self.data += b"\0" * (-len(self.data) % 4)
        view = {"buffer": 0, "byteOffset": len(self.data), "byteLength": len(data)}
        if target:
            view["target"] = target
        self.data += data
        self.json["bufferViews"].append(view)
        return len(self.json["bufferViews"]) - 1

    def numbers(self, array, bounds=False):
        """Floats for corners, or indices."""
        if array.ndim == 1:
            array = array.astype("<u2" if array.max() < 65535 else "<u4")
            entry = {"componentType": 5123 if array.itemsize == 2 else 5125, "type": "SCALAR"}
        else:
            array = array.astype("<f4")
            entry = {"componentType": 5126, "type": f"VEC{array.shape[1]}"}
        entry |= {"bufferView": self.view(array.tobytes(), 34963 if array.ndim == 1 else 34962), "count": len(array)}
        if bounds:
            entry |= {"min": array.min(0).tolist(), "max": array.max(0).tolist()}
        self.json["accessors"].append(entry)
        return len(self.json["accessors"]) - 1

    def picture(self, pixels, quality, whole=False):
        file = io.BytesIO()
        Image.fromarray(pixels).save(file, "JPEG", quality=quality, optimize=True, subsampling=0 if whole else 2)
        self.json["images"].append({"mimeType": "image/jpeg", "bufferView": self.view(file.getvalue())})
        self.json["textures"].append({"sampler": 0, "source": len(self.json["images"]) - 1})
        return {"index": len(self.json["textures"]) - 1}

    def add(self, name, primitive):
        self.json["meshes"].append({"name": name, "primitives": [primitive]})
        self.json["nodes"].append({"name": name, "mesh": len(self.json["meshes"]) - 1})
        self.json["scenes"][0]["nodes"].append(len(self.json["nodes"]) - 1)

    def write(self, path):
        self.data += b"\0" * (-len(self.data) % 4)
        self.json["buffers"] = [{"byteLength": len(self.data)}]
        text = json.dumps(self.json, separators=(",", ":")).encode()
        text += b" " * (-len(text) % 4)
        size = 12 + 8 + len(text) + 8 + len(self.data)
        path.write_bytes(struct.pack("<III", 0x46546C67, 2, size) + struct.pack("<II", len(text), 0x4E4F534A) + text
                         + struct.pack("<II", len(self.data), 0x004E4942) + self.data)
