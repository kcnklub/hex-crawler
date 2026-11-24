"""Floor_Tri and Floor_Rhombus: hex floor tiles whose seams glow a neutral white for the game to tint per map piece.

blender -b --factory-startup -P build_floor.py -- <outdir> [fast]
  fast: skip UVs, bake and export; render the previews with the procedural materials.
"""
import bpy, bmesh, math, os, random, sys
from mathutils import Vector

ARGS = sys.argv[sys.argv.index("--") + 1:]
OUT = os.path.abspath(ARGS[0])
FAST = "fast" in ARGS[1:]

bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
col = bpy.data.collections.new("Floor")
scene.collection.children.link(col)

# Game hex: circumradius 1.0, corners on the ±Y axis, centres √3 apart.
SLAB_R = 0.97
GRID_R = 0.94  # raised tiles stay inside this, leaving a dark stone rim
BOTTOM = -0.058
CHAMFER = 0.008
N = 5  # cells along each sextant edge, as on the wall bases
TRI_SHRINK = 0.88
RHOMBUS_SHRINK = 0.91
RIM_TRI_SHRINK = 0.86
TILE_SINK = 0.002  # tile bottoms sit just inside the plate so nothing is coplanar
LIT_CHANCE = 0.03


def new_mat(name):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    nt = m.node_tree
    b = next(n for n in nt.nodes if n.type == "BSDF_PRINCIPLED")
    return m, nt, b


def stone_mat(name, dark, light, edge, ao_strength=0.85):
    """Dark stone: mottled by noise, darker in crevices (AO), paler on worn edges (bevel normal)."""
    m, nt, b = new_mat(name)
    N_, L = nt.nodes, nt.links
    noise = N_.new("ShaderNodeTexNoise")
    noise.inputs["Scale"].default_value = 6.0
    noise.inputs["Detail"].default_value = 8.0
    mottle = N_.new("ShaderNodeValToRGB")
    mottle.color_ramp.elements[0].color = dark
    mottle.color_ramp.elements[1].color = light
    mottle.color_ramp.elements[0].position = 0.35
    mottle.color_ramp.elements[1].position = 0.7
    L.new(noise.outputs["Fac"], mottle.inputs["Fac"])
    bev = N_.new("ShaderNodeBevel")
    bev.inputs["Radius"].default_value = 0.008
    geo = N_.new("ShaderNodeNewGeometry")
    dot = N_.new("ShaderNodeVectorMath")
    dot.operation = "DOT_PRODUCT"
    L.new(bev.outputs["Normal"], dot.inputs[0])
    L.new(geo.outputs["Normal"], dot.inputs[1])
    edge_mask = N_.new("ShaderNodeMapRange")
    edge_mask.inputs["From Min"].default_value = 0.98
    edge_mask.inputs["From Max"].default_value = 0.8
    L.new(dot.outputs["Value"], edge_mask.inputs["Value"])
    worn = N_.new("ShaderNodeMix")
    worn.data_type = "RGBA"
    L.new(edge_mask.outputs["Result"], worn.inputs["Factor"])
    L.new(mottle.outputs["Color"], worn.inputs["A"])
    worn.inputs["B"].default_value = edge
    ao = N_.new("ShaderNodeAmbientOcclusion")
    ao.inputs["Distance"].default_value = 0.06
    shade = N_.new("ShaderNodeMix")
    shade.data_type = "RGBA"
    shade.blend_type = "MULTIPLY"
    shade.inputs["Factor"].default_value = ao_strength
    L.new(worn.outputs["Result"], shade.inputs["A"])
    L.new(ao.outputs["AO"], shade.inputs["B"])
    L.new(shade.outputs["Result"], b.inputs["Base Color"])
    b.inputs["Roughness"].default_value = 0.6
    return m, nt, b


