import bpy, bmesh, math, random, sys
from mathutils import Vector, Matrix

OUT = sys.argv[sys.argv.index("--") + 1]
random.seed(7)

bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
col = bpy.data.collections.new("Cover")
scene.collection.children.link(col)
cutters = bpy.data.collections.new("Cutters")
scene.collection.children.link(cutters)

def new_mat(name):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    nt = m.node_tree
    b = next(n for n in nt.nodes if n.type == "BSDF_PRINCIPLED")
    return m, nt, b


def stone_mat(name, dark, light, edge):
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
    shade.inputs["Factor"].default_value = 0.85
    L.new(worn.outputs["Result"], shade.inputs["A"])
    L.new(ao.outputs["AO"], shade.inputs["B"])
    L.new(shade.outputs["Result"], b.inputs["Base Color"])
    b.inputs["Roughness"].default_value = 0.6
    return m


mat = stone_mat("Stone", (0.018, 0.02, 0.026, 1), (0.06, 0.065, 0.08, 1), (0.3, 0.32, 0.36, 1))
rubble_mat = stone_mat("Rubble", (0.03, 0.03, 0.035, 1), (0.09, 0.09, 0.1, 1), (0.32, 0.32, 0.34, 1))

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


def paint(o, m):
    o.data.materials.clear()
    o.data.materials.append(m)
    return o


def link(obj, c=col):
    c.objects.link(obj)
    return obj


def mesh_obj(name, bm, c=col):
    me = bpy.data.meshes.new(name)
    bm.to_mesh(me)
    bm.free()
    obj = bpy.data.objects.new(name, me)
    return link(obj, c)


def box(name, size, loc=(0, 0, 0), rot=(0, 0, 0), c=col):
    bm = bmesh.new()
    bmesh.ops.create_cube(bm, size=1.0)
    bmesh.ops.scale(bm, vec=Vector(size), verts=bm.verts)
    o = mesh_obj(name, bm, c)
    o.location = loc
    o.rotation_euler = rot
    return o


def cyl(name, r, depth, loc, rot=(0, 0, 0), segs=24, r2=None, c=col):
    bm = bmesh.new()
    bmesh.ops.create_cone(bm, cap_ends=True, segments=segs, radius1=r,
                          radius2=r if r2 is None else r2, depth=depth)
    o = mesh_obj(name, bm, c)
    o.location = loc
    o.rotation_euler = rot
    return o


def torus(name, R, r, loc, rot=(0, 0, 0), c=col):
    bm = bmesh.new()
    segs, rsegs = 32, 8
    rings = []
    for i in range(segs):
        a = 2 * math.pi * i / segs
        ring = []
        for j in range(rsegs):
            b = 2 * math.pi * j / rsegs
            ring.append(bm.verts.new(((R + r * math.cos(b)) * math.cos(a),
                                      (R + r * math.cos(b)) * math.sin(a),
                                      r * math.sin(b))))
        rings.append(ring)
    for i in range(segs):
        for j in range(rsegs):
            bm.faces.new((rings[i][j], rings[(i + 1) % segs][j],
                          rings[(i + 1) % segs][(j + 1) % rsegs], rings[i][(j + 1) % rsegs]))
    o = mesh_obj(name, bm, c)
    o.location = loc
    o.rotation_euler = rot
    return o


def bake(obj):
    dg = bpy.context.evaluated_depsgraph_get()
    me = bpy.data.meshes.new_from_object(obj.evaluated_get(dg))
    old = obj.data
    obj.modifiers.clear()
    obj.data = me
    bpy.data.meshes.remove(old)


def carve(obj, cuts):
    tmp = bpy.data.collections.new("tmp")
    cutters.children.link(tmp)
    for cobj in cuts:
        for uc in list(cobj.users_collection):
            uc.objects.unlink(cobj)
        tmp.objects.link(cobj)
    m = obj.modifiers.new("cut", "BOOLEAN")
    m.operation = "DIFFERENCE"
    m.operand_type = "COLLECTION"
    m.collection = tmp
    m.material_mode = "TRANSFER"
    bake(obj)
    for cobj in list(tmp.objects):
        bpy.data.objects.remove(cobj)
    bpy.data.collections.remove(tmp)


