"""Drone: a green tripod enemy on a round base, built to stand in one hex slot.

blender -b --factory-startup -P build_drone.py -- <outdir> [--fast]
--fast skips the texture bake and the exports and renders the procedural materials.
Origin is the centre of the base bottom. The eyes and beak face -Y.
"""
import bpy, bmesh, math, os, random, sys
from mathutils import Vector, Matrix

ARGS = sys.argv[sys.argv.index("--") + 1:]
OUT = os.path.abspath(ARGS[0])
FAST = "--fast" in ARGS
random.seed(11)

bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
col = bpy.data.collections.new("Drone")
scene.collection.children.link(col)

BASE_R = 0.21
BASE_H = 0.03
GROUND_TOP = BASE_H + 0.004
KNEE_Z = 0.395


def srgb(h):
    """Hex colour as the linear RGBA that shader inputs expect."""
    c = [((int(h[i:i + 2], 16) / 255) ** 2.2) for i in (1, 3, 5)]
    return (c[0], c[1], c[2], 1.0)


def new_mat(name):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    nt = m.node_tree
    b = next(n for n in nt.nodes if n.type == "BSDF_PRINCIPLED")
    return m, nt, b


def painted_mat(name, dark, light, edge, noise_scale=10.0, ao_dist=0.03, bevel_r=0.003,
                low_dark=None, rough=0.5):
    """Noise-mottled paint, darker in crevices and paler on worn edges; low_dark=(z0, z1, f) darkens to f below z0."""
    m, nt, b = new_mat(name)
    N, L = nt.nodes, nt.links
    noise = N.new("ShaderNodeTexNoise")
    noise.inputs["Scale"].default_value = noise_scale
    noise.inputs["Detail"].default_value = 8.0
    mottle = N.new("ShaderNodeValToRGB")
    mottle.color_ramp.elements[0].color = dark
    mottle.color_ramp.elements[1].color = light
    mottle.color_ramp.elements[0].position = 0.35
    mottle.color_ramp.elements[1].position = 0.7
    L.new(noise.outputs["Fac"], mottle.inputs["Fac"])
    bev = N.new("ShaderNodeBevel")
    bev.inputs["Radius"].default_value = bevel_r
    geo = N.new("ShaderNodeNewGeometry")
    dot = N.new("ShaderNodeVectorMath")
    dot.operation = "DOT_PRODUCT"
    L.new(bev.outputs["Normal"], dot.inputs[0])
    L.new(geo.outputs["Normal"], dot.inputs[1])
    edge_mask = N.new("ShaderNodeMapRange")
    edge_mask.inputs["From Min"].default_value = 0.985
    edge_mask.inputs["From Max"].default_value = 0.85
    L.new(dot.outputs["Value"], edge_mask.inputs["Value"])
    worn = N.new("ShaderNodeMix")
    worn.data_type = "RGBA"
    L.new(edge_mask.outputs["Result"], worn.inputs["Factor"])
    L.new(mottle.outputs["Color"], worn.inputs["A"])
    worn.inputs["B"].default_value = edge
    ao = N.new("ShaderNodeAmbientOcclusion")
    ao.inputs["Distance"].default_value = ao_dist
    shade = N.new("ShaderNodeMix")
    shade.data_type = "RGBA"
    shade.blend_type = "MULTIPLY"
    shade.inputs["Factor"].default_value = 0.9
    L.new(worn.outputs["Result"], shade.inputs["A"])
    L.new(ao.outputs["AO"], shade.inputs["B"])
    out = shade
    if low_dark:
        z0, z1, f = low_dark
        tc = N.new("ShaderNodeTexCoord")
        sep = N.new("ShaderNodeSeparateXYZ")
        L.new(tc.outputs["Object"], sep.inputs["Vector"])
        fade = N.new("ShaderNodeMapRange")
        fade.inputs["From Min"].default_value = z0
        fade.inputs["From Max"].default_value = z1
        fade.inputs["To Min"].default_value = f
        fade.inputs["To Max"].default_value = 1.0
        L.new(sep.outputs["Z"], fade.inputs["Value"])
        low = N.new("ShaderNodeMix")
        low.data_type = "RGBA"
        low.blend_type = "MULTIPLY"
        low.inputs["Factor"].default_value = 1.0
        L.new(shade.outputs["Result"], low.inputs["A"])
        L.new(fade.outputs["Result"], low.inputs["B"])
        out = low
    L.new(out.outputs["Result"], b.inputs["Base Color"])
    b.inputs["Roughness"].default_value = rough
    return m


