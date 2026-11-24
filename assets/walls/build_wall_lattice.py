"""Wall_Lattice: a blocked-hex piece. A tumbled crystal of lattice-tiled plates on a tiled hex base.

blender -b --factory-startup -P build_wall_lattice.py -- <outdir> [fast]
  fast: skip UVs, bake and export; render a five-view contact sheet with the procedural materials.
"""
import bpy, bmesh, math, random, sys
from mathutils import Vector, Matrix, Euler

ARGS = sys.argv[sys.argv.index("--") + 1:]
OUT = ARGS[0]
FAST = "fast" in ARGS[1:]
random.seed(11)

bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
col = bpy.data.collections.new("Wall")
scene.collection.children.link(col)


def new_mat(name):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    nt = m.node_tree
    b = next(n for n in nt.nodes if n.type == "BSDF_PRINCIPLED")
    return m, nt, b


def stone_mat(name, dark, light, edge, ao_strength=0.85):
    """Dark stone: mottled by noise, darker in crevices (AO), paler on worn edges (bevel normal)."""
    m, nt, b = new_mat(name)
    N, L = nt.nodes, nt.links
    noise = N.new("ShaderNodeTexNoise")
    noise.inputs["Scale"].default_value = 6.0
    noise.inputs["Detail"].default_value = 8.0
    mottle = N.new("ShaderNodeValToRGB")
    mottle.color_ramp.elements[0].color = dark
    mottle.color_ramp.elements[1].color = light
    mottle.color_ramp.elements[0].position = 0.35
    mottle.color_ramp.elements[1].position = 0.7
    L.new(noise.outputs["Fac"], mottle.inputs["Fac"])
    bev = N.new("ShaderNodeBevel")
    bev.inputs["Radius"].default_value = 0.012
    geo = N.new("ShaderNodeNewGeometry")
    dot = N.new("ShaderNodeVectorMath")
    dot.operation = "DOT_PRODUCT"
    L.new(bev.outputs["Normal"], dot.inputs[0])
    L.new(geo.outputs["Normal"], dot.inputs[1])
    edge_mask = N.new("ShaderNodeMapRange")
    edge_mask.inputs["From Min"].default_value = 0.98
    edge_mask.inputs["From Max"].default_value = 0.8
    L.new(dot.outputs["Value"], edge_mask.inputs["Value"])
    worn = N.new("ShaderNodeMix")
    worn.data_type = "RGBA"
    L.new(edge_mask.outputs["Result"], worn.inputs["Factor"])
    L.new(mottle.outputs["Color"], worn.inputs["A"])
    worn.inputs["B"].default_value = edge
    ao = N.new("ShaderNodeAmbientOcclusion")
    ao.inputs["Distance"].default_value = 0.15
    shade = N.new("ShaderNodeMix")
    shade.data_type = "RGBA"
    shade.blend_type = "MULTIPLY"
    shade.inputs["Factor"].default_value = ao_strength
    L.new(worn.outputs["Result"], shade.inputs["A"])
    L.new(ao.outputs["AO"], shade.inputs["B"])
    L.new(shade.outputs["Result"], b.inputs["Base Color"])
    b.inputs["Roughness"].default_value = 0.6
    return m


mat = stone_mat("Stone", (0.018, 0.02, 0.026, 1), (0.06, 0.065, 0.08, 1), (0.3, 0.32, 0.36, 1))
hollow_mat = stone_mat("Hollow", (0.004, 0.005, 0.007, 1), (0.012, 0.013, 0.016, 1), (0.03, 0.035, 0.04, 1), 1.0)

rune_mat, _, rb = new_mat("Rune")
rb.inputs["Base Color"].default_value = (0.15, 0.85, 1.0, 1)
rb.inputs["Emission Color"].default_value = (0.15, 0.85, 1.0, 1)
rb.inputs["Emission Strength"].default_value = 6.0

