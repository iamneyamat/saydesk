"""Ready parts for Blender scenes: real sizes in metres, Z up.
from saydesk_kit import *   (scripts started with Blender-Run)"""
import bpy, math, os, sys, time
from mathutils import Vector

def _rgb(c):
    if isinstance(c, str):
        v = [int(c.lstrip('#')[i:i + 2], 16) / 255 for i in (0, 2, 4)]
        return tuple(x / 12.92 if x <= 0.04045 else ((x + 0.055) / 1.055) ** 2.4 for x in v) + (1,)
    return tuple(c)[:3] + (1,)

def start(sky='#223047', strength=0.35):
    """Empty scene with a soft sky."""
    bpy.ops.wm.read_factory_settings(use_empty=True)
    w = bpy.data.worlds.new('World'); bpy.context.scene.world = w; w.use_nodes = True
    w.node_tree.nodes['Background'].inputs[0].default_value = _rgb(sky)
    w.node_tree.nodes['Background'].inputs[1].default_value = strength

def mat(kind='plain', color='#cccccc', rough=None, glow=0):
    """kind: plain, ceramic, metal, glass, wood, fabric, paper, liquid, glow"""
    name = f'{kind} {color}'
    if name in bpy.data.materials: return bpy.data.materials[name]
    m = bpy.data.materials.new(name); m.use_nodes = True; t = m.node_tree; n = t.nodes; b = n['Principled BSDF']; i = b.inputs
    c = _rgb(color); i['Base Color'].default_value = c
    i['Roughness'].default_value = rough if rough is not None else {'ceramic': .18, 'metal': .28, 'glass': .03, 'wood': .5, 'fabric': .95, 'paper': .9, 'liquid': .05}.get(kind, .5)
    if kind == 'metal': i['Metallic'].default_value = 1
    if kind == 'glass': i['Transmission Weight'].default_value = 1
    if kind == 'ceramic': i['Coat Weight'].default_value = .5
    if kind == 'glow':
        i['Emission Color'].default_value = c; i['Emission Strength'].default_value = glow or 6
    if kind in ('wood', 'fabric'):
        at = n.new('ShaderNodeTexCoord'); sc = n.new('ShaderNodeMapping'); noise = n.new('ShaderNodeTexNoise'); ramp = n.new('ShaderNodeValToRGB'); bump = n.new('ShaderNodeBump')
        sc.inputs['Scale'].default_value = (1.2, 14, 14) if kind == 'wood' else (160, 160, 160)
        noise.inputs['Scale'].default_value = 3 if kind == 'wood' else 2; noise.inputs['Detail'].default_value = 8; noise.inputs['Distortion'].default_value = 1.2 if kind == 'wood' else 0
        dark = tuple(x * (.38 if kind == 'wood' else .75) for x in c[:3]) + (1,)
        ramp.color_ramp.elements[0].position = .32; ramp.color_ramp.elements[0].color = dark
        ramp.color_ramp.elements[1].position = .68; ramp.color_ramp.elements[1].color = c
        bump.inputs['Strength'].default_value = .12 if kind == 'wood' else .35; bump.inputs['Distance'].default_value = .002
        t.links.new(at.outputs['Object'], sc.inputs['Vector']); t.links.new(sc.outputs[0], noise.inputs['Vector'])
        t.links.new(noise.outputs[0], ramp.inputs[0]); t.links.new(ramp.outputs[0], i['Base Color'])
        t.links.new(noise.outputs[0], bump.inputs['Height']); t.links.new(bump.outputs[0], i['Normal'])
    return m

def _made(name, me, m, at, turn):
    o = bpy.data.objects.new(name, me); bpy.context.collection.objects.link(o)
    o.location = at; o.rotation_euler[2] = math.radians(turn)
    if m: me.materials.append(m)
    return o

def box(name, size, at, m=None, bevel=.004, turn=0):
    """at = middle of its BOTTOM."""
    x, y, z = (s / 2 for s in size)
    me = bpy.data.meshes.new(name)
    me.from_pydata([(a * x, b * y, c) for c in (0, size[2]) for a, b in ((-1, -1), (1, -1), (1, 1), (-1, 1))], [],
                   [(3, 2, 1, 0), (4, 5, 6, 7), (0, 1, 5, 4), (1, 2, 6, 5), (2, 3, 7, 6), (3, 0, 4, 7)])
    o = _made(name, me, m, at, turn)
    if bevel:
        d = o.modifiers.new('Bevel', 'BEVEL'); d.width = min(bevel, min(size) * .45); d.segments = 3
        for p in me.polygons: p.use_smooth = True
        o.modifiers.new('Normals', 'WEIGHTED_NORMAL')
    return o

