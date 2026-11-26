"""Wall_Sentinel: a turret-like blocked-hex piece in the blackstone cover style.

blender -b --factory-startup -P build_wall_sentinel.py -- <outdir> [--fast]
--fast skips the texture bake and the exports and renders the procedural materials.
"""
import bpy, bmesh, math, random, sys
from mathutils import Vector, Matrix

ARGS = sys.argv[sys.argv.index("--") + 1:]
OUT = ARGS[0]
FAST = "--fast" in ARGS
random.seed(7)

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


def smooth(o):
    for p in o.data.polygons:
        p.use_smooth = True
    return o


def mesh_obj(name, bm):
    me = bpy.data.meshes.new(name)
    bm.to_mesh(me)
    bm.free()
    obj = bpy.data.objects.new(name, me)
    col.objects.link(obj)
    return obj


def box(name, size, loc=(0, 0, 0), rot=(0, 0, 0)):
    bm = bmesh.new()
    bmesh.ops.create_cube(bm, size=1.0)
    bmesh.ops.scale(bm, vec=Vector(size), verts=bm.verts)
    o = mesh_obj(name, bm)
    o.location = loc
    o.rotation_euler = rot
    return o


def cyl(name, r, depth, loc, rot=(0, 0, 0), segs=24, r2=None):
    bm = bmesh.new()
    bmesh.ops.create_cone(bm, cap_ends=True, segments=segs, radius1=r,
                          radius2=r if r2 is None else r2, depth=depth)
    o = mesh_obj(name, bm)
    o.location = loc
    o.rotation_euler = rot
    return o


def torus(name, R, r, loc=(0, 0, 0), rot=(0, 0, 0), segs=32, rsegs=8, arc=None, matrix=None):
    """Ring, or with arc=(a0, a1) a capped tube bent along part of a circle in local XY."""
    bm = bmesh.new()
    closed = arc is None
    a0, a1 = arc or (0.0, 2 * math.pi)
    n = segs if closed else segs + 1
    rings = []
    for i in range(n):
        a = a0 + (a1 - a0) * i / segs
        ring = []
        for j in range(rsegs):
            b = 2 * math.pi * j / rsegs
            ring.append(bm.verts.new(((R + r * math.cos(b)) * math.cos(a),
                                      (R + r * math.cos(b)) * math.sin(a),
                                      r * math.sin(b))))
        rings.append(ring)
    for i in range(segs):
        nxt = rings[(i + 1) % n]
        for j in range(rsegs):
            bm.faces.new((rings[i][j], nxt[j], nxt[(j + 1) % rsegs], rings[i][(j + 1) % rsegs]))
    if not closed:
        bm.faces.new(rings[0][::-1])
        bm.faces.new(rings[-1])
    if matrix is not None:
        bm.transform(matrix)
    o = mesh_obj(name, bm)
    o.location = loc
    o.rotation_euler = rot
    return o


def apply_mods(obj):
    dg = bpy.context.evaluated_depsgraph_get()
    me = bpy.data.meshes.new_from_object(obj.evaluated_get(dg))
    old = obj.data
    obj.modifiers.clear()
    obj.data = me
    bpy.data.meshes.remove(old)


def bevel(obj, w=0.008, segs=2):
    m = obj.modifiers.new("bev", "BEVEL")
    m.width = w
    m.segments = segs
    m.limit_method = "ANGLE"
    apply_mods(obj)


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
    return o


def fix_normals(o):
    bm = bmesh.new()
    bm.from_mesh(o.data)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    bm.to_mesh(o.data)
    bm.free()


# ---------- shape helpers ----------
# Hex footprint matches the game: circumradius 1.0, corners on the ±Y axis (game ±Z).
HEX_BASE_R = 0.9
BASE_TOP = 0.08
UP = Vector((0, 0, 1))


def hex_pts(r, z=0.0):
    return [Vector((r * math.cos(math.radians(90 + 60 * k)), r * math.sin(math.radians(90 + 60 * k)), z))
            for k in range(6)]