def glow(nt, b, base):
    """Neutral emission times the object's colour, so a preview object can tint it and the bake (white objects) stays neutral."""
    noise = nt.nodes.new("ShaderNodeTexNoise")
    noise.inputs["Scale"].default_value = 3.0
    ramp = nt.nodes.new("ShaderNodeValToRGB")
    ramp.color_ramp.elements[0].color = (base * 0.8, base * 0.8, base * 0.8, 1)
    ramp.color_ramp.elements[1].color = (base, base, base, 1)
    nt.links.new(noise.outputs["Fac"], ramp.inputs["Fac"])
    ao = nt.nodes.new("ShaderNodeAmbientOcclusion")
    ao.inputs["Distance"].default_value = 0.03
    dim = nt.nodes.new("ShaderNodeMix")
    dim.data_type = "RGBA"
    dim.blend_type = "MULTIPLY"
    dim.inputs["Factor"].default_value = 0.45
    nt.links.new(ramp.outputs["Color"], dim.inputs["A"])
    nt.links.new(ao.outputs["AO"], dim.inputs["B"])
    info = nt.nodes.new("ShaderNodeObjectInfo")
    tint = nt.nodes.new("ShaderNodeMix")
    tint.data_type = "RGBA"
    tint.blend_type = "MULTIPLY"
    tint.inputs["Factor"].default_value = 1.0
    nt.links.new(dim.outputs["Result"], tint.inputs["A"])
    nt.links.new(info.outputs["Color"], tint.inputs["B"])
    nt.links.new(tint.outputs["Result"], b.inputs["Emission Color"])
    b.inputs["Emission Strength"].default_value = 1.0


stone, _, _ = stone_mat("Stone", (0.022, 0.023, 0.026, 1), (0.065, 0.066, 0.072, 1), (0.3, 0.3, 0.32, 1))
seam, seam_nt, seam_b = stone_mat("Seam", (0.05, 0.05, 0.052, 1), (0.09, 0.09, 0.095, 1), (0.12, 0.12, 0.125, 1), 0.6)
glow(seam_nt, seam_b, 1.0)
lit, lit_nt, lit_b = stone_mat("Lit", (0.05, 0.05, 0.052, 1), (0.09, 0.09, 0.095, 1), (0.2, 0.2, 0.21, 1), 0.6)
glow(lit_nt, lit_b, 0.6)
MATS = [stone, seam, lit]
STONE, SEAM, LIT = range(3)


def hex_pts(r, z=0.0):
    return [Vector((r * math.cos(math.radians(90 + 60 * k)), r * math.sin(math.radians(90 + 60 * k)), z))
            for k in range(6)]


def tile_prism(b, pts, h, mi):
    """Raised tile: polygon `pts` (at z=0) from just under the plate up to h. The bottom face is left
    off; it sits inside the plate where nothing can see it."""
    pts = [Vector((p.x, p.y, 0.0)) for p in pts]
    if (pts[1] - pts[0]).cross(pts[2] - pts[0]).z < 0:
        pts = pts[::-1]
    v0 = [b.verts.new(p - Vector((0, 0, TILE_SINK))) for p in pts]
    v1 = [b.verts.new(p + Vector((0, 0, h))) for p in pts]
    faces = [b.faces.new(v1)]
    k = len(pts)
    for i in range(k):
        j = (i + 1) % k
        faces.append(b.faces.new((v0[i], v0[j], v1[j], v1[i])))
    for f in faces:
        f.material_index = mi


def slab(b):
    """The hex slab: chamfered top and bottom edges, a stone rim, and the glowing plate inside GRID_R."""
    rings = [hex_pts(SLAB_R - CHAMFER, BOTTOM), hex_pts(SLAB_R, BOTTOM + CHAMFER),
             hex_pts(SLAB_R, -CHAMFER), hex_pts(SLAB_R - CHAMFER, 0.0), hex_pts(GRID_R, 0.0)]
    vs = [[b.verts.new(p) for p in r] for r in rings]
    faces = [b.faces.new(vs[0][::-1])]
    for a, c in zip(vs, vs[1:]):
        for i in range(6):
            j = (i + 1) % 6
            faces.append(b.faces.new((a[i], a[j], c[j], c[i])))
    for f in faces:
        f.material_index = STONE
    b.faces.new(vs[-1]).material_index = SEAM