teal = painted_mat("Teal", srgb("#0c3a33"), srgb("#1f7a6a"), srgb("#4aa593"), low_dark=(0.06, 0.3, 0.3))
thorax_mat = painted_mat("Thorax", srgb("#06201d"), srgb("#12504a"), srgb("#3a8a78"), noise_scale=14.0)
charcoal = painted_mat("Charcoal", srgb("#22242a"), srgb("#2f3139"), srgb("#4a4d57"), noise_scale=18.0, rough=0.7)
ground = painted_mat("Ground", srgb("#4a4c53"), srgb("#80838c"), srgb("#959aa3"), noise_scale=90.0,
                     ao_dist=0.02, rough=0.9)
chip_mat = painted_mat("Chip", srgb("#8d939d"), srgb("#b9c0ca"), srgb("#dde2e8"), noise_scale=40.0, rough=0.8)

eye_mat, _, eb = new_mat("Eye")
eb.inputs["Base Color"].default_value = srgb("#c01818")
eb.inputs["Emission Color"].default_value = srgb("#e01010")
eb.inputs["Emission Strength"].default_value = 1.0
eb.inputs["Roughness"].default_value = 0.15
eb.inputs["Metallic"].default_value = 0.0  # metallic bakes to black diffuse
ALL_MATS = [teal, thorax_mat, charcoal, ground, chip_mat, eye_mat]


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


def join(objs, name):
    bpy.ops.object.select_all(action="DESELECT")
    for o in objs:
        o.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]
    bpy.ops.object.join()
    o = bpy.context.active_object
    o.name = name
    o.data.name = name
    return o


def fix_normals(o):
    bm = bmesh.new()
    bm.from_mesh(o.data)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    bm.to_mesh(o.data)
    bm.free()


def loft(name, rings, bottom_cap=True, top_cap=True):
    """Surface through rings of equal length, bottom to top, with optional end caps."""
    b = bmesh.new()
    vs = [[b.verts.new(p) for p in ring] for ring in rings]
    k = len(rings[0])
    if bottom_cap:
        b.faces.new(vs[0][::-1])
    if top_cap:
        b.faces.new(vs[-1])
    for lo, hi in zip(vs, vs[1:]):
        for i in range(k):
            j = (i + 1) % k
            b.faces.new((lo[i], lo[j], hi[j], hi[i]))
    return mesh_obj(name, b)


def circle(r, z, segs, cx=0.0, cy=0.0, ry=None):
    ry = r if ry is None else ry
    return [Vector((cx + r * math.cos(2 * math.pi * k / segs), cy + ry * math.sin(2 * math.pi * k / segs), z))
            for k in range(segs)]


def tube(name, pts, radii, sides=6):
    b = bmesh.new()
    n = len(pts)
    rings = []
    u = None
    for i in range(n):
        t = (pts[min(i + 1, n - 1)] - pts[max(i - 1, 0)]).normalized()
        if u is None:
            ref = Vector((0, 0, 1)) if abs(t.z) < 0.9 else Vector((1, 0, 0))
            u = t.cross(ref).normalized()
        else:
            u = (u - t * u.dot(t)).normalized()
        v = t.cross(u)
        rings.append([b.verts.new(pts[i] + (u * math.cos(2 * math.pi * k / sides)
                                            + v * math.sin(2 * math.pi * k / sides)) * radii[i])
                      for k in range(sides)])
    b.faces.new(rings[0][::-1])
    b.faces.new(rings[-1])
    for lo, hi in zip(rings, rings[1:]):
        for i in range(sides):
            j = (i + 1) % sides
            b.faces.new((lo[i], lo[j], hi[j], hi[i]))
    return mesh_obj(name, b)