def prism3(b, pts, normal, depth):
    """Polygon `pts` pushed `depth` along `normal` into a closed prism."""
    off = normal * depth
    v0 = [b.verts.new(p) for p in pts]
    v1 = [b.verts.new(p + off) for p in pts]
    b.faces.new(v0[::-1] if depth > 0 else v0)
    b.faces.new(v1 if depth > 0 else v1[::-1])
    k = len(pts)
    for i in range(k):
        j = (i + 1) % k
        q = (v0[i], v0[j], v1[j], v1[i])
        b.faces.new(q if depth > 0 else q[::-1])


def tri_grid(P0, P1, P2, n):
    """Small triangles and the rhombi formed by pairs of them across triangle P0 P1 P2."""
    ux, uy = (P1 - P0) / n, (P2 - P0) / n
    ups, downs, rhombi = [], [], []
    for i in range(n):
        for j in range(n - i):
            p0 = P0 + ux * i + uy * j
            ups.append((p0, p0 + ux, p0 + uy))
            if i + j < n - 1:
                downs.append((p0 + ux, p0 + ux + uy, p0 + uy))
                rhombi.append((p0, p0 + ux, p0 + ux + uy, p0 + uy))
    return ups, downs, rhombi, ux.length


def shrink(poly, amount):
    c = sum(poly, Vector()) / len(poly)
    return [c + (p - c) * amount for p in poly]


def rhombus_base(name):
    """Hex plinth with a lip, its top covered in raised rhombus tiles with triangles along the rim."""
    b = bmesh.new()
    prism3(b, hex_pts(HEX_BASE_R + 0.04, 0.0), UP, 0.03)
    prism3(b, hex_pts(HEX_BASE_R, 0.0), UP, BASE_TOP - 0.012)
    corners = hex_pts(HEX_BASE_R - 0.05, BASE_TOP - 0.012)
    centre = Vector((0, 0, BASE_TOP - 0.012))
    rim = (corners[0] - centre).length * 0.95
    for k in range(6):
        ups, _, rhombi, _ = tri_grid(centre, corners[k], corners[(k + 1) % 6], 5)
        for r in rhombi:
            if all(p.length < 0.4 for p in r):
                continue  # hidden under the pedestal
            prism3(b, shrink(list(r), 0.82), UP, 0.012)
        for t in ups:
            if (t[1] - centre).length > rim or (t[2] - centre).length > rim:
                prism3(b, shrink(list(t), 0.75), UP, 0.012)
    return mesh_obj(name, b)


def chamfer_sq(w, z, c=0.3):
    """Square of half-width w with chamfered corners, counter-clockwise from above.
    Faces: 0-1 is +X, 2-3 is +Y (back), 4-5 is -X, 6-7 is -Y (front); odd-even pairs are chamfers."""
    c = w * c
    pts = [(w, -w + c), (w, w - c), (w - c, w), (-w + c, w), (-w, w - c), (-w, -w + c), (-w + c, -w), (w - c, -w)]
    return [Vector((x, y, z)) for x, y in pts]


def loft(name, rings):
    """Closed solid through rings of equal length, bottom to top, each counter-clockwise from above."""
    b = bmesh.new()
    vs = [[b.verts.new(p) for p in ring] for ring in rings]
    b.faces.new(vs[0][::-1])
    b.faces.new(vs[-1])
    k = len(rings[0])
    for lo, hi in zip(vs, vs[1:]):
        for i in range(k):
            j = (i + 1) % k
            b.faces.new((lo[i], lo[j], hi[j], hi[i]))
    return mesh_obj(name, b)


def face_rect(lo, hi, i, s0, s1, t0, t1):
    """Quad on the side face between ring points i and i+1, spanning s0..s1 across and t0..t1 up,
    plus its outward normal."""
    j = (i + 1) % len(lo)
    a, b, c, d = lo[i], lo[j], hi[j], hi[i]

    def at(s, t):
        return (a.lerp(b, s)).lerp(d.lerp(c, s), t)

    return [at(s0, t0), at(s1, t0), at(s1, t1), at(s0, t1)], (b - a).cross(d - a).normalized()


def side_quad(lo, hi, i, su, sv):
    """Quad inset su across and sv up from each edge of a side face."""
    return face_rect(lo, hi, i, su, 1 - su, sv, 1 - sv)


def plate(name, pts, n, depth):
    b = bmesh.new()
    prism3(b, pts, n, depth)
    return mesh_obj(name, b)