brass_mat, bnt, bb = new_mat("Brass")
_bao = bnt.nodes.new("ShaderNodeAmbientOcclusion")
_bao.inputs["Color"].default_value = (0.6, 0.42, 0.16, 1)
_bao.inputs["Distance"].default_value = 0.05
bnt.links.new(_bao.outputs["Color"], bb.inputs["Base Color"])
bb.inputs["Metallic"].default_value = 0.0  # metallic bakes to black diffuse
bb.inputs["Roughness"].default_value = 0.4

MATS = [mat, hollow_mat, rune_mat, brass_mat]
STONE, HOLLOW, RUNE, BRASS = range(4)

# Hex footprint matches the game: circumradius 1.0, corners on the ±Y axis (game ±Z).
HEX_BASE_R = 0.9
BASE_TOP = 0.08
TARGET_TOP = 1.4
STRETCH, TILT, YAW = 1.25, 9.0, 30.0
MAX_PLAN_R = 0.93
MAX_APOTHEM = 0.85  # game hex apothem is 0.866; stay inside it so nothing pokes into a neighbour


def hex_pts(r, z=0.0):
    return [Vector((r * math.cos(math.radians(90 + 60 * k)), r * math.sin(math.radians(90 + 60 * k)), z))
            for k in range(6)]


def prism(b, pts, d, mi=STONE, cap_mi=None):
    """Polygon `pts` swept by vector `d` into a closed prism with outward normals. cap_mi paints the far cap."""
    nrm = (pts[1] - pts[0]).cross(pts[2] - pts[0])
    if nrm.dot(d) < 0:
        pts = pts[::-1]
    v0 = [b.verts.new(p) for p in pts]
    v1 = [b.verts.new(p + d) for p in pts]
    faces = [b.faces.new(v0[::-1]), b.faces.new(v1)]
    k = len(pts)
    for i in range(k):
        j = (i + 1) % k
        faces.append(b.faces.new((v0[i], v0[j], v1[j], v1[i])))
    for f in faces:
        f.material_index = mi
    if cap_mi is not None:
        faces[1].material_index = cap_mi
    return faces


def tri_grid(P0, P1, P2, n):
    """The n*n small triangles tiling triangle P0 P1 P2, with each one's barycentric corners."""
    ux, uy = (P1 - P0) / n, (P2 - P0) / n
    out = []
    for i in range(n):
        for j in range(n - i):
            out.append(((i, j), (i + 1, j), (i, j + 1)))
            if i + j < n - 1:
                out.append(((i + 1, j), (i + 1, j + 1), (i, j + 1)))
    return [([P0 + ux * a + uy * c for a, c in t], [(a / n, c / n, 1 - (a + c) / n) for a, c in t]) for t in out]


def shrink(poly, amount):
    c = sum(poly, Vector()) / len(poly)
    return [c + (p - c) * amount for p in poly]


def mesh_obj(name, bm):
    me = bpy.data.meshes.new(name)
    bm.to_mesh(me)
    bm.free()
    for m in MATS:
        me.materials.append(m)
    obj = bpy.data.objects.new(name, me)
    col.objects.link(obj)
    return obj


def tiled_base(b, crystal_hull):
    """Hex plinth with a lip, its top tiled in raised triangles; a few missing, a few lit near the crystal."""
    prism(b, hex_pts(HEX_BASE_R + 0.04, 0.0), Vector((0, 0, 0.03)))
    prism(b, hex_pts(HEX_BASE_R, 0.0), Vector((0, 0, BASE_TOP - 0.012)))
    top = BASE_TOP - 0.012
    corners = hex_pts(HEX_BASE_R - 0.05, top)
    centre = Vector((0, 0, top))
    for k in range(6):
        for tri, _ in tri_grid(centre, corners[k], corners[(k + 1) % 6], 5):
            tc = sum(tri, Vector()) / 3
            if crystal_hull(tc):
                continue  # under the crystal, never seen
            r = random.random()
            if r < 0.07:
                continue  # a chipped-out gap
            lit = r > 0.95 and tc.length < 0.6
            h = 0.012 + random.uniform(0, 0.005) - (0.006 if r < 0.12 else 0)
            prism(b, shrink(tri, 0.8), Vector((0, 0, h)), RUNE if lit else STONE)