def bevel(obj, w=0.008, segs=2):
    m = obj.modifiers.new("bev", "BEVEL")
    m.width = w
    m.segments = segs
    m.limit_method = "ANGLE"
    bake(obj)


def join(objs, name):
    bpy.ops.object.select_all(action="DESELECT")
    for o in objs:
        if not o.data.materials:
            o.data.materials.append(mat)
        o.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]
    bpy.ops.object.join()
    o = bpy.context.active_object
    o.name = name
    o.data.transform(o.matrix_world)
    o.matrix_world = Matrix.Identity(4)
    for p in o.data.polygons:
        p.use_smooth = False
    return o


def rune_column(x0, face_y, z0, z1, depth=0.012):
    """Cutters for a vertical line with rings and crossbars, on a face looking down -Y."""
    cuts = [paint(box("c", (0.012, depth * 2, z1 - z0), (x0, face_y, (z0 + z1) / 2), c=cutters), rune_mat)]
    z = z0 + 0.06
    k = 0
    while z < z1 - 0.04:
        if k % 3 == 2:
            cuts.append(paint(box("c", (0.06, depth * 2, 0.012), (x0, face_y, z), c=cutters), rune_mat))
            z += 0.07
        else:
            cuts.append(paint(torus("c", 0.032, 0.007, (x0, face_y, z), (math.pi / 2, 0, 0), c=cutters), rune_mat))
            z += 0.1
        k += 1
    return cuts


def pillar(name, loc, h=1.15, w=0.22, cap=True, broken=False, yaw=0.0):
    parts = []
    shaft = box(name, (w, w, h), (0, 0, h / 2))
    bevel(shaft, 0.01)
    cuts = []
    for dx in (-w * 0.22, w * 0.22):
        cuts += rune_column(dx, -w / 2, 0.12, h - 0.15)
    for side_x in (w / 2,):
        cuts += [paint(box("c", (0.024, 0.012, h - 0.3), (side_x, 0, h / 2), c=cutters), rune_mat)]
    if broken:
        for i in range(4):
            cuts.append(box("c", (0.35, 0.35, 0.3),
                            (random.uniform(-0.1, 0.1), random.uniform(-0.1, 0.1), h + 0.05),
                            (random.uniform(-0.6, 0.6), random.uniform(-0.6, 0.6), random.uniform(0, 3)),
                            c=cutters))
        for cobj in cuts[-4:]:
            paint(cobj, mat)
    carve(shaft, cuts)
    parts.append(shaft)
    if cap:
        collar = box("collar", (w + 0.05, w + 0.05, 0.06), (0, 0, h + 0.03))
        bevel(collar, 0.008)
        parts.append(collar)
        parts.append(cyl("cap", (w + 0.05) * 0.72, 0.2, (0, 0, h + 0.16), (0, 0, math.pi / 4), segs=4, r2=0.0))
        foot = box("foot", (w + 0.04, w + 0.04, 0.05), (0, 0, 0.025))
        bevel(foot, 0.008)
        parts.append(foot)
    o = join(parts, name)
    o.location = loc
    o.rotation_euler = (0, 0, yaw)
    return o