def aligned(o, direction, at):
    """Turn an object built along +Z to point along `direction`, centred at `at`."""
    o.rotation_euler = direction.to_track_quat("Z", "Y").to_euler()
    o.location = at
    return o


# ---------- the sentinel ----------
def wall_sentinel(name):
    base = rhombus_base(name)
    stone, brass, glow, smooth_parts = [base], [], [], []

    # faceted pedestal: chamfered-square plinth, a lower block, a brass belt, a narrower upper block
    z0 = BASE_TOP
    stone.append(loft("plinth", [chamfer_sq(0.47, z0 - 0.01), chamfer_sq(0.47, z0 + 0.06),
                                  chamfer_sq(0.43, z0 + 0.1)]))
    lo0, lo1 = chamfer_sq(0.41, z0 + 0.09), chamfer_sq(0.36, z0 + 0.31)
    hi0, hi1 = chamfer_sq(0.33, z0 + 0.35), chamfer_sq(0.27, z0 + 0.57)
    stone.append(loft("block_lo", [lo0, lo1]))
    stone.append(loft("block_hi", [hi0, hi1]))
    brass.append(loft("belt", [chamfer_sq(0.375, z0 + 0.29), chamfer_sq(0.36, z0 + 0.37)]))
    stone.append(loft("collar", [chamfer_sq(0.29, z0 + 0.55), chamfer_sq(0.25, z0 + 0.61),
                                 chamfer_sq(0.2, z0 + 0.74)]))

    # panels on the four main faces, brass strips up the chamfers
    for i in (0, 2, 4, 6):
        pts, n = side_quad(lo0, lo1, i, 0.1, 0.12)
        stone.append(plate("panel_lo", pts, n, 0.018))
        pts, n = side_quad(hi0, hi1, i, 0.14, 0.1)
        stone.append(plate("panel_hi", pts, n, 0.016))
    for i in (1, 3, 5, 7):
        pts, n = side_quad(lo0, lo1, i, 0.3, 0.1)
        brass.append(plate("strip", pts, n, 0.012))
        pts, n = side_quad(hi0, hi1, i, 0.3, 0.12)
        brass.append(plate("strip", pts, n, 0.01))

    # front (-Y): brass rune plate low, a glowing diamond high
    pts, n = side_quad(lo0, lo1, 6, 0.3, 0.22)
    brass.append(plate("rune_plate", pts, n, 0.03))
    for s in (0.4, 0.485, 0.57):
        q, n = face_rect(lo0, lo1, 6, s, s + 0.03, 0.32, 0.72)
        glow.append(plate("slit", q, n, 0.036))
    pts, n = side_quad(hi0, hi1, 6, 0.0, 0.0)
    c = sum(pts, Vector()) / 4 + Vector((0, 0, -0.02))
    side = (pts[1] - pts[0]).normalized()
    up = (pts[3] - pts[0]).normalized()
    diamond = [c - up * 0.09, c + side * 0.055, c + up * 0.09, c - side * 0.055]
    brass.append(plate("diamond_mount", shrink(diamond, 1.4), n, 0.022))
    glow.append(plate("diamond", diamond, n, 0.032))
    # back (+Y): horizontal vent slats on both blocks
    for t in (0.28, 0.47, 0.66):
        pts, n = face_rect(lo0, lo1, 2, 0.18, 0.82, t, t + 0.1)
        stone.append(plate("slat", pts, n, 0.035))
    pts, n = side_quad(hi0, hi1, 2, 0.32, 0.25)
    glow.append(plate("back_slot", pts, n, 0.02))
    brass.append(plate("back_slot_frame", shrink(pts, 1.25), n, 0.012))

    # head: a smooth pod under a faceted helmet tipped back so its brow overhangs the eye
    # the head is modelled at 1/HEAD_SCALE and scaled up about its centre once built
    HEAD_SCALE = 1.2
    hz = z0 + 0.86
    hc = Vector((0, 0, hz))
    before_head = set(col.objects)
    hb = bmesh.new()
    bmesh.ops.create_uvsphere(hb, u_segments=24, v_segments=16, radius=0.3)
    bmesh.ops.scale(hb, vec=(1.0, 1.05, 0.92), verts=hb.verts)
    pod = mesh_obj("pod", hb)
    pod.location = hc
    smooth_parts.append(pod)

    HR = 0.33
    tip = Matrix.Translation(hc) @ Matrix.Rotation(math.radians(-32), 4, "X")
    sb = bmesh.new()
    bmesh.ops.create_uvsphere(sb, u_segments=16, v_segments=12, radius=HR)
    cut = bmesh.ops.bisect_plane(sb, geom=sb.verts[:] + sb.edges[:] + sb.faces[:],
                                 plane_co=(0, 0, -0.04), plane_no=(0, 0, 1), clear_inner=True)
    bmesh.ops.holes_fill(sb, edges=[e for e in sb.edges if e.is_boundary], sides=0)
    sb.transform(tip)
    stone.append(mesh_obj("helmet", sb))
    rim_r = math.sqrt(HR ** 2 - 0.04 ** 2)
    brass.append(torus("rim", rim_r, 0.022, segs=32, rsegs=6,
                       matrix=tip @ Matrix.Translation((0, 0, -0.04))))
    # a ridge over the crown, front brow to back rim, square in section so it reads as faceted
    # torus local x -> back (+Y), local y -> up, so the arc runs back rim, crown, front brow
    to_yz = Matrix(((0, 0, 1, 0), (1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 0, 1)))
    arc = (-0.13, math.pi + 0.13)
    brass.append(torus("keel", HR + 0.004, 0.026, segs=16, rsegs=4, arc=arc, matrix=tip @ to_yz))
    for sx in (-1, 1):
        stone.append(torus("band", HR - 0.004, 0.02, segs=14, rsegs=4, arc=arc,
                           matrix=tip @ Matrix.Rotation(sx * 0.45, 4, "Y") @ to_yz))

    # eye on the front (-Y): stone band, brass socket with bolts, glowing iris and lens, dark pupil
    ez = hz - 0.05
    fy = -0.3
    ax = (math.pi / 2, 0, 0)
    stone.append(torus("eye_band", 0.19, 0.03, (0, fy + 0.03, ez), ax, segs=24, rsegs=6))
    brass.append(cyl("socket", 0.155, 0.14, (0, fy - 0.01, ez), ax, segs=24))
    stone.append(cyl("recess", 0.118, 0.02, (0, fy - 0.065, ez), ax, segs=24))
    glow.append(torus("iris", 0.098, 0.016, (0, fy - 0.075, ez), ax, segs=24, rsegs=6))
    glow.append(cyl("lens", 0.08, 0.04, (0, fy - 0.08, ez), ax, segs=20, r2=0.05))
    stone.append(cyl("pupil", 0.032, 0.02, (0, fy - 0.1, ez), ax, segs=12))
    for k in range(6):
        a = math.pi / 6 + k * math.pi / 3
        brass.append(cyl("bolt", 0.013, 0.02, (0.137 * math.cos(a), fy - 0.08, ez + 0.137 * math.sin(a)),
                         ax, segs=6))

    # back of the head: a brass hex boss ringed by a rune, under the helmet's back slope
    d = Vector((0, 1, 0.05)).normalized()
    brass.append(aligned(cyl("boss", 0.07, 0.07, (0, 0, 0), segs=6), d, hc + d * 0.33))
    glow.append(aligned(torus("boss_ring", 0.105, 0.016, segs=24, rsegs=6), d, hc + d * 0.325))
    brass.append(aligned(cyl("boss_cap", 0.04, 0.03, (0, 0, 0), segs=6, r2=0.025), d, hc + d * 0.375))

    # hex crest on the crown with a glowing gem
    cy = 0.13
    crest_rings = []
    for z, r in ((0.2, 0.12), (0.27, 0.13), (0.32, 0.13), (0.36, 0.085)):
        crest_rings.append([Vector((r * math.cos(math.pi / 6 + k * math.pi / 3),
                                    cy + r * math.sin(math.pi / 6 + k * math.pi / 3), hz + z)) for k in range(6)])
    brass.append(loft("crest", crest_rings))
    for k in range(6):
        pts, n = side_quad(crest_rings[1], crest_rings[2], k, 0.22, 0.2)
        stone.append(plate("crest_facet", pts, n, 0.01))
    glow.append(cyl("gem", 0.06, 0.07, (0, cy, hz + 0.39), (0, 0, math.pi / 6), segs=6, r2=0.0))

    # fin: an angular blade sweeping up and back from a hex hub on the left (-X) side of the head
    def blade(name, outline, hub_at, lean, yaw, thick, scale=1.0, ridge=True, slit=True):
        bm = bmesh.new()
        flat = [Vector((0, u * scale, v * scale)) for u, v in outline]
        prism3(bm, [p + Vector((-thick / 2, 0, 0)) for p in flat], Vector((1, 0, 0)), thick)
        if ridge:
            inner = shrink(flat, 0.62)
            for sx in (-1, 1):
                prism3(bm, [p + Vector((sx * thick / 2, 0, 0)) for p in inner], Vector((sx, 0, 0)), 0.012)
        o = mesh_obj(name, bm)
        bevel(o, 0.006, 1)
        M = Matrix.Translation(hub_at) @ Matrix.Rotation(yaw, 4, "Z") @ Matrix.Rotation(lean, 4, "Y")
        o.data.transform(M)
        parts = [o]
        if slit:
            g = bmesh.new()
            a, b = flat[1].lerp(flat[6], 0.5), flat[3]
            dirn = (b - a).normalized()
            nrm = Vector((1, 0, 0)).cross(dirn).normalized() * 0.012
            s0, s1 = a + dirn * 0.08, a.lerp(b, 0.78)
            q = [s0 - nrm, s1 - nrm, s1 + nrm, s0 + nrm]
            prism3(g, [p + Vector((-thick / 2 - 0.016, 0, 0)) for p in q], Vector((1, 0, 0)), thick + 0.032)
            go = mesh_obj(name + "_slit", g)
            go.data.transform(M)
            parts.append(go)
        return parts

    fin_outline = [(-0.2, -0.1), (0.12, -0.16), (0.32, 0.02), (0.44, 0.44),
                   (0.28, 0.36), (0.08, 0.25), (-0.15, 0.2)]
    hub_y, hub_z = 0.06, hz + 0.02
    brass.append(cyl("hub_l", 0.1, 0.12, (-0.3, hub_y, hub_z), (0, math.pi / 2, 0), segs=6))
    brass.append(cyl("hub_l_cap", 0.055, 0.04, (-0.37, hub_y, hub_z), (0, math.pi / 2, 0), segs=6))
    fin, fin_slit = blade("fin", fin_outline, Vector((-0.38, hub_y, hub_z)), math.radians(-24),
                          math.radians(4), 0.05)
    stone.append(fin)
    glow.append(fin_slit)
    # a short vane on the right so that side is not bare
    brass.append(cyl("hub_r", 0.075, 0.1, (0.29, hub_y, hub_z), (0, math.pi / 2, 0), segs=6))
    vane = blade("vane", fin_outline, Vector((0.35, hub_y, hub_z)), math.radians(14), 0.0, 0.035,
                 scale=0.5, ridge=False, slit=False)
    stone += vane

    grow = Matrix.Translation(hc) @ Matrix.Scale(HEAD_SCALE, 4) @ Matrix.Translation(-hc)
    for o in set(col.objects) - before_head:
        o.matrix_world = grow @ o.matrix_world

    for p in brass:
        paint(p, brass_mat)
    for p in glow:
        paint(p, rune_mat)
    for p in smooth_parts:
        smooth(p)
    o = join(stone + smooth_parts + brass + glow, name)
    fix_normals(o)
    o.location = (0, 0, 0)
    return o