def tri_cells(P0, P1, P2):
    """Up and down triangles tiling P0 P1 P2, plus the rhombi that pair each up with its down."""
    ux, uy = (P1 - P0) / N, (P2 - P0) / N
    ups, downs, rhombi = [], [], []
    for i in range(N):
        for j in range(N - i):
            p0 = P0 + ux * i + uy * j
            ups.append([p0, p0 + ux, p0 + uy])
            if i + j < N - 1:
                downs.append([p0 + ux, p0 + ux + uy, p0 + uy])
                rhombi.append([p0, p0 + ux, p0 + ux + uy, p0 + uy])
            else:
                rhombi.append(None)  # rim triangle stays a triangle
    return ups, downs, rhombi


def shrink(poly, amount):
    c = sum(poly, Vector()) / len(poly)
    return [c + (p - c) * amount for p in poly]


def tile_height(rng):
    r = rng.random()
    return 0.013 + rng.uniform(0, 0.004) - (0.005 if r < 0.06 else 0.0)


def floor_tile(name, pattern, seed):
    rng = random.Random(seed)
    b = bmesh.new()
    slab(b)
    corners = hex_pts(GRID_R)
    centre = Vector()
    for k in range(6):
        ups, downs, rhombi = tri_cells(centre, corners[k], corners[(k + 1) % 6])
        if pattern == "tri":
            cells = [(t, TRI_SHRINK) for t in ups + downs]
        else:
            cells = [(r, RHOMBUS_SHRINK) if r else (u, RIM_TRI_SHRINK) for u, r in zip(ups, rhombi)]
        for poly, s in cells:
            mi = LIT if rng.random() < LIT_CHANCE else STONE
            tile_prism(b, shrink(poly, s), tile_height(rng), mi)
    me = bpy.data.meshes.new(name)
    b.to_mesh(me)
    b.free()
    for m in MATS:
        me.materials.append(m)
    o = bpy.data.objects.new(name, me)
    col.objects.link(o)
    return o


def verify(o):
    """Triangle count, heights, and the signed volume of every connected shell (tiles are open at the
    bottom, so each is closed against the plane z=-TILE_SINK by counting the missing cap)."""
    me = o.data
    me.calc_loop_triangles()
    bm = bmesh.new()
    bm.from_mesh(me)
    seen, inverted, shells = set(), 0, 0
    for f0 in bm.faces:
        if f0.index in seen:
            continue
        stack, shell = [f0], []
        seen.add(f0.index)
        while stack:
            f = stack.pop()
            shell.append(f)
            for e in f.edges:
                for g in e.link_faces:
                    if g.index not in seen:
                        seen.add(g.index)
                        stack.append(g)
        shells += 1
        # Shift every shell so its lowest point is the origin plane: an open bottom at z=lo then adds zero volume.
        lo = min(v.co.z for f in shell for v in f.verts)
        off = Vector((0, 0, lo))
        vol = 0.0
        for f in shell:
            vs = [v.co - off for v in f.verts]
            for i in range(1, len(vs) - 1):
                vol += vs[0].dot(vs[i].cross(vs[i + 1]))
        if vol <= 0:
            inverted += 1
    bm.free()
    zs = sorted({round(v.co.z, 4) for v in me.vertices})
    plan = max(v.co.xy.length for v in me.vertices)
    tops = [p.center.z for p in me.polygons if p.normal.z > 0.99 and p.center.z > 0.001]
    print(f"VERIFY {o.name} tris={len(me.loop_triangles)} verts={len(me.vertices)} shells={shells} "
          f"inverted={inverted} plan_r={plan:.3f} bottom={zs[0]} tile_tops=[{min(tops):.4f}, {max(tops):.4f}] "
          f"lit={sum(1 for p in me.polygons if p.material_index == LIT and p.normal.z > 0.99)}")


tiles = {"Floor_Tri": floor_tile("Floor_Tri", "tri", 7), "Floor_Rhombus": floor_tile("Floor_Rhombus", "rhombus", 13)}
for o in tiles.values():
    verify(o)

try:
    scene.render.engine = "CYCLES"
except TypeError as e:
    print(e)
scene.cycles.device = "CPU"