def sigil_panel(name, loc, w=0.95, h=0.8, t=0.16, rot=(0, 0, 0), sigil="hex", back="slats", top="chamfer"):
    """Two-sided panel: sigil medallion on the front (-Y), a worked back (+Y), shaped top, plinth."""
    stone_parts, brass_parts, glow_parts = [], [], []
    slab = box(name, (w, t, h), (0, 0, h / 2))
    cuts = [paint(box("c", (w - 0.14, 0.04, h - 0.14), (0, -t / 2, h / 2), c=cutters), mat),
            paint(box("c", (w - 0.14, 0.04, h - 0.14), (0, t / 2, h / 2), c=cutters), mat)]
    if top == "chamfer":
        for sx in (-1, 1):
            cuts.append(paint(box("c", (0.15, t * 2, 0.15), (sx * w / 2, 0, h), (0, math.pi / 4, 0), c=cutters), mat))
    elif top == "broken":
        for i in range(4):
            cuts.append(paint(box("c", (0.22, t * 2, 0.22),
                                  (w / 2 - random.uniform(0.0, 0.18), random.uniform(-0.03, 0.03),
                                   h - random.uniform(-0.02, 0.12)),
                                  (random.uniform(-0.4, 0.4), random.uniform(0, 1.5), random.uniform(-0.4, 0.4)),
                                  c=cutters), mat))
    by = t / 2 - 0.02  # floor of the back recess
    if back == "runes":
        for dx in (-0.2, 0.0, 0.2):
            cuts += rune_column(dx * w / 0.95, by, 0.15, h - 0.13)
    bevel(slab, 0.008)  # bevel before carving, or the bevel runs along every cut edge
    carve(slab, cuts)
    stone_parts.append(slab)
    stone_parts.append(box("plinth", (w + 0.04, t + 0.05, 0.06), (0, 0, 0.03)))
    if top == "peak":
        d = w * 0.3
        stone_parts.append(box("gable", (d, t * 0.8, d), (0, 0, h), (0, math.pi / 4, 0)))
        glow_parts.append(torus("gem", 0.03, 0.008, (0, -t * 0.4 - 0.002, h + d * 0.3), (math.pi / 2, 0, 0)))
    # front medallion
    fy = -t / 2 + 0.02
    cz = h / 2
    glow_parts.append(torus("ring", 0.2, 0.025, (0, fy - 0.005, cz), (math.pi / 2, 0, 0)))
    brass_parts.append(cyl("disc", 0.15, 0.03, (0, fy, cz), (math.pi / 2, 0, 0), segs=48))
    if sigil == "hex":
        brass_parts.append(cyl("hex", 0.1, 0.04, (0, fy - 0.02, cz), (math.pi / 2, 0, 0), segs=6))
        brass_parts.append(cyl("core", 0.045, 0.07, (0, fy - 0.03, cz), (math.pi / 2, 0, 0), segs=16, r2=0.02))
    else:
        brass_parts.append(box("bar", (0.05, 0.05, 0.22), (0, fy - 0.02, cz)))
        brass_parts.append(cyl("tri", 0.09, 0.05, (0, fy - 0.02, cz + 0.02), (math.pi / 2, 0, 0), segs=3))
    # worked back
    if back == "slats":
        n = 4
        for k in range(n):
            z = 0.16 + k * (h - 0.36) / (n - 1)
            stone_parts.append(box("slat", (w - 0.24, 0.03, 0.055), (0, by + 0.012, z)))
        glow_parts.append(torus("eye", 0.055, 0.01, (0, by + 0.012, h - 0.11), (math.pi / 2, 0, 0)))
        brass_parts.append(cyl("pip", 0.03, 0.03, (0, by + 0.015, h - 0.11), (math.pi / 2, 0, 0), segs=6))
    else:
        brass_parts.append(box("band", (w - 0.16, 0.03, 0.05), (0, by + 0.012, h / 2)))
    for sy in (-1, 1):
        for sx in (-1, 1):
            for sz in (-1, 1):
                if top == "broken" and sx == 1 and sz == 1:
                    continue
                if top == "chamfer" and sz == 1:
                    continue
                brass_parts.append(cyl("bolt", 0.022, 0.03, (sx * (w / 2 - 0.035), sy * (t / 2 + 0.005),
                                                             h / 2 + sz * (h / 2 - 0.035)), (math.pi / 2, 0, 0), segs=12))
            brass_parts.append(box("clasp", (0.05, 0.05, 0.18), (sx * (w / 2 - 0.035), sy * (t / 2 + 0.01), h / 2)))
    for part in brass_parts:
        paint(part, brass_mat)
    for part in glow_parts:
        paint(part, rune_mat)
    o = join(stone_parts + brass_parts + glow_parts, name)
    o.location = loc
    o.rotation_euler = rot
    return o