def lattice_plate(b, P, outward, thick, n, hole=0.0, overhang=0.0, missing=0.05, lit=0.02, tile_h=0.04):
    """A thick triangular plate with raised lattice tiles on its outer side.
    hole > 0 opens the middle: only the outer ring of cells is kept, as a frame.
    overhang > 0: cells with a barycentric below it stick out past the crystal, so tile their back too."""
    def keep(bary):
        return hole <= 0 or min(min(c) for c in zip(*bary)) < hole - 1e-6

    cells = tri_grid(*P, n)
    if hole <= 0:
        prism(b, P, -outward * thick, STONE, STONE if overhang else HOLLOW)
    else:
        c = sum(P, Vector()) / 3
        k = 1 - 3 * hole  # inner triangle where every barycentric >= hole
        inner = [c + (p - c) * k for p in P]
        for i in range(3):
            j = (i + 1) % 3
            prism(b, [P[i], P[j], inner[j], inner[i]], -outward * thick, STONE, HOLLOW)
    for tri, bary in cells:
        if not keep(bary):
            continue
        r = random.random()
        if r < missing:
            continue
        frame_tile = hole > 0 and min(min(c) for c in zip(*bary)) < 1e-6 and r < 0.5
        prism(b, shrink(tri, 0.78), outward * tile_h, RUNE if r > 1 - lit else BRASS if frame_tile else STONE)
        if overhang and min(min(c) for c in zip(*bary)) < overhang - 1e-6:
            back = [p - outward * thick for p in tri]
            prism(b, shrink(back, 0.78), -outward * tile_h, STONE)


OCTA = [Vector(v) for v in ((1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1))]
OCTA_FACES = [(x, y, z) for x in (0, 1) for y in (2, 3) for z in (4, 5)]