piece = wall_sentinel("Wall_Sentinel")

# ---------- stats ----------
piece.data.calc_loop_triangles()
vs = [v.co for v in piece.data.vertices]
plan_r = max(math.hypot(v.x, v.y) for v in vs)
print(f"STATS tris={len(piece.data.loop_triangles)} verts={len(vs)} plan_r={plan_r:.3f} "
      f"zmin={min(v.z for v in vs):.3f} zmax={max(v.z for v in vs):.3f} loc={tuple(piece.location)}")
far = sorted(vs, key=lambda v: -math.hypot(v.x, v.y))[0]
above = [v for v in vs if v.z > BASE_TOP + 0.05]
print(f"STATS plan_r above the base={max(math.hypot(v.x, v.y) for v in above):.3f}")
print(f"STATS farthest vert {tuple(round(c, 3) for c in far)}")

try:
    scene.render.engine = "CYCLES"
except TypeError as e:
    print(e)
scene.cycles.device = "CPU"

# ---------- texture bake ----------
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
        for m in (mat, rune_mat, brass_mat):
            nt = m.node_tree
            for n in [n for n in nt.nodes if n.type == "TEX_IMAGE"]:
                nt.nodes.remove(n)
            node = nt.nodes.new("ShaderNodeTexImage")
            node.image = img
            nt.nodes.active = node
            node.select = True
        bpy.ops.object.bake(type=bake_type, margin=8, use_clear=True, **kw)
        img.filepath_raw = f"{OUT}/blackstone_wall_sentinel_{img_name}.png"
        img.file_format = "PNG"
        img.save()
        return img

    albedo = bake_into("albedo", "DIFFUSE", pass_filter={"COLOR"})
    emission = bake_into("emission", "EMIT")

    baked = bpy.data.materials.new("BlackstoneWallSentinel")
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