def lattice_shard(name, loc, s=0.9, t=0.06, n=5, rot=(0, 0, 0), tip_cut=None, chip=None, glow=False):
    """Upright triangle plate with a grid of small raised triangles on both faces.
    tip_cut: fraction of the height where the apex snapped off (jagged). chip: size of a bitten base corner.
    glow: the tiles round the middle are lit runes."""
    hgt = s * math.sqrt(3) / 2
    bm = bmesh.new()
    gm = bmesh.new()
    A, B, C = Vector((-s / 2, 0)), Vector((s / 2, 0)), Vector((0, hgt))
    margin = 0.035
    cen = (A + B + C) / 3
    ins = [cen + (p - cen) * (1 - margin * 3 / hgt) for p in (A, B, C)]

    def prism(b, pts2d, y0, y1):
        vs0 = [b.verts.new((p.x, y0, p.y)) for p in pts2d]
        vs1 = [b.verts.new((p.x, y1, p.y)) for p in pts2d]
        b.faces.new(vs0[::-1])
        b.faces.new(vs1)
        k = len(pts2d)
        for i in range(k):
            j = (i + 1) % k
            b.faces.new((vs0[i], vs0[j], vs1[j], vs1[i]))

    outline = []
    if chip:
        outline += [A + (C - A).normalized() * chip, A + (B - A).normalized() * chip * 1.3]
    else:
        outline.append(A)
    outline.append(B)
    cut_z = None
    if tip_cut:
        cut_z = hgt * tip_cut
        f = tip_cut
        pr, pl = B + (C - B) * f, A + (C - A) * f
        jag = [pr]
        for k in range(1, 4):
            q = pr + (pl - pr) * (k / 4)
            jag.append(Vector((q.x, q.y + random.uniform(-0.05, 0.05) * s)))
        jag.append(pl)
        outline += jag
    else:
        outline.append(C)
    # convex pieces fan from the centre so the jagged top triangulates cleanly
    c0 = sum(outline, Vector((0, 0))) / len(outline)
    for i in range(len(outline)):
        prism(bm, [c0, outline[i], outline[(i + 1) % len(outline)]], -t / 2 + 0.012, t / 2 - 0.012)
    a, b, c = ins
    ux, uy = (b - a) / n, (c - a) / n
    gap = 0.009
    for i in range(n):
        for j in range(n - i):
            p0 = a + ux * i + uy * j
            tris = [(p0, p0 + ux, p0 + uy)]
            if i + j < n - 1:
                tris.append((p0 + ux, p0 + ux + uy, p0 + uy))
            for tri in tris:
                tc = sum(tri, Vector((0, 0))) / 3
                if cut_z is not None and max(p.y for p in tri) > cut_z - 0.06 * s:
                    continue
                if chip and min((p - A).length for p in tri) < chip * 1.4:
                    continue
                pts = [tc + (p - tc) * (1 - gap / (0.289 * s / n)) for p in tri]
                target = gm if glow and (tc - cen).length < s / n * 0.75 else bm
                prism(target, pts, -t / 2, -t / 2 + 0.013)
                prism(target, pts, t / 2 - 0.013, t / 2)
    for b_ in (bm, gm):
        b_.normal_update()
        bmesh.ops.recalc_face_normals(b_, faces=b_.faces)
    parts = [mesh_obj(name, bm)]
    if gm.verts:
        parts.append(paint(mesh_obj(name + "_glow", gm), rune_mat))
    else:
        gm.free()
    o = join(parts, name)
    o.location = loc
    o.rotation_euler = rot
    return o