if not FAST:
    TEX = 2048
    scene.cycles.samples = 64
    # Bake side by side so neither tile's AO sees the other.
    tiles["Floor_Tri"].location = (-1.5, 0, 0)
    tiles["Floor_Rhombus"].location = (1.5, 0, 0)
    bpy.ops.object.select_all(action="DESELECT")
    for o in tiles.values():
        o.select_set(True)
    bpy.context.view_layer.objects.active = tiles["Floor_Tri"]
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.smart_project(angle_limit=math.radians(60), island_margin=0.003)
    bpy.ops.uv.pack_islands(margin=0.003, rotate=True)
    bpy.ops.object.mode_set(mode="OBJECT")

    def bake_into(img_name, bake_type, **kw):
        img = bpy.data.images.new(img_name, TEX, TEX, alpha=False)
        for m in MATS:
            nt = m.node_tree
            for n in [n for n in nt.nodes if n.type == "TEX_IMAGE"]:
                nt.nodes.remove(n)
            node = nt.nodes.new("ShaderNodeTexImage")
            node.image = img
            nt.nodes.active = node
            node.select = True
        bpy.ops.object.bake(type=bake_type, margin=6, use_clear=True, **kw)
        img.filepath_raw = f"{OUT}/blackstone_floor_{img_name}.png"
        img.file_format = "PNG"
        img.save()
        return img

    albedo = bake_into("albedo", "DIFFUSE", pass_filter={"COLOR"})
    emission = bake_into("emission", "EMIT")
    for img in (albedo, emission):
        for m in MATS:
            for n in [n for n in m.node_tree.nodes if n.type == "TEX_IMAGE"]:
                m.node_tree.nodes.remove(n)

    baked = bpy.data.materials.new("BlackstoneFloor")
    baked.use_nodes = True
    bnt = baked.node_tree
    pb = next(n for n in bnt.nodes if n.type == "BSDF_PRINCIPLED")
    ta = bnt.nodes.new("ShaderNodeTexImage"); ta.image = albedo
    te = bnt.nodes.new("ShaderNodeTexImage"); te.image = emission
    bnt.links.new(ta.outputs["Color"], pb.inputs["Base Color"])
    bnt.links.new(te.outputs["Color"], pb.inputs["Emission Color"])
    pb.inputs["Emission Strength"].default_value = 1.0
    pb.inputs["Roughness"].default_value = 0.55
    for o in tiles.values():
        o.location = (0, 0, 0)
        o.data.materials.clear()
        o.data.materials.append(baked)
    bpy.ops.object.select_all(action="DESELECT")
    for o in tiles.values():
        o.select_set(True)
    bpy.ops.export_scene.gltf(filepath=OUT + "/blackstone_floor.glb", use_selection=True, export_format="GLB")
    bpy.ops.wm.save_as_mainfile(filepath=OUT + "/blackstone_floor.blend")

    # Preview material: baked maps, emission tinted by the object's colour, albedo nudged toward it.
    preview = baked.copy()
    pnt = preview.node_tree
    ppb = next(n for n in pnt.nodes if n.type == "BSDF_PRINCIPLED")
    pta = next(n for n in pnt.nodes if n.type == "TEX_IMAGE" and n.image == albedo)
    pte = next(n for n in pnt.nodes if n.type == "TEX_IMAGE" and n.image == emission)
    info = pnt.nodes.new("ShaderNodeObjectInfo")
    em = pnt.nodes.new("ShaderNodeMix"); em.data_type = "RGBA"; em.blend_type = "MULTIPLY"
    em.inputs["Factor"].default_value = 1.0
    pnt.links.new(pte.outputs["Color"], em.inputs["A"])
    pnt.links.new(info.outputs["Color"], em.inputs["B"])
    pnt.links.new(em.outputs["Result"], ppb.inputs["Emission Color"])
    al = pnt.nodes.new("ShaderNodeMix"); al.data_type = "RGBA"; al.blend_type = "MULTIPLY"
    al.inputs["Factor"].default_value = 0.15
    pnt.links.new(pta.outputs["Color"], al.inputs["A"])
    pnt.links.new(info.outputs["Color"], al.inputs["B"])
    pnt.links.new(al.outputs["Result"], ppb.inputs["Base Color"])
    PREVIEW_MATS = [preview]