def wall_lattice(name):
    # Unit crystal resting on one face (vertices 1, 3, 5), stretched upright,
    # then tipped up over one edge of that face, and turned.
    down = Vector((-1, -1, -1)).normalized().rotation_difference(Vector((0, 0, -1))).to_matrix()
    L = Matrix.Diagonal((1.0, 1.0, STRETCH)) @ down
    axis = (L @ OCTA[3] - L @ OCTA[1]).normalized()
    tip = Matrix.Rotation(math.radians(TILT), 3, axis)
    if (tip @ L @ OCTA[5]).z < (tip @ L @ OCTA[1]).z:
        tip = Matrix.Rotation(math.radians(-TILT), 3, axis)
    L = Matrix.Rotation(math.radians(YAW), 3, "Z") @ tip @ L
    V = [L @ v for v in OCTA]
    faces = []
    for f in OCTA_FACES:
        pts = [V[k] for k in f]
        nrm = (pts[1] - pts[0]).cross(pts[2] - pts[0]).normalized()
        faces.append((pts, nrm if nrm.dot(sum(pts, Vector())) > 0 else -nrm))
    top_face = max(range(8), key=lambda i: faces[i][1].z)
    uppers = sorted((i for i in range(8) if i != top_face), key=lambda i: -faces[i][1].z)
    side_face = max((i for i in range(8) if -0.1 < faces[i][1].z < 0.6), key=lambda i: -faces[i][1].y)
    open_faces = {top_face: 1 / 6, side_face: 1 / 6}  # with n=6 cells: a frame one cell wide
    caps = {uppers[0] if uppers[0] != side_face else uppers[1]: 0.95,
            min((i for i in range(8) if abs(faces[i][1].z) < 0.3),
                key=lambda i: faces[i][1].xy.dot(faces[side_face][1].xy)): 0.6}
    print("faces", [(i, tuple(round(c, 2) for c in faces[i][1])) for i in range(8)],
          "top", top_face, "side", side_face, "caps", caps)

    cb = bmesh.new()
    for i, (pts, n) in enumerate(faces):
        # plates overshoot their faces a little so neighbours cross at the edges like slabs
        lattice_plate(cb, shrink(pts, 1.06), n, thick=0.18, n=6, hole=open_faces.get(i, 0.0))
        if i in caps:
            # a crystal point growing out of this face, its own sides lattice plates too
            foot = shrink(pts, 0.6)
            apex = sum(pts, Vector()) / 3 + n * caps[i]
            for k in range(3):
                side = [foot[k], foot[(k + 1) % 3], apex]
                sn = (side[1] - side[0]).cross(side[2] - side[0]).normalized()
                if sn.dot(n) < 0:
                    sn = -sn
                lattice_plate(cb, side, sn, thick=0.12, n=4)
    orb_dir = faces[top_face][1]
    ob = bmesh.new()
    bmesh.ops.create_uvsphere(ob, u_segments=20, v_segments=12, radius=0.3)
    for f in ob.faces:
        f.material_index = RUNE
    bmesh.ops.translate(ob, vec=orb_dir * 0.34, verts=ob.verts)

    # fit: scale so the crystal tops out at TARGET_TOP and stays in the footprint, sunk into the base.
    # The turn about Z is searched for the one that lets the crystal stand largest in the hex.
    sink = BASE_TOP - 0.006
    pts0 = [v.co.copy() for v in cb.verts]

    def fit(turn_deg):
        R = Matrix.Rotation(math.radians(turn_deg), 4, "Z")
        verts = [R @ p for p in pts0]
        lo = min(v.z for v in verts)
        hi = max(v.z for v in verts)
        cx = (min(v.x for v in verts) + max(v.x for v in verts)) / 2
        cy = (min(v.y for v in verts) + max(v.y for v in verts)) / 2
        s_h = (TARGET_TOP - BASE_TOP + sink) / (hi - lo)
        plan = max(Vector((v.x - cx, v.y - cy)).length for v in verts)
        apo = max(max((v.x - cx) * math.cos(math.radians(60 * k)) + (v.y - cy) * math.sin(math.radians(60 * k))
                      for k in range(6)) for v in verts)
        s = min(s_h, MAX_PLAN_R / plan, MAX_APOTHEM / apo)
        M = Matrix.Translation((0, 0, BASE_TOP - sink)) @ Matrix.Scale(s, 4) @ Matrix.Translation((-cx, -cy, -lo)) @ R
        return s, s_h, M

    turn = max(range(-30, 30, 2), key=lambda d: fit(d)[0])
    s, s_h, M = fit(turn)
    for bm_ in (cb, ob):
        bmesh.ops.transform(bm_, matrix=M, verts=bm_.verts)
    print(f"crystal scale {s:.3f} (height-limited {s_h:.3f}) turn {turn}")

    # a squat stone wedge, banded in brass, props up the tipped corner
    raised = M @ V[5]
    foot = raised.xy * 0.85
    wedge = [Vector((foot.x, foot.y, BASE_TOP - 0.01)) + Vector((0.17 * math.cos(a), 0.17 * math.sin(a), 0))
             for a in (0.3, 0.3 + 2.1, 0.3 + 4.2)]
    prism(cb, wedge, Vector((0, 0, raised.z - BASE_TOP + 0.04)))
    band_z = BASE_TOP + (raised.z - BASE_TOP) * 0.45
    prism(cb, [Vector((p.x, p.y, band_z)) + (p - Vector((foot.x, foot.y, p.z))) * 0.18 for p in wedge],
          Vector((0, 0, 0.035)), BRASS)

    centre = M @ Vector((0, 0, 0))
    radius_at_base = 0.0
    for e in cb.edges:
        a, c = e.verts[0].co, e.verts[1].co
        if (a.z - BASE_TOP) * (c.z - BASE_TOP) < 0:
            t = (BASE_TOP - a.z) / (c.z - a.z)
            p = a + (c - a) * t
            radius_at_base = max(radius_at_base, (p.xy - centre.xy).length)

    def under_crystal(p):
        return (p.xy - centre.xy).length < radius_at_base * 0.35

    bb_ = bmesh.new()
    tiled_base(bb_, under_crystal)
    parts = [mesh_obj(name + "_base", bb_), mesh_obj(name + "_crystal", cb), mesh_obj(name + "_orb", ob)]
    bpy.ops.object.select_all(action="DESELECT")
    for o in parts:
        o.select_set(True)
    bpy.context.view_layer.objects.active = parts[0]
    bpy.ops.object.join()
    o = bpy.context.active_object
    o.name = name
    for p in o.data.polygons:
        p.use_smooth = False
    return o