def rock(name, loc, size):
    bm = bmesh.new()
    bmesh.ops.create_icosphere(bm, subdivisions=1, radius=1.0)
    for v in bm.verts:
        v.co *= random.uniform(0.7, 1.15)
    bmesh.ops.scale(bm, vec=(size * random.uniform(0.9, 1.4), size * random.uniform(0.8, 1.2),
                             size * random.uniform(0.45, 0.75)), verts=bm.verts)
    o = paint(mesh_obj(name, bm), rubble_mat)
    o = join([o], name)
    o.location = (loc[0], loc[1], size * 0.3)
    o.rotation_euler = (random.uniform(-0.3, 0.3), random.uniform(-0.3, 0.3), random.uniform(0, 6.28))
    return o


pieces = [
    pillar("Pillar_A", (-1.15, 0.0, 0), yaw=0.08),
    sigil_panel("Panel_Hex", (-0.62, 0.02, 0), rot=(0, 0, 0.05), back="runes", top="chamfer"),
    pillar("Pillar_Broken", (-0.08, -0.02, 0), h=1.05, cap=False, broken=True, yaw=-0.06),
    sigil_panel("Panel_Fallen", (0.3, -0.05, 0.0), w=0.75, h=0.85, sigil="spire", rot=(0.0, 0.32, -0.35),
                back="slats", top="broken"),
    lattice_shard("Shard_1", (0.8, -0.12, 0), s=0.9, rot=(0, 0, -0.35), glow=True),
    lattice_shard("Shard_2", (1.2, -0.28, 0), s=0.8, rot=(0.1, 0, -0.45), tip_cut=0.68),
    lattice_shard("Shard_3", (1.5, -0.45, 0), s=0.7, rot=(-0.12, 0, -0.5), chip=0.16),
    lattice_shard("Shard_4", (1.78, -0.62, 0), s=0.6, rot=(0, 0, -0.55), tip_cut=0.78, chip=0.1),
    sigil_panel("Panel_Back", (1.05, 0.55, 0), w=0.6, h=0.65, sigil="spire", rot=(0, 0, -0.3),
                back="slats", top="peak"),
    pillar("Pillar_B", (1.5, 0.45, 0), h=0.95, yaw=-0.3),
]
# a toppled capstone and scattered rubble
pieces.append(cyl("Capstone", 0.2, 0.22, (-0.45, -0.32, 0.1), (0.5, 0.3, 0.7), segs=4, r2=0.0))
join([pieces[-1]], "Capstone")
spots = [(-1.3, -0.25, 0.09), (-1.05, -0.3, 0.07), (-0.82, -0.28, 0.06), (-0.25, -0.35, 0.08),
         (-0.05, -0.3, 0.06), (0.05, -0.45, 0.1), (0.45, -0.5, 0.06), (0.7, -0.55, 0.07),
         (0.95, -0.62, 0.05), (0.25, -0.62, 0.05), (1.75, 0.25, 0.06), (1.85, 0.05, 0.05),
         (-0.12, 0.2, 0.05), (1.3, 0.75, 0.06)]
for i, (x, y, s) in enumerate(spots):
    rock(f"Rubble_{i}", (x, y), s)

# hidden cutter collection no longer needed
bpy.data.collections.remove(cutters)

# ---------- texture bake ----------
TEX = 2048
try:
    scene.render.engine = "CYCLES"
except TypeError as e:
    print(e)
scene.cycles.device = "CPU"
scene.cycles.samples = 64
pieces_all = list(col.objects)
bpy.ops.object.select_all(action="DESELECT")
for o in pieces_all:
    o.select_set(True)
bpy.context.view_layer.objects.active = pieces_all[0]
bpy.ops.object.mode_set(mode="EDIT")
bpy.ops.mesh.select_all(action="SELECT")
bpy.ops.uv.smart_project(angle_limit=math.radians(60), island_margin=0.002)
bpy.ops.uv.pack_islands(margin=0.002, rotate=True)
bpy.ops.object.mode_set(mode="OBJECT")