def lathe(name, profile, at, m=None, steps=64):
    """Round things: profile = [(radius, height), ...] from the middle of
    the bottom, outside up, and for hollow ones inside down again."""
    v, f, k = [], [], len(profile)
    for s in range(steps):
        a = 2 * math.pi * s / steps
        v += [(r * math.cos(a), r * math.sin(a), z) for r, z in profile]
    for s in range(steps):
        for j in range(k - 1):
            p, q = s * k + j, ((s + 1) % steps) * k + j
            f.append((p, q, q + 1, p + 1))
    me = bpy.data.meshes.new(name); me.from_pydata(v, [], f)
    o = _made(name, me, m, at, 0)
    w = o.modifiers.new('Weld', 'WELD'); w.merge_threshold = .00001
    for p in me.polygons: p.use_smooth = True
    d = o.modifiers.new('Edges', 'EDGE_SPLIT'); d.split_angle = math.radians(50)
    return o

def tube(name, points, radius, m=None, at=(0, 0, 0), turn=0):
    """A bent rod through the points: handles, arms, cables."""
    c = bpy.data.curves.new(name, 'CURVE'); c.dimensions = '3D'; c.bevel_depth = radius; c.bevel_resolution = 6; c.use_fill_caps = True
    s = c.splines.new('NURBS'); s.points.add(len(points) - 1); s.use_endpoint_u = True; s.order_u = min(4, len(points))
    for p, q in zip(s.points, points): p.co = (*q, 1)
    o = bpy.data.objects.new(name, c); bpy.context.collection.objects.link(o); o.location = at; o.rotation_euler[2] = math.radians(turn)
    if m: c.materials.append(m)
    return o

def text(name, words, size, at, m=None, deep=.01, stand=True, font=None):
    c = bpy.data.curves.new(name, 'FONT'); c.body = words; c.size = size; c.extrude = deep; c.bevel_depth = deep * .15; c.align_x = 'CENTER'
    c.font = bpy.data.fonts.load(font or r'C:\Windows\Fonts\segoeuib.ttf')
    o = bpy.data.objects.new(name, c); bpy.context.collection.objects.link(o); o.location = at
    if stand: o.rotation_euler[0] = math.radians(90)
    if m: c.materials.append(m)
    return o

def group(name, parts, at=(0, 0, 0), turn=0):
    """Several parts move as one."""
    e = bpy.data.objects.new(name, None); bpy.context.collection.objects.link(e); e.empty_display_size = .02
    for p in parts: p.parent = e
    e.location = at; e.rotation_euler[2] = math.radians(turn); e['group'] = 1
    return e

# ---- ready things; at = where they stand ----
def mug(at, color='#b01818', turn=-35, fill='#2a1206', r=.041, h=.095):
    c = mat('ceramic', color); t = .0035
    body = lathe('mug', [(0, 0), (r * .8, 0), (r * .92, .003), (r, .012), (r, h - .002), (r - t / 2, h), (r - t, h - .002), (r - t, .008), (0, .006)], (0, 0, 0), c)
    grip = tube('mug handle', [(r * .9, 0, h * .8), (r * 1.35, 0, h * .84), (r * 1.85, 0, h * .7), (r * 1.85, 0, h * .36), (r * 1.35, 0, h * .2), (r * .9, 0, h * .22)], .0052, c)
    parts = [body, grip]
    if fill: parts.append(lathe('mug drink', [(0, h * .84), (r - t * .9, h * .84)], (0, 0, 0), mat('liquid', fill)))
    return group('mug group', parts, at, turn)

def book(at, color='#27496d', size=(.15, .21, .028), turn=0):
    w, d, h = size; c = mat('fabric', color); t = .0025
    return group('book group', [
        box('book pages', (w - .006, d - .008, h - 2 * t), (-.001, 0, t), mat('paper', '#efe6cf'), .0005),
        box('book cover', (w, d, t), (0, 0, 0), c, .001), box('book cover top', (w, d, t), (0, 0, h - t), c, .001),
        box('book back', (t, d, h), (-w / 2 + t / 2, 0, 0), c, .001)], at, turn)