def sphere(name, r, at, u=8, v=6, squash=(1, 1, 1)):
    b = bmesh.new()
    bmesh.ops.create_uvsphere(b, u_segments=u, v_segments=v, radius=r)
    bmesh.ops.scale(b, vec=Vector(squash), verts=b.verts)
    bmesh.ops.translate(b, vec=Vector(at), verts=b.verts)
    return smooth(mesh_obj(name, b))


CORE_X = 0.08
WING_TIP_X = 0.18
NX, NT = 20, 8
EYE_X, EYE_T = 0.066, 0.03


def smoothstep01(a):
    a = max(0.0, min(1.0, a))
    return a * a * (3 - 2 * a)


def wing_q(x):
    """0 across the core, rising to 1 at the wing tip."""
    return max(0.0, min(1.0, (abs(x) - CORE_X) / (WING_TIP_X - CORE_X)))


def front_edge_y(x):
    r = min(abs(x) / CORE_X, 1.0)
    q = wing_q(x)
    return -0.115 + 0.03 * r * r - 0.035 * q * q


def back_edge_y(x):
    r = min(abs(x) / CORE_X, 1.0)
    q = wing_q(x)
    chord = (0.255 - 0.06 * r * r) * (1 - q ** 1.4) + 0.012
    return front_edge_y(x) + chord


def hump(front_to_back):
    """Height profile front to back: steep at the front, peak a third of the way back, gentle slope behind."""
    return math.sin(math.pi * front_to_back ** 0.7) ** 0.9 if 0 < front_to_back < 1 else 0.0


def shell_top(x, front_to_back):
    r = min(abs(x) / CORE_X, 1.0)
    q = wing_q(x)
    mid = (0.545 + 0.06 * (1 - r * r) + 0.03 * math.sin(math.pi * q)
           - 0.03 * q ** 1.5 - 0.055 * q ** 3)
    drop = 0.075 * (1 - q) + 0.02 * q
    y = front_edge_y(x) + front_to_back * (back_edge_y(x) - front_edge_y(x))
    return Vector((x, y, mid - drop * (1 - hump(front_to_back))))


def shell_thick(x, front_to_back):
    q = wing_q(x)
    return 0.01 + 0.07 * (1 - q) ** 1.5 * hump(front_to_back) ** 0.6


def carapace(name):
    b = bmesh.new()
    top, bot = [], []
    for i in range(NX + 1):
        x = -WING_TIP_X + 2 * WING_TIP_X * i / NX
        trow, brow = [], []
        for j in range(NT + 1):
            front_to_back = j / NT
            p = shell_top(x, front_to_back)
            trow.append(b.verts.new(p))
            brow.append(b.verts.new(p - Vector((0, 0, shell_thick(x, front_to_back)))))
        top.append(trow)
        bot.append(brow)
    for i in range(NX):
        for j in range(NT):
            b.faces.new((top[i][j], top[i + 1][j], top[i + 1][j + 1], top[i][j + 1]))
            b.faces.new((bot[i][j], bot[i][j + 1], bot[i + 1][j + 1], bot[i + 1][j]))
    for j in range(NT):
        b.faces.new((top[0][j], top[0][j + 1], bot[0][j + 1], bot[0][j]))
        b.faces.new((top[NX][j], bot[NX][j], bot[NX][j + 1], top[NX][j + 1]))
    for i in range(NX):
        b.faces.new((top[i][0], bot[i][0], bot[i + 1][0], top[i + 1][0]))
        b.faces.new((top[i][NT], top[i + 1][NT], bot[i + 1][NT], bot[i][NT]))
    return smooth(mesh_obj(name, b))