# ---------- staging: camera and lights ride a rig that turns to each view ----------
bpy.ops.mesh.primitive_plane_add(size=30, location=(0, 0, -0.001))
floor = bpy.context.active_object
floor.name = "Backdrop"
fm = bpy.data.materials.new("Backdrop")
fm.use_nodes = True
fbsdf = next(n for n in fm.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
fbsdf.inputs["Base Color"].default_value = (0.035, 0.026, 0.02, 1)
fbsdf.inputs["Roughness"].default_value = 0.9
floor.data.materials.append(fm)

world = bpy.data.worlds.new("World")
scene.world = world
world.use_nodes = True
bg = next(n for n in world.node_tree.nodes if n.type == "BACKGROUND")
bg.inputs["Color"].default_value = (0.01, 0.008, 0.007, 1)

rig = bpy.data.objects.new("Rig", None)
scene.collection.objects.link(rig)
TARGET = Vector((0, 0, 0.7))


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
    lo.rotation_euler = (TARGET - lo.location).to_track_quat("-Z", "Y").to_euler()
    lo.parent = rig
    return lo


light("Key", "SPOT", (3.0, -2.5, 3.6), 2500, (1.0, 0.68, 0.4))
light("Fill", "AREA", (-3.5, -3.0, 2.0), 150, (0.6, 0.72, 1.0), 3.0)
light("Rim", "AREA", (0.0, 3.5, 3.0), 400, (1.0, 0.85, 0.7), 2.0)

cam_d = bpy.data.cameras.new("Cam")
cam_d.lens = 50
cam = bpy.data.objects.new("Camera", cam_d)
scene.collection.objects.link(cam)
cam.parent = rig
scene.camera = cam

scene.cycles.samples = 32 if FAST else 128
scene.cycles.use_denoising = True
scene.render.resolution_x = 720 if FAST else 1100
scene.render.resolution_y = 820 if FAST else 1250
looks = [i.identifier for i in scene.view_settings.bl_rna.properties["look"].enum_items]
if "AgX - Medium High Contrast" in looks:
    scene.view_settings.look = "AgX - Medium High Contrast"

if not FAST:
    bpy.ops.wm.save_as_mainfile(filepath=OUT + "/blackstone_wall_sentinel.blend")
    bpy.ops.object.select_all(action="DESELECT")
    piece.select_set(True)
    bpy.ops.export_scene.gltf(filepath=OUT + "/blackstone_wall_sentinel.glb", use_selection=True,
                              export_format="GLB")

# (view name, rig yaw in degrees, camera position before the yaw)
VIEWS = [("front", 0, (-1.1, -4.2, 2.3)), ("back", 180, (-1.1, -4.2, 2.3)),
         ("side", -90, (-0.6, -4.3, 2.0)), ("side_r", 90, (-0.6, -4.3, 2.0)),
         ("top", 0, (0.0, -1.4, 5.0))]
if not FAST:
    VIEWS = VIEWS[:3]
prefix = "fast_" if FAST else "blackstone_wall_sentinel_"
for view, yaw, pos in VIEWS:
    rig.rotation_euler = (0, 0, math.radians(yaw))
    cam.location = pos
    cam.rotation_euler = (TARGET - Vector(pos)).to_track_quat("-Z", "Y").to_euler()
    scene.render.filepath = f"{OUT}/{prefix}{view}.png"
    bpy.ops.render.render(write_still=True)
print("STATS done")