def lamp(at, color='#c9a227', shade='#f3dfb8', h=.42, power=9, turn=0):
    m = mat('metal', color)
    s = bpy.data.materials.get('lamp shade') or mat('glow', shade, glow=1.1).copy(); s.name = 'lamp shade'
    b = bpy.data.lights.new('bulb', 'POINT'); b.energy = power; b.color = (1, .62, .3); b.shadow_soft_size = .03
    bulb = bpy.data.objects.new('bulb', b); bpy.context.collection.objects.link(bulb); bulb.location = (0, 0, h - .09)
    down = bpy.data.lights.new('bulb down', 'SPOT'); down.energy = power * 3; down.color = b.color; down.spot_size = 2.0; down.spot_blend = .6
    d = bpy.data.objects.new('bulb down', down); bpy.context.collection.objects.link(d); d.location = (0, 0, h - .13)
    return group('lamp group', [
        lathe('lamp foot', [(0, 0), (.07, 0), (.072, .006), (.06, .016), (.012, .022), (.008, .03), (.0065, h - .05), (0, h - .05)], (0, 0, 0), m),
        lathe('lamp shade', [(.11, h - .15), (.075, h), (.0735, h), (.1085, h - .15)], (0, 0, 0), s), bulb, d], at, turn)

def table(size=(1.2, .7, .74), at=(0, 0, 0), color='#8a5a33'):
    """Gives the height things on it stand at: z = at[2] + size[2]"""
    w, d, h = size; m = mat('wood', color); leg = .05
    parts = [box('table top', (w, d, .035), (0, 0, h - .035), m, .004)]
    parts += [box('table leg', (leg, leg, h - .035), (x * (w / 2 - .06), y * (d / 2 - .06), 0), m, .003) for x in (-1, 1) for y in (-1, 1)]
    return group('table group', parts, at)

def room(wall='#8d7b68', floor='#5b3d26', wide=4, deep=3, high=2.6):
    """Floor and back wall behind y = 0.9, left wall at -wide/2."""
    a = box('floor', (wide, deep, .05), (0, .9 - deep / 2, -.05), mat('wood', floor), 0)
    b = box('wall back', (wide, .05, high), (0, .925, 0), mat('plain', wall, .9), 0)
    c = box('wall left', (.05, deep, high), (-wide / 2, .9 - deep / 2, 0), mat('plain', wall, .9), 0)
    for o in (a, b, c): o['ground'] = 1
    return a, b, c

def light(kind, target, side=-1, power=None, color=None, far=1.0, big=.6):
    """kind: key (main, from the front side), fill (weak, other side), rim (from behind), window (cold, large)"""
    t = Vector(target)
    where, p, c = {'key': ((.9 * side, -.9, 1.1), 22, '#ffd9ad'), 'fill': ((-1.1 * side, -1.1, .6), 6, '#bcd0ff'),
                   'rim': ((-.5 * side, .8, 1.0), 14, '#ffc890'), 'window': ((1.3 * side, .1, .9), 18, '#7fa4ff')}[kind]
    l = bpy.data.lights.new(kind, 'AREA'); l.energy = (power or p) * far * far; l.size = big * far; l.color = _rgb(color or c)[:3]
    o = bpy.data.objects.new(kind, l); bpy.context.collection.objects.link(o); o.location = t + Vector(where) * far
    o.rotation_euler = (t - o.location).to_track_quat('-Z', 'Y').to_euler()
    return o

def camera(at, target, mm=50, blur=0):
    """blur: f-number for a soft background (2.8), 0 = all sharp"""
    c = bpy.data.cameras.new('camera'); c.lens = mm; o = bpy.data.objects.new('camera', c); bpy.context.collection.objects.link(o)
    o.location = at; d = Vector(target) - o.location; o.rotation_euler = d.to_track_quat('-Z', 'Y').to_euler(); c.clip_start = .01
    if blur: c.dof.use_dof = True; c.dof.focus_distance = d.length; c.dof.aperture_fstop = blur
    bpy.context.scene.camera = o
    return o