def ridge_along(name, x, r):
    """Raised ridge over the crown from the front edge to the back edge at a fixed x."""
    ts = [0.06 + 0.88 * k / 9 for k in range(10)]
    pts = [shell_top(x, front_to_back) + Vector((0, 0, 0.0005)) for front_to_back in ts]
    rad = [r * (0.45 + 0.55 * math.sin(math.pi * k / 9)) for k in range(10)]
    return smooth(tube(name, pts, rad, sides=4))


def band_across(name, front_to_back, r, half):
    """Raised band over the crown from one wing to the other at a fixed front-to-back position."""
    xs = [-half + 2 * half * k / 12 for k in range(13)]
    pts = [shell_top(x, front_to_back) + Vector((0, 0, 0.0005)) for x in xs]
    return smooth(tube(name, pts, [r * (0.4 + 0.6 * math.sin(math.pi * k / 12)) for k in range(13)], sides=4))


def leg(name, hip, knee, foot):
    mid = hip.lerp(knee, 0.5) + Vector((0, 0, 0.012))
    thigh = smooth(tube(name + "_thigh", [hip, mid, knee], [0.0145, 0.0145, 0.014], sides=6))
    n = 9
    pts = [knee.lerp(foot, k / (n - 1)) for k in range(n)]
    rad = []
    for k in range(n):
        f = k / (n - 1)
        r = 0.0145 * (1 - f) + 0.003 * f
        if k in (2, 4, 6):
            r *= 1.35
        rad.append(r)
    shin = smooth(tube(name + "_shin", pts, rad, sides=6))
    joint = sphere(name + "_knee", 0.019, knee, u=8, v=5)
    return [thigh, shin, joint]


def thorax(name):
    rings = []
    zs = [0.27 + 0.0245 * k for k in range(10)]
    for k, z in enumerate(zs):
        f = k / 9
        r = 0.017 + 0.03 * f ** 0.8
        if k % 2 == 1:
            r *= 1.35
        rings.append(circle(r, z, 8, 0.0, 0.004, ry=r * 1.15))
    return smooth(loft(name, rings))


def base_pieces():
    out = []
    ring = lambda r, z: circle(r, z, 40)
    # The rim is an open band and the ground closes its top. The underside is never seen on the board,
    # so leaving it out gives its texture space to the drone.
    out.append(paint(loft("base", [ring(0.2, 0.0), ring(0.21, 0.004), ring(0.21, BASE_H - 0.005),
                                   ring(0.2, BASE_H)], bottom_cap=False, top_cap=False), charcoal))
    out.append(paint(loft("ground", [ring(0.2, BASE_H), ring(0.195, GROUND_TOP)], bottom_cap=False), ground))
    return out


def rubble(feet):
    out = []
    n = 0
    while n < 9:
        a = random.uniform(0, 2 * math.pi)
        d = random.uniform(0.07, 0.175)
        p = Vector((d * math.cos(a), d * math.sin(a), 0))
        if any((p - f.to_2d().to_3d()).length < 0.035 for f in feet):
            continue
        s = random.uniform(0.011, 0.024)
        b = bmesh.new()
        bmesh.ops.create_cube(b, size=1.0)
        for v in b.verts:
            v.co = Vector((v.co.x * s * random.uniform(0.7, 1.4) + random.uniform(-0.15, 0.15) * s,
                           v.co.y * s * random.uniform(0.7, 1.4) + random.uniform(-0.15, 0.15) * s,
                           v.co.z * s * random.uniform(0.5, 0.9)))
        b.transform(Matrix.Translation((p.x, p.y, GROUND_TOP + s * 0.2)) @
                    Matrix.Rotation(random.uniform(0, 6.28), 4, "Z") @ Matrix.Rotation(random.uniform(-0.3, 0.3), 4, "X"))
        out.append(paint(mesh_obj("chip", b), chip_mat))
        n += 1
    return out