piece = wall_lattice("Wall_Lattice")


def verify(o):
    """Print the numbers the game cares about and flag any closed shell that is inside out."""
    me = o.data
    me.calc_loop_triangles()
    tris = len(me.loop_triangles)
    co = [o.matrix_world @ v.co for v in me.vertices]
    plan = max(v.xy.length for v in co)
    apo = max(max(v.x * math.cos(math.radians(60 * k)) + v.y * math.sin(math.radians(60 * k)) for k in range(6))
              for v in co)
    zmin, zmax = min(v.z for v in co), max(v.z for v in co)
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
        vol = 0.0
        for f in shell:
            vs = [v.co for v in f.verts]
            for i in range(1, len(vs) - 1):
                vol += vs[0].dot(vs[i].cross(vs[i + 1]))
        if vol < 0:
            inverted += 1
    bm.free()
    print(f"VERIFY tris={tris} verts={len(me.vertices)} plan_r={plan:.3f} apothem={apo:.3f} "
          f"z=[{zmin:.3f}, {zmax:.3f}] location={tuple(round(x, 4) for x in o.location)} "
          f"shells={shells} inverted={inverted}")


verify(piece)

try:
    scene.render.engine = "CYCLES"
except TypeError as e:
    print(e)
scene.cycles.device = "CPU"

if not FAST:
    TEX = 2048
    scene.cycles.samples = 64
    bpy.ops.object.select_all(action="DESELECT")
    piece.select_set(True)
    bpy.context.view_layer.objects.active = piece
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.smart_project(angle_limit=math.radians(60), island_margin=0.002)
    bpy.ops.uv.pack_islands(margin=0.002, rotate=True)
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
        bpy.ops.object.bake(type=bake_type, margin=8, use_clear=True, **kw)
        img.filepath_raw = f"{OUT}/blackstone_wall_lattice_{img_name}.png"
        img.file_format = "PNG"
        img.save()
        return img

    albedo = bake_into("albedo", "DIFFUSE", pass_filter={"COLOR"})
    emission = bake_into("emission", "EMIT")

    baked = bpy.data.materials.new("BlackstoneWallLattice")
    baked.use_nodes = True
    bnt2 = baked.node_tree
    pb = next(n for n in bnt2.nodes if n.type == "BSDF_PRINCIPLED")
    ta = bnt2.nodes.new("ShaderNodeTexImage"); ta.image = albedo
    te = bnt2.nodes.new("ShaderNodeTexImage"); te.image = emission
    bnt2.links.new(ta.outputs["Color"], pb.inputs["Base Color"])
    bnt2.links.new(te.outputs["Color"], pb.inputs["Emission Color"])
    pb.inputs["Emission Strength"].default_value = 0.35
    pb.inputs["Roughness"].default_value = 0.55
    piece.data.materials.clear()
    piece.data.materials.append(baked)