def _spread(o, deps):
    e = o.evaluated_get(deps); me = e.to_mesh(); p = [e.matrix_world @ v.co for v in me.vertices] or [e.matrix_world.translation]; e.to_mesh_clear()
    return [min(q[i] for q in p) for i in range(3)], [max(q[i] for q in p) for i in range(3)]

def check():
    """Says what floats, sinks in, or is not in the picture."""
    from bpy_extras.object_utils import world_to_camera_view as view
    bpy.context.view_layer.update(); s = bpy.context.scene; deps = bpy.context.evaluated_depsgraph_get(); said = []
    things = {}
    for o in s.objects:
        if o.type in ('MESH', 'CURVE', 'FONT') and not o.hide_render:
            lo, hi = _spread(o, deps); top = o
            while top.parent: top = top.parent
            k = things.setdefault(top.name, [lo, hi, bool(top.get('ground'))])
            k[0] = [min(a, b) for a, b in zip(k[0], lo)]; k[1] = [max(a, b) for a, b in zip(k[1], hi)]
    for name, (lo, hi, ground) in things.items():
        if ground: continue
        under = [(h[2], n) for n, (l, h, g) in things.items() if n != name and l[0] < hi[0] and h[0] > lo[0] and l[1] < hi[1] and h[1] > lo[1] and h[2] < lo[2] + .05]
        if under:
            z, n = max(under)
            if lo[2] - z > .002: said.append(f'{name} floats {1000 * (lo[2] - z):.0f} mm over {n}')
            if z - lo[2] > .004: said.append(f'{name} sinks {1000 * (z - lo[2]):.0f} mm into {n}')
        elif lo[2] > .01: said.append(f'{name} stands on nothing (lowest point {lo[2]:.3f} m)')
        for n, (l, h, g) in things.items():
            if n > name and not g and all(min(hi[i], h[i]) - max(lo[i], l[i]) > .004 for i in range(3)): said.append(f'{name} and {n} are inside each other')
        if s.camera:
            p = [view(s, s.camera, Vector((x, y, z))) for x in (lo[0], hi[0]) for y in (lo[1], hi[1]) for z in (lo[2], hi[2])]
            if all(q.x < 0 for q in p) or all(q.x > 1 for q in p) or all(q.y < 0 for q in p) or all(q.y > 1 for q in p) or all(q.z < 0 for q in p): said.append(f'{name} is not in the picture')
            elif 'table' not in name and any(q.x < 0 or q.x > 1 or q.y < 0 or q.y > 1 for q in p): said.append(f'{name} is cut off by the edge of the picture')
    print('CHECK: ' + ('; '.join(said) if said else 'everything stands and is seen')); sys.stdout.flush()
    return said

def render(out, size=(960, 640), samples=72, quick=False, save=None):
    """quick = a small test in a few seconds. save = the .blend file."""
    s = bpy.context.scene; r = s.render; r.engine = 'CYCLES'; s.cycles.device = 'CPU'; s.cycles.samples = 20 if quick else samples
    s.cycles.use_adaptive_sampling = True; s.cycles.adaptive_threshold = .1 if quick else .03; s.cycles.use_denoising = True; s.cycles.max_bounces = 6; s.cycles.caustics_reflective = s.cycles.caustics_refractive = False
    r.resolution_x, r.resolution_y = size; r.resolution_percentage = 50 if quick else 100
    s.view_settings.view_transform = 'AgX'; s.view_settings.look = 'AgX - Medium High Contrast'
    out = os.path.abspath(out); r.filepath = out; r.image_settings.file_format = 'PNG'
    check()
    if save: bpy.ops.wm.save_as_mainfile(filepath=os.path.abspath(save)); print('SAVED: ' + os.path.abspath(save))
    t = time.time(); bpy.ops.render.render(write_still=True)
    i = bpy.data.images.load(out); px = i.pixels[:]; n = max(1, len(px) // 4 // 5000)
    light_ = sorted(.21 * px[k] + .72 * px[k + 1] + .07 * px[k + 2] for k in range(0, len(px), 4 * n)); mean = sum(light_) / len(light_)
    print(f'RENDER: {out} in {time.time() - t:.0f} s, brightness {mean:.2f} (0.2 to 0.5 is right), white {sum(v > .97 for v in light_) / len(light_):.0%}'); sys.stdout.flush()