def drone(name):
    parts = []
    c = carapace("carapace")
    parts.append(paint(c, teal))
    for x, r in ((0.0, 0.008), (-0.05, 0.0065), (0.05, 0.0065)):
        parts.append(paint(ridge_along("ridge", x, r), teal))
    for front_to_back, r in ((0.5, 0.0065), (0.72, 0.006)):
        parts.append(paint(band_across("band", front_to_back, r, 0.15), teal))

    parts.append(paint(thorax("thorax"), thorax_mat))

    hips = [Vector((-0.025, -0.02, 0.335)), Vector((0.025, -0.02, 0.335)), Vector((0.0, 0.04, 0.325))]
    knees = [Vector((-0.105, -0.085, KNEE_Z)), Vector((0.105, -0.085, KNEE_Z)), Vector((0.0, 0.135, KNEE_Z))]
    feet = [Vector((-0.055, -0.075, BASE_H - 0.003)), Vector((0.055, -0.075, BASE_H - 0.003)),
            Vector((0.0, 0.10, BASE_H - 0.003))]
    for nm, h, k, f in zip(("leg_l", "leg_r", "leg_b"), hips, knees, feet):
        for p in leg(nm, h, k, f):
            parts.append(paint(p, teal))

    beak = tube("beak", [Vector((0, -0.105, 0.535)), Vector((0, -0.116, 0.49)), Vector((0, -0.121, 0.44))],
                [0.017, 0.011, 0.0025], sides=5)
    parts.append(paint(smooth(beak), teal))

    for sx in (-1, 1):
        at = shell_top(sx * EYE_X, EYE_T) + Vector((0, -0.004, 0))
        parts.append(paint(sphere("eye", 0.016, at, u=8, v=6), eye_mat))

    parts += base_pieces()
    parts += rubble(feet)
    o = join(parts, name)
    fix_normals(o)
    return o


piece = drone("Drone")
piece.location = (0, 0, 0)

piece.data.calc_loop_triangles()
vs = [v.co for v in piece.data.vertices]
print(f"STATS tris={len(piece.data.loop_triangles)} verts={len(vs)} "
      f"zmin={min(v.z for v in vs):.3f} zmax={max(v.z for v in vs):.3f} loc={tuple(piece.location)}")
print(f"STATS plan_r={max(math.hypot(v.x, v.y) for v in vs):.3f} "
      f"plan_r_above_base={max(math.hypot(v.x, v.y) for v in vs if v.z > GROUND_TOP + 0.03):.3f} "
      f"x_span_above_base={max(v.x for v in vs if v.z > 0.4) - min(v.x for v in vs if v.z > 0.4):.3f} "
      f"wing_span={2 * WING_TIP_X:.3f}")
far = max(vs, key=lambda v: math.hypot(v.x, v.y))
print(f"STATS farthest vert {tuple(round(c, 3) for c in far)}")
print(f"STATS materials={[m.name for m in piece.data.materials]}")

try:
    scene.render.engine = "CYCLES"
except TypeError as e:
    print(e)
scene.cycles.device = "CPU"

if not FAST:
    TEX = 1024
    scene.cycles.samples = 64
    bpy.ops.object.select_all(action="DESELECT")
    piece.select_set(True)
    bpy.context.view_layer.objects.active = piece
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.smart_project(angle_limit=math.radians(60), island_margin=0.003)
    bpy.ops.uv.pack_islands(margin=0.003, rotate=True)
    bpy.ops.object.mode_set(mode="OBJECT")

    def bake_into(img_name, bake_type, **kw):
        img = bpy.data.images.new(img_name, TEX, TEX, alpha=False)
        for m in ALL_MATS:
            nt = m.node_tree
            for n in [n for n in nt.nodes if n.type == "TEX_IMAGE"]:
                nt.nodes.remove(n)
            node = nt.nodes.new("ShaderNodeTexImage")
            node.image = img
            nt.nodes.active = node
            node.select = True
        bpy.ops.object.bake(type=bake_type, margin=6, use_clear=True, **kw)
        img.filepath_raw = f"{OUT}/drone_{img_name}.png"
        img.file_format = "PNG"
        img.save()
        return img

    albedo = bake_into("albedo", "DIFFUSE", pass_filter={"COLOR"})
    emission = bake_into("emission", "EMIT")

    baked = bpy.data.materials.new("Drone")
    baked.use_nodes = True
    bnt2 = baked.node_tree
    pb = next(n for n in bnt2.nodes if n.type == "BSDF_PRINCIPLED")
    ta = bnt2.nodes.new("ShaderNodeTexImage"); ta.image = albedo
    te = bnt2.nodes.new("ShaderNodeTexImage"); te.image = emission
    bnt2.links.new(ta.outputs["Color"], pb.inputs["Base Color"])
    bnt2.links.new(te.outputs["Color"], pb.inputs["Emission Color"])
    pb.inputs["Emission Strength"].default_value = 1.0
    # One roughness for the whole piece; glossier than this makes the crown and base glare white.
    pb.inputs["Roughness"].default_value = 0.75
    piece.data.materials.clear()
    piece.data.materials.append(baked)