def bake_into(img_name, bake_type, **kw):
    img = bpy.data.images.new(img_name, TEX, TEX, alpha=False)
    for m in (mat, rubble_mat, rune_mat, brass_mat):
        nt = m.node_tree
        for n in [n for n in nt.nodes if n.type == "TEX_IMAGE"]:
            nt.nodes.remove(n)
        node = nt.nodes.new("ShaderNodeTexImage")
        node.image = img
        nt.nodes.active = node
        node.select = True
    bpy.ops.object.bake(type=bake_type, margin=8, use_clear=True, **kw)
    img.filepath_raw = f"{OUT}/blackstone_cover_{img_name}.png"
    img.file_format = "PNG"
    img.save()
    return img

albedo = bake_into("albedo", "DIFFUSE", pass_filter={"COLOR"})
emission = bake_into("emission", "EMIT")

baked = bpy.data.materials.new("BlackstoneCover")
baked.use_nodes = True
bnt2 = baked.node_tree
pb = next(n for n in bnt2.nodes if n.type == "BSDF_PRINCIPLED")
ta = bnt2.nodes.new("ShaderNodeTexImage"); ta.image = albedo
te = bnt2.nodes.new("ShaderNodeTexImage"); te.image = emission
bnt2.links.new(ta.outputs["Color"], pb.inputs["Base Color"])
bnt2.links.new(te.outputs["Color"], pb.inputs["Emission Color"])
pb.inputs["Emission Strength"].default_value = 0.35
pb.inputs["Roughness"].default_value = 0.55
for o in pieces_all:
    o.data.materials.clear()
    o.data.materials.append(baked)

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
    d = Vector((0.2, 0, 0.4)) - lo.location
    lo.rotation_euler = d.to_track_quat("-Z", "Y").to_euler()
    return lo

light("Key", "SPOT", (3.0, -1.5, 3.2), 2500, (1.0, 0.68, 0.4))
light("Fill", "AREA", (-3.5, -3.0, 2.0), 120, (0.6, 0.72, 1.0), 3.0)
light("Rim", "AREA", (0.0, 3.5, 3.0), 400, (1.0, 0.85, 0.7), 2.0)

cam_d = bpy.data.cameras.new("Cam")
cam_d.lens = 50
cam = bpy.data.objects.new("Camera", cam_d)
scene.collection.objects.link(cam)
cam.location = (-1.6, -5.2, 2.4)
cam.rotation_euler = (Vector((0.25, 0, 0.35)) - cam.location).to_track_quat("-Z", "Y").to_euler()
scene.camera = cam

try:
    scene.render.engine = "CYCLES"
except TypeError as e:
    print(e)
scene.cycles.samples = 96
scene.cycles.use_denoising = True
scene.cycles.device = "CPU"
scene.render.resolution_x = 1280
scene.render.resolution_y = 900
scene.view_settings.look = "AgX - Medium High Contrast" if "AgX - Medium High Contrast" in [
    i.identifier for i in scene.view_settings.bl_rna.properties["look"].enum_items] else scene.view_settings.look

bpy.ops.wm.save_as_mainfile(filepath=OUT + "/blackstone_cover.blend")

# glb of just the cover set
bpy.ops.object.select_all(action="DESELECT")
for o in col.objects:
    o.select_set(True)
bpy.ops.export_scene.gltf(filepath=OUT + "/blackstone_cover.glb", use_selection=True, export_format="GLB")

scene.render.filepath = OUT + "/blackstone_cover.png"
bpy.ops.render.render(write_still=True)
print("pieces:", [o.name for o in col.objects])
for o in col.objects:
    if o.name.startswith(("Panel", "Shard", "Pillar")):
        print("piece", o.name, len(o.data.vertices), "verts", len(o.data.loop_triangles), "tris")
print("tris:", sum(len(o.data.loop_triangles) or 0 for o in col.objects))