else:
    PREVIEW_MATS = None

# ---------- preview: a 3x3 patch at game spacing, three pieces tinted yellow, green and grey ----------
GLOW = 0.7
PIECES = {"yellow": (1.0, 0.72, 0.18), "green": (0.3, 1.0, 0.4), "grey": (0.6, 0.64, 0.7)}
patch = []
for r in (-1, 0, 1):
    for q in (-1, 0, 1):
        x = math.sqrt(3) * (q + r / 2)
        y = 1.5 * r
        piece = "yellow" if (r == 1 or (r == 0 and q == -1)) else "green" if q + r >= 0 else "grey"
        src = tiles["Floor_Tri" if (q + r) % 2 == 0 else "Floor_Rhombus"]
        o = src.copy()
        col.objects.link(o)
        o.location = (x, y, 0)
        o.rotation_euler = (0, 0, math.radians(60 * ((q * 3 + r * 5) % 6)))
        c = PIECES[piece]
        o.color = (c[0] * GLOW, c[1] * GLOW, c[2] * GLOW, 1)
        if PREVIEW_MATS:
            for slot in o.material_slots:
                slot.link = "OBJECT"
                slot.material = PREVIEW_MATS[0]
        patch.append(o)
for o in tiles.values():
    o.hide_render = True

bpy.ops.mesh.primitive_plane_add(size=40, location=(0, 0, BOTTOM - 0.001))
bd = bpy.context.active_object
fm = bpy.data.materials.new("Backdrop")
fm.use_nodes = True
fb = next(n for n in fm.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
fb.inputs["Base Color"].default_value = (0.01, 0.009, 0.008, 1)
fb.inputs["Roughness"].default_value = 0.9
bd.data.materials.append(fm)

world = bpy.data.worlds.new("World")
scene.world = world
world.use_nodes = True
bg = next(n for n in world.node_tree.nodes if n.type == "BACKGROUND")
bg.inputs["Color"].default_value = (0.01, 0.008, 0.007, 1)

TARGET = Vector((0, 0, 0))


def light(name, kind, loc, energy, color, size=1.0):
    ld = bpy.data.lights.new(name, kind)
    ld.energy = energy
    ld.color = color
    if kind == "SPOT":
        ld.spot_size = 1.4
        ld.spot_blend = 0.6
        ld.shadow_soft_size = 0.3
    if kind == "AREA":
        ld.size = size
    lo = bpy.data.objects.new(name, ld)
    scene.collection.objects.link(lo)
    lo.location = loc
    lo.rotation_euler = (TARGET - lo.location).to_track_quat("-Z", "Y").to_euler()
    return lo


light("Key", "SPOT", (3.5, -3.0, 5.0), 1800, (1.0, 0.78, 0.6))
light("Fill", "AREA", (-4.0, -3.0, 3.0), 150, (0.6, 0.72, 1.0), 4.0)

cam_d = bpy.data.cameras.new("Cam")
cam_d.lens = 50
cam = bpy.data.objects.new("Camera", cam_d)
scene.collection.objects.link(cam)
scene.camera = cam
scene.cycles.use_denoising = True
looks = [i.identifier for i in scene.view_settings.bl_rna.properties["look"].enum_items]
if "AgX - Medium High Contrast" in looks:
    scene.view_settings.look = "AgX - Medium High Contrast"

scene.cycles.samples = 32 if FAST else 128
prefix = "fast_" if FAST else ""
VIEWS = [("floor_preview", (0.0, -6.2, 7.4), (0, 0.2, 0), 1200, 1000),       # ~50 degrees down
         ("floor_preview_close", (0.9, -2.0, 1.5), (0.3, 0.0, 0), 1200, 900)]
for name, pos, tgt, w, h in VIEWS:
    scene.render.resolution_x, scene.render.resolution_y = (w // 2, h // 2) if FAST else (w, h)
    cam.location = pos
    cam.rotation_euler = (Vector(tgt) - Vector(pos)).to_track_quat("-Z", "Y").to_euler()
    scene.render.filepath = f"{OUT}/{prefix}{name}.png"
    bpy.ops.render.render(write_still=True)
print("STATS done")