bpy.ops.mesh.primitive_plane_add(size=30, location=(0, 0, -0.001))
floor = bpy.context.active_object
floor.name = "Backdrop"
fm = bpy.data.materials.new("Backdrop")
fm.use_nodes = True
fbsdf = next(n for n in fm.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
fbsdf.inputs["Base Color"].default_value = (0.09, 0.075, 0.065, 1)
fbsdf.inputs["Roughness"].default_value = 0.9
floor.data.materials.append(fm)

world = bpy.data.worlds.new("World")
scene.world = world
world.use_nodes = True
bg = next(n for n in world.node_tree.nodes if n.type == "BACKGROUND")
bg.inputs["Color"].default_value = (0.03, 0.026, 0.024, 1)

rig = bpy.data.objects.new("Rig", None)
scene.collection.objects.link(rig)
TARGET = Vector((0, 0, 0.3))


def light(name, kind, loc, energy, color, size=1.0):
    ld = bpy.data.lights.new(name, kind)
    ld.energy = energy
    ld.color = color
    if kind == "SPOT":
        ld.spot_size = 1.1
        ld.spot_blend = 0.6
        ld.shadow_soft_size = 0.12
    if kind == "AREA":
        ld.size = size
    lo = bpy.data.objects.new(name, ld)
    scene.collection.objects.link(lo)
    lo.location = loc
    lo.rotation_euler = (TARGET - lo.location).to_track_quat("-Z", "Y").to_euler()
    lo.parent = rig
    return lo


light("Key", "SPOT", (1.5, -1.3, 1.9), 700, (1.0, 0.8, 0.6))
light("Fill", "AREA", (-1.8, -1.5, 1.0), 45, (0.65, 0.78, 1.0), 1.5)
light("Rim", "AREA", (0.0, 1.8, 1.5), 120, (0.9, 1.0, 0.95), 1.0)

cam_d = bpy.data.cameras.new("Cam")
cam_d.lens = 85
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
    bpy.ops.wm.save_as_mainfile(filepath=OUT + "/drone.blend")
    bpy.ops.object.select_all(action="DESELECT")
    piece.select_set(True)
    bpy.ops.export_scene.gltf(filepath=OUT + "/drone.glb", use_selection=True, export_format="GLB")

VIEWS = [("front", 0, (-0.4, -1.75, 0.5)), ("back", 180, (-0.4, -1.75, 0.5)),
         ("side", -90, (-0.3, -1.75, 0.45)), ("top", 0, (0.0, -0.5, 1.9))]
if not FAST:
    VIEWS = VIEWS[:3]
prefix = "fast_" if FAST else "drone_"
for view, yaw, pos in VIEWS:
    rig.rotation_euler = (0, 0, math.radians(yaw))
    cam.location = pos
    cam.rotation_euler = (TARGET - Vector(pos)).to_track_quat("-Z", "Y").to_euler()
    scene.render.filepath = f"{OUT}/{prefix}{view}.png"
    bpy.ops.render.render(write_still=True)
print("STATS done")
