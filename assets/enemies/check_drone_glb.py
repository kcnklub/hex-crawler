"""Check a drone glb against what the game needs: one mesh named Drone with one primitive and one
material, the attributes the loader reads, the triangle budget, and the size.

python3 check_drone_glb.py <path to drone.glb>
glTF is Y-up, so height is Y and the plan is X and Z.
"""
import json, math, struct, sys

data = open(sys.argv[1], "rb").read()
magic, _, _ = struct.unpack_from("<III", data, 0)
assert magic == 0x46546C67, "not a glb"
json_len, _ = struct.unpack_from("<II", data, 12)
gltf = json.loads(data[20:20 + json_len])
bin_start = 20 + json_len + 8

meshes = gltf["meshes"]
assert len(meshes) == 1, f"{len(meshes)} meshes"
assert meshes[0].get("name") == "Drone", f"mesh is named {meshes[0].get('name')}"
prims = meshes[0]["primitives"]
assert len(prims) == 1, f"{len(prims)} primitives"
p = prims[0]
for attr in ("POSITION", "NORMAL", "TEXCOORD_0"):
    assert attr in p["attributes"], f"missing {attr}"
assert "indices" in p, "missing indices"
materials = len(gltf.get("materials", []))
assert materials == 1, f"{materials} materials"

tris = gltf["accessors"][p["indices"]]["count"] // 3
pos = gltf["accessors"][p["attributes"]["POSITION"]]
view = gltf["bufferViews"][pos["bufferView"]]
start = bin_start + view.get("byteOffset", 0) + pos.get("byteOffset", 0)
stride = view.get("byteStride", 12)
verts = [struct.unpack_from("<3f", data, start + i * stride) for i in range(pos["count"])]
lo = [min(v[i] for v in verts) for i in range(3)]
hi = [max(v[i] for v in verts) for i in range(3)]
height = hi[1] - lo[1]
plan_r = max(math.hypot(v[0], v[2]) for v in verts)

print(f"CHECK mesh=Drone primitives=1 materials={materials} tris={tris}")
print(f"CHECK height={height:.3f} ymin={lo[1]:.4f} plan_r={plan_r:.3f}")
assert 1500 <= tris <= 3000, "triangle budget is 1500 to 3000"
assert 0.55 <= height <= 0.65, "height must be 0.55 to 0.65"
assert abs(lo[1]) < 1e-3, "origin must be at the base bottom"
assert plan_r <= 0.25, "must fit a 0.5 wide slot"
print("CHECK ok")