# ---------- staging ----------
bpy.ops.mesh.primitive_plane_add(size=30, location=(0, 0, 0))
floor = bpy.context.active_object
floor.name = "Backdrop"
fm = bpy.data.materials.new("Backdrop")
fm.use_nodes = True
fb = next(n for n in fm.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
fb.inputs["Base Color"].default_value = (0.035, 0.026, 0.02, 1)
fb.inputs["Roughness"].default_value = 0.9
floor.data.materials.append(fm)

world = bpy.data.worlds.new("World")
scene.world = world
world.use_nodes = True
bg = next(n for n in world.node_tree.nodes if n.type == "BACKGROUND")
bg.inputs["Color"].default_value = (0.01, 0.008, 0.007, 1)


def light(name, kind, loc, energy, color, size=1.0):
    ld = bpy.data.lights.new(name, kind)
    ld.energy = energy
    ld.color = color
    if kind == "SPOT":
        ld.spot_size = 1.1
        ld.spot_blend = 0.6
        ld.shadow_soft_size = 0.3
    if kind == "AREA":
        ld.size = size
    lo = bpy.data.objects.new(name, ld)
    scene.collection.objects.link(lo)
    lo.location = loc
    d = Vector((0.0, 0, 0.6)) - lo.location
    lo.rotation_euler = d.to_track_quat("-Z", "Y").to_euler()
    return lo


light("Key", "SPOT", (3.0, -1.5, 3.2), 2500, (1.0, 0.68, 0.4))
light("Fill", "AREA", (-3.5, -3.0, 2.0), 120, (0.6, 0.72, 1.0), 3.0)
light("Rim", "AREA", (0.0, 3.5, 3.0), 400, (1.0, 0.85, 0.7), 2.0)

cam_d = bpy.data.cameras.new("Cam")
cam_d.lens = 50
cam = bpy.data.objects.new("Camera", cam_d)
scene.collection.objects.link(cam)
scene.camera = cam


def aim(loc, target=(0.0, 0, 0.62)):
    cam.location = loc
    cam.rotation_euler = (Vector(target) - cam.location).to_track_quat("-Z", "Y").to_euler()


scene.cycles.use_denoising = True
looks = [i.identifier for i in scene.view_settings.bl_rna.properties["look"].enum_items]
if "AgX - Medium High Contrast" in looks:
    scene.view_settings.look = "AgX - Medium High Contrast"

FRONT = (-0.9, -3.6, 1.9)
views = [("front", 0.0, FRONT), ("back", 180.0, FRONT), ("left", 90.0, FRONT), ("right", -90.0, FRONT),
         ("top", 0.0, (0.0, -0.9, 4.2))]

if not FAST:
    piece.location = (0, 0, 0)
    bpy.ops.wm.save_as_mainfile(filepath=OUT + "/blackstone_wall_lattice.blend")
    bpy.ops.object.select_all(action="DESELECT")
    piece.select_set(True)
    bpy.ops.export_scene.gltf(filepath=OUT + "/blackstone_wall_lattice.glb", use_selection=True, export_format="GLB")
    scene.cycles.samples = 96
    scene.render.resolution_x, scene.render.resolution_y = 1100, 1000
    for tag, yaw, loc in [views[0], views[1], views[4]]:
        piece.rotation_euler = (0, 0, math.radians(yaw))
        aim(loc)
        suffix = "" if tag == "front" else "_" + tag
        scene.render.filepath = f"{OUT}/blackstone_wall_lattice{suffix}.png"
        bpy.ops.render.render(write_still=True)
    piece.rotation_euler = (0, 0, 0)
else:
    import numpy as np
    scene.cycles.samples = 24
    W, H = 560, 510
    scene.render.resolution_x, scene.render.resolution_y = W, H
    tiles = []
    for tag, yaw, loc in views:
        piece.rotation_euler = (0, 0, math.radians(yaw))
        aim(loc)
        path = f"{OUT}/preview_{tag}.png"
        scene.render.filepath = path
        bpy.ops.render.render(write_still=True)
        img = bpy.data.images.load(path)
        tiles.append(np.array(img.pixels[:]).reshape(H, W, 4))
    tiles.append(np.zeros_like(tiles[0]))
    rows = [np.concatenate(tiles[i:i + 3], axis=1) for i in (3, 0)]  # pixels are bottom-up
    sheet = np.concatenate(rows, axis=0)
    out = bpy.data.images.new("sheet", W * 3, H * 2, alpha=True)
    out.pixels = sheet.ravel()
    out.filepath_raw = f"{OUT}/preview_sheet.png"
    out.file_format = "PNG"
    out.save()
    piece.rotation_euler = (0, 0, 0)
