"""CabinetCraft Blender Cycles render worker.

Invoked by cabinetcraft-core:
  blender --background --factory-startup --python render_cabinetcraft.py -- \
      still|video --scene scene.glb --out result.png|result.mp4 \
      --width W --height H --view three_quarter|front|detail \
      [--samples N] [--staging auto|room|kitchen|none] [--poster poster.png] \
      [--duration S --fps N --move orbit|turntable|crane|static] [--open]

The GLB is exported by CabinetCraft and carries material colours, textures, UVs, gloss and
instance transforms. The script preserves them, adds bevelled edges + a staged room and lights,
renders with Cycles/AgX and writes a JSON summary line on stdout.
"""
import bpy
import bmesh
import json
import math
import os
import sys
import time
import traceback
from mathutils import Vector


# ----------------------------------------------------------------------------
# CLI
# ----------------------------------------------------------------------------
def parse_args(argv):
    args = argv[argv.index('--') + 1:] if '--' in argv else []
    out = {
        'mode': 'still', 'scene': '', 'out': '', 'width': 1600, 'height': 1000,
        'view': 'three_quarter', 'samples': 128, 'staging': 'auto', 'open': False,
        'duration': 4.0, 'fps': 24, 'move': 'orbit', 'poster': '',
    }
    i = 0
    while i < len(args):
        a = args[i]
        if a in ('still', 'video'):
            out['mode'] = a
            i += 1
        elif a == '--scene':
            out['scene'] = args[i + 1]; i += 2
        elif a == '--out':
            out['out'] = args[i + 1]; i += 2
        elif a == '--width':
            out['width'] = int(args[i + 1]); i += 2
        elif a == '--height':
            out['height'] = int(args[i + 1]); i += 2
        elif a == '--view':
            out['view'] = args[i + 1]; i += 2
        elif a == '--samples':
            out['samples'] = int(args[i + 1]); i += 2
        elif a == '--staging':
            out['staging'] = args[i + 1]; i += 2
        elif a == '--duration':
            out['duration'] = float(args[i + 1]); i += 2
        elif a == '--fps':
            out['fps'] = int(args[i + 1]); i += 2
        elif a == '--move':
            out['move'] = args[i + 1]; i += 2
        elif a == '--poster':
            out['poster'] = args[i + 1]; i += 2
        elif a == '--open':
            out['open'] = True; i += 1
        else:
            i += 1
    return out


# ----------------------------------------------------------------------------
# Colour / node helpers
# ----------------------------------------------------------------------------
def srgb_to_lin(c):
    c = c / 255.0
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def hexcol(h):
    h = h.lstrip('#')
    return tuple(srgb_to_lin(int(h[i:i + 2], 16)) for i in (0, 2, 4))


def set_principled(bsdf, **kw):
    names = {
        'color': 'Base Color', 'metallic': 'Metallic', 'rough': 'Roughness',
        'ior': 'IOR', 'alpha': 'Alpha', 'normal': 'Normal',
        'coat': 'Coat Weight', 'coat_rough': 'Coat Roughness',
        'spec': 'Specular IOR Level', 'sheen': 'Sheen Weight',
        'transmission': 'Transmission Weight',
    }
    for k, v in kw.items():
        inp = bsdf.inputs.get(names.get(k, k))
        if inp is not None:
            inp.default_value = v


def look_at(obj, target):
    d = Vector(target) - obj.location
    obj.rotation_euler = d.to_track_quat('-Z', 'Y').to_euler()


def smoothstep(t):
    t = max(0.0, min(1.0, t))
    return t * t * (3.0 - 2.0 * t)


# ----------------------------------------------------------------------------
# Imported material enhancement (keeps colours + textures from CabinetCraft)
# ----------------------------------------------------------------------------
WOOD_KEYS = ('roble', 'oak', 'nogal', 'walnut', 'madera', 'wood', 'timber', 'cerezo', 'pino',
             'haya', 'wengue', 'olmo', 'sonoma', 'parma', 'damasco', 'croma', 'habana')
GLOSS_KEYS = ('brillante', 'brillo', 'lacado', 'laca', 'gloss', 'piano', 'enamel')
STONE_KEYS = ('mesada', 'granito', 'stone', 'piedra', 'marmol', 'ceramic', 'ceramica', 'porcelanato')


def enhance_imported_materials():
    """Give CabinetCraft GLB materials a nicer Cycles finish without replacing their colour/texture."""
    for mat in list(bpy.data.materials):
        if not mat.use_nodes:
            continue
        nt = mat.node_tree
        bsdf = next((n for n in nt.nodes if n.type == 'BSDF_PRINCIPLED'), None)
        if bsdf is None:
            continue
        lname = mat.name.lower()
        base_in = bsdf.inputs.get('Base Color')
        rough_in = bsdf.inputs.get('Roughness')
        normal_in = bsdf.inputs.get('Normal')
        coat_in = bsdf.inputs.get('Coat Weight')
        coat_rough_in = bsdf.inputs.get('Coat Roughness')
        trans_in = bsdf.inputs.get('Transmission Weight')
        metallic_in = bsdf.inputs.get('Metallic')
        if base_in is None:
            continue
        has_texture = base_in.is_linked
        is_trans = trans_in is not None and trans_in.default_value > 0.01
        is_wood = any(k in lname for k in WOOD_KEYS)
        is_gloss = any(k in lname for k in GLOSS_KEYS)
        is_stone = any(k in lname for k in STONE_KEYS)
        original_rough = rough_in.default_value if rough_in is not None else 0.55
        rough_is_default = original_rough >= 0.98
        base_col = tuple(base_in.default_value) if not has_texture else (0.8, 0.8, 0.8)
        tc = nt.nodes.get('Texture Coordinate') or nt.nodes.new('ShaderNodeTexCoord')

        def link_bump(noise_scale, strength, distance, detail=2.0, mapping_scale=None):
            if normal_in is None or normal_in.is_linked:
                return
            vec = tc.outputs['Object']
            if mapping_scale is not None:
                mp = nt.nodes.new('ShaderNodeMapping')
                mp.inputs['Scale'].default_value = mapping_scale
                nt.links.new(vec, mp.inputs['Vector'])
                vec = mp.outputs['Vector']
            noise = nt.nodes.new('ShaderNodeTexNoise')
            noise.inputs['Scale'].default_value = noise_scale
            noise.inputs['Detail'].default_value = detail
            nt.links.new(vec, noise.inputs['Vector'])
            bump = nt.nodes.new('ShaderNodeBump')
            bump.inputs['Strength'].default_value = strength
            bump.inputs['Distance'].default_value = distance
            nt.links.new(noise.outputs['Fac'], bump.inputs['Height'])
            nt.links.new(bump.outputs['Normal'], normal_in)
            return noise

        if is_trans:
            # Glazing / mirror / transparent panes: keep imported structure.
            continue

        if is_wood and not has_texture:
            # Procedural wood grain tinted by the CabinetCraft material colour.
            mp = nt.nodes.new('ShaderNodeMapping')
            mp.inputs['Scale'].default_value = (1.0, 4.0, 1.0)
            nt.links.new(tc.outputs['Object'], mp.inputs['Vector'])
            nse = nt.nodes.new('ShaderNodeTexNoise')
            nse.inputs['Scale'].default_value = 3.0
            nse.inputs['Detail'].default_value = 4.0
            nse.inputs['Roughness'].default_value = 0.55
            nse.inputs['Distortion'].default_value = 0.4
            nt.links.new(mp.outputs['Vector'], nse.inputs['Vector'])
            wave = nt.nodes.new('ShaderNodeTexWave')
            wave.wave_type = 'BANDS'
            wave.bands_direction = 'X'
            wave.inputs['Scale'].default_value = 7.0
            wave.inputs['Distortion'].default_value = 6.0
            wave.inputs['Detail'].default_value = 4.0
            wave.inputs['Detail Scale'].default_value = 2.0
            nt.links.new(mp.outputs['Vector'], wave.inputs['Vector'])
            mix = nt.nodes.new('ShaderNodeMix')
            mix.data_type = 'FLOAT'
            mix.inputs['Factor'].default_value = 0.45
            nt.links.new(nse.outputs['Fac'], mix.inputs['A'])
            nt.links.new(wave.outputs['Fac'], mix.inputs['B'])
            ramp = nt.nodes.new('ShaderNodeValToRGB')
            cr = ramp.color_ramp
            dark = tuple(max(0.0, c * 0.55) for c in base_col[:3]) + (1.0,)
            mid = tuple(max(0.0, c * 0.82) for c in base_col[:3]) + (1.0,)
            light = tuple(min(1.0, c * 1.28 + 0.02) for c in base_col[:3]) + (1.0,)
            cr.elements[0].position = 0.22; cr.elements[0].color = dark
            cr.elements[1].position = 0.82; cr.elements[1].color = light
            cr.elements.new(0.55).color = mid
            nt.links.new(mix.outputs['Result'], ramp.inputs['Fac'])
            nt.links.new(ramp.outputs['Color'], base_in)
            if rough_in is not None:
                mr = nt.nodes.new('ShaderNodeMapRange')
                mr.inputs['From Min'].default_value = 0.25
                mr.inputs['From Max'].default_value = 0.8
                mr.inputs['To Min'].default_value = 0.38
                mr.inputs['To Max'].default_value = 0.52
                nt.links.new(nse.outputs['Fac'], mr.inputs['Value'])
                nt.links.new(mr.outputs['Result'], rough_in)
            if coat_in is not None:
                coat_in.default_value = 0.08
                if coat_rough_in is not None:
                    coat_rough_in.default_value = 0.28
            if normal_in is not None and not normal_in.is_linked:
                bump = nt.nodes.new('ShaderNodeBump')
                bump.inputs['Strength'].default_value = 0.10
                bump.inputs['Distance'].default_value = 0.0004
                nt.links.new(nse.outputs['Fac'], bump.inputs['Height'])
                nt.links.new(bump.outputs['Normal'], normal_in)
            continue

        if metallic_in is not None and metallic_in.default_value > 0.5:
            # Metal: keep the imported colour and metalness, just soften roughness defaults.
            if rough_is_default and rough_in is not None:
                rough_in.default_value = 0.28
            continue

        # Boards / painted finishes.
        if has_texture:
            # User assigned a texture in CabinetCraft: keep it and only avoid an unusably matte default.
            if rough_is_default and rough_in is not None:
                rough_in.default_value = 0.50
            if coat_in is not None and coat_in.default_value == 0.0:
                coat_in.default_value = 0.06
                if coat_rough_in is not None:
                    coat_rough_in.default_value = 0.30
            continue

        if is_gloss:
            target_rough, coat = 0.16, 0.30
        elif is_stone:
            target_rough, coat = 0.26, 0.06
        else:
            target_rough, coat = 0.42, 0.14
        if rough_is_default and rough_in is not None:
            rough_in.default_value = target_rough
        if coat_in is not None and coat_in.default_value == 0.0:
            coat_in.default_value = coat
            if coat_rough_in is not None:
                coat_rough_in.default_value = 0.24
        noise = link_bump(240.0, 0.04, 0.0002, detail=2.0)
        if noise is not None and rough_in is not None and rough_is_default:
            mr = nt.nodes.new('ShaderNodeMapRange')
            mr.inputs['From Min'].default_value = 0.3
            mr.inputs['From Max'].default_value = 0.7
            mr.inputs['To Min'].default_value = max(0.08, target_rough - 0.06)
            mr.inputs['To Max'].default_value = target_rough + 0.07
            nt.links.new(noise.outputs['Fac'], mr.inputs['Value'])
            nt.links.new(mr.outputs['Result'], rough_in)


# ----------------------------------------------------------------------------
# Blender scene construction
# ----------------------------------------------------------------------------
def add_mesh_obj(name, verts, faces, mat=None, uvs=None, smooth=False):
    me = bpy.data.meshes.new(name)
    me.from_pydata(verts, [], faces)
    me.update()
    if uvs is not None:
        uv_layer = me.uv_layers.new(name='UVMap')
        for poly in me.polygons:
            for li in poly.loop_indices:
                vi = me.loops[li].vertex_index
                uv_layer.data[li].uv = uvs[vi]
    ob = bpy.data.objects.new(name, me)
    bpy.context.collection.objects.link(ob)
    if mat is not None:
        me.materials.append(mat)
    if smooth:
        for p in me.polygons:
            p.use_smooth = True
    return ob


def add_box(name, lo, hi, mat, bevel=0.0):
    x0, y0, z0 = lo
    x1, y1, z1 = hi
    verts = [(x0, y0, z0), (x1, y0, z0), (x1, y1, z0), (x0, y1, z0),
             (x0, y0, z1), (x1, y0, z1), (x1, y1, z1), (x0, y1, z1)]
    faces = [(0, 1, 2, 3), (4, 7, 6, 5), (0, 4, 5, 1), (1, 5, 6, 2), (2, 6, 7, 3), (3, 7, 4, 0)]
    ob = add_mesh_obj(name, verts, faces, mat)
    if bevel > 0:
        mod = ob.modifiers.new('Bevel', 'BEVEL')
        mod.width = bevel
        mod.segments = 2
        mod.limit_method = 'ANGLE'
        mod.angle_limit = math.radians(40)
        mod.harden_normals = True
        wn = ob.modifiers.new('WeightedNormal', 'WEIGHTED_NORMAL')
        wn.keep_sharp = True
    return ob


def add_box_centered(name, size, mat, bevel=0.0):
    hx, hy, hz = size[0] * 0.5, size[1] * 0.5, size[2] * 0.5
    verts = [(-hx, -hy, -hz), (hx, -hy, -hz), (hx, hy, -hz), (-hx, hy, -hz),
             (-hx, -hy, hz), (hx, -hy, hz), (hx, hy, hz), (-hx, hy, hz)]
    faces = [(0, 1, 2, 3), (4, 7, 6, 5), (0, 4, 5, 1), (1, 5, 6, 2), (2, 6, 7, 3), (3, 7, 4, 0)]
    ob = add_mesh_obj(name, verts, faces, mat)
    if bevel > 0:
        mod = ob.modifiers.new('Bevel', 'BEVEL')
        mod.width = bevel
        mod.segments = 2
        mod.limit_method = 'ANGLE'
        mod.angle_limit = math.radians(40)
        mod.harden_normals = True
        wn = ob.modifiers.new('WeightedNormal', 'WEIGHTED_NORMAL')
        wn.keep_sharp = True
    return ob


def add_area(name, loc, target, power, size_x, size_y, color=(1, 1, 1)):
    ld = bpy.data.lights.new(name, 'AREA')
    ld.energy = power
    ld.shape = 'RECTANGLE'
    ld.size = size_x
    ld.size_y = size_y
    ld.color = color
    ob = bpy.data.objects.new(name, ld)
    bpy.context.collection.objects.link(ob)
    ob.location = loc
    look_at(ob, target)
    ob.visible_glossy = False
    ob.visible_camera = False
    return ob


def add_spot(name, loc, target, power, size_deg, blend, color=(1.0, 0.82, 0.65), soft=0.02, spec=0.7):
    ld = bpy.data.lights.new(name, 'SPOT')
    ld.energy = power
    ld.spot_size = math.radians(size_deg)
    ld.spot_blend = blend
    ld.color = color
    ld.shadow_soft_size = soft
    ld.specular_factor = spec
    ob = bpy.data.objects.new(name, ld)
    bpy.context.collection.objects.link(ob)
    ob.location = loc
    look_at(ob, target)
    return ob


def make_simple_mat(name, color, rough=0.5, metallic=0.0, coat=0.0, coat_rough=0.1, spec=0.5,
                    emission=None, emission_strength=0.0):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    b = mat.node_tree.nodes.get('Principled BSDF')
    set_principled(b, color=(*color, 1.0), rough=rough, metallic=metallic, coat=coat,
                   coat_rough=coat_rough, spec=spec)
    if emission is not None:
        ec = b.inputs.get('Emission Color') or b.inputs.get('Emission')
        if ec is not None:
            ec.default_value = (*emission, 1.0)
        es = b.inputs.get('Emission Strength')
        if es is not None:
            es.default_value = emission_strength
    return mat


def make_plaster_mat():
    mat = bpy.data.materials.new('Pared_Yeso_Claro')
    mat.use_nodes = True
    nt = mat.node_tree
    nodes, links = nt.nodes, nt.links
    b = nodes.get('Principled BSDF')
    set_principled(b, color=(*hexcol('#e9e4da'), 1.0), rough=0.88, spec=0.35)
    tc = nodes.new('ShaderNodeTexCoord')
    noise = nodes.new('ShaderNodeTexNoise')
    noise.inputs['Scale'].default_value = 9.0
    noise.inputs['Detail'].default_value = 5.0
    noise.inputs['Roughness'].default_value = 0.65
    links.new(tc.outputs['Object'], noise.inputs['Vector'])
    bump = nodes.new('ShaderNodeBump')
    bump.inputs['Strength'].default_value = 0.10
    bump.inputs['Distance'].default_value = 0.0010
    links.new(noise.outputs['Fac'], bump.inputs['Height'])
    links.new(bump.outputs['Normal'], b.inputs['Normal'])
    mr = nodes.new('ShaderNodeMapRange')
    mr.inputs['From Min'].default_value = 0.25
    mr.inputs['From Max'].default_value = 0.75
    mr.inputs['To Min'].default_value = 0.82
    mr.inputs['To Max'].default_value = 0.94
    links.new(noise.outputs['Fac'], mr.inputs['Value'])
    links.new(mr.outputs['Result'], b.inputs['Roughness'])
    return mat


def make_floor_mat(name, c_light, c_mid):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    nt = mat.node_tree
    nodes, links = nt.nodes, nt.links
    b = nodes.get('Principled BSDF')
    set_principled(b, color=(1, 1, 1, 1), rough=0.22, spec=0.5, coat=0.28, coat_rough=0.10)
    tc = nodes.new('ShaderNodeTexCoord')
    mp = nodes.new('ShaderNodeMapping')
    mp.inputs['Scale'].default_value = (1.2, 1.2, 1.2)
    links.new(tc.outputs['Object'], mp.inputs['Vector'])
    warp = nodes.new('ShaderNodeTexNoise')
    warp.inputs['Scale'].default_value = 2.2
    warp.inputs['Detail'].default_value = 5.0
    warp.inputs['Roughness'].default_value = 0.55
    warp.inputs['Distortion'].default_value = 0.4
    links.new(mp.outputs['Vector'], warp.inputs['Vector'])
    wave = nodes.new('ShaderNodeTexWave')
    wave.wave_type = 'BANDS'
    wave.bands_direction = 'DIAGONAL'
    wave.inputs['Scale'].default_value = 1.1
    wave.inputs['Distortion'].default_value = 3.5
    wave.inputs['Detail'].default_value = 3.0
    wave.inputs['Detail Scale'].default_value = 1.2
    links.new(mp.outputs['Vector'], wave.inputs['Vector'])
    mix = nodes.new('ShaderNodeMix')
    mix.data_type = 'FLOAT'
    mix.inputs['Factor'].default_value = 0.22
    links.new(warp.outputs['Fac'], mix.inputs['A'])
    links.new(wave.outputs['Fac'], mix.inputs['B'])
    ramp = nodes.new('ShaderNodeValToRGB')
    cr = ramp.color_ramp
    cr.elements[0].position = 0.18
    cr.elements[0].color = (*c_mid, 1.0)
    cr.elements[1].position = 0.88
    cr.elements[1].color = (*c_light, 1.0)
    cr.elements.new(0.65).color = (*c_light, 1.0)
    links.new(mix.outputs['Result'], ramp.inputs['Fac'])
    links.new(ramp.outputs['Color'], b.inputs['Base Color'])
    bump = nodes.new('ShaderNodeBump')
    bump.inputs['Strength'].default_value = 0.05
    bump.inputs['Distance'].default_value = 0.0004
    links.new(mix.outputs['Result'], bump.inputs['Height'])
    links.new(bump.outputs['Normal'], b.inputs['Normal'])
    return mat


def make_counter_mat():
    mat = bpy.data.materials.new('Mesada_Piedra_Oscura')
    mat.use_nodes = True
    nt = mat.node_tree
    nodes, links = nt.nodes, nt.links
    b = nodes.get('Principled BSDF')
    set_principled(b, color=(1, 1, 1, 1), rough=0.28, spec=0.5)
    tc = nodes.new('ShaderNodeTexCoord')
    mp = nodes.new('ShaderNodeMapping')
    mp.inputs['Scale'].default_value = (1.1, 2.2, 1.1)
    links.new(tc.outputs['Object'], mp.inputs['Vector'])
    n1 = nodes.new('ShaderNodeTexNoise')
    n1.inputs['Scale'].default_value = 2.2
    n1.inputs['Detail'].default_value = 8.0
    n1.inputs['Roughness'].default_value = 0.60
    n1.inputs['Distortion'].default_value = 0.6
    links.new(mp.outputs['Vector'], n1.inputs['Vector'])
    wave = nodes.new('ShaderNodeTexWave')
    wave.wave_type = 'BANDS'
    wave.bands_direction = 'DIAGONAL'
    wave.inputs['Scale'].default_value = 1.3
    wave.inputs['Distortion'].default_value = 7.0
    wave.inputs['Detail'].default_value = 4.0
    wave.inputs['Detail Scale'].default_value = 1.4
    links.new(mp.outputs['Vector'], wave.inputs['Vector'])
    mix = nodes.new('ShaderNodeMix')
    mix.data_type = 'FLOAT'
    mix.inputs['Factor'].default_value = 0.45
    links.new(n1.outputs['Fac'], mix.inputs['A'])
    links.new(wave.outputs['Fac'], mix.inputs['B'])
    ramp = nodes.new('ShaderNodeValToRGB')
    cr = ramp.color_ramp
    cr.elements[0].position = 0.18
    cr.elements[0].color = (0.025, 0.027, 0.031, 1.0)
    cr.elements[1].position = 0.88
    cr.elements[1].color = (0.13, 0.128, 0.122, 1.0)
    cr.elements.new(0.68).color = (0.065, 0.066, 0.068, 1.0)
    links.new(mix.outputs['Result'], ramp.inputs['Fac'])
    links.new(ramp.outputs['Color'], b.inputs['Base Color'])
    mr = nodes.new('ShaderNodeMapRange')
    mr.inputs['From Min'].default_value = 0.2
    mr.inputs['From Max'].default_value = 0.85
    mr.inputs['To Min'].default_value = 0.20
    mr.inputs['To Max'].default_value = 0.34
    links.new(n1.outputs['Fac'], mr.inputs['Value'])
    links.new(mr.outputs['Result'], b.inputs['Roughness'])
    bump = nodes.new('ShaderNodeBump')
    bump.inputs['Strength'].default_value = 0.04
    bump.inputs['Distance'].default_value = 0.0003
    links.new(n1.outputs['Fac'], bump.inputs['Height'])
    links.new(bump.outputs['Normal'], b.inputs['Normal'])
    return mat


def make_splash_mat():
    mat = bpy.data.materials.new('Salpicadero_Subway')
    mat.use_nodes = True
    nt = mat.node_tree
    nodes, links = nt.nodes, nt.links
    b = nodes.get('Principled BSDF')
    set_principled(b, color=(1, 1, 1, 1), rough=0.20, spec=0.5, coat=0.22, coat_rough=0.10)
    tc = nodes.new('ShaderNodeTexCoord')
    brick = nodes.new('ShaderNodeTexBrick')
    brick.offset = 0.5
    brick.offset_frequency = 2
    brick.squash = 1.0
    brick.squash_frequency = 2
    ins = brick.inputs
    if 'Color1' in ins: ins['Color1'].default_value = (*hexcol('#ece7dc'), 1.0)
    if 'Color2' in ins: ins['Color2'].default_value = (*hexcol('#e2dcd0'), 1.0)
    if 'Mortar' in ins: ins['Mortar'].default_value = (*hexcol('#8a857b'), 1.0)
    if 'Scale' in ins: ins['Scale'].default_value = 1.0
    if 'Mortar Size' in ins: ins['Mortar Size'].default_value = 0.0025
    if 'Mortar Smooth' in ins: ins['Mortar Smooth'].default_value = 0.1
    if 'Brick Width' in ins: ins['Brick Width'].default_value = 0.15
    if 'Row Height' in ins: ins['Row Height'].default_value = 0.075
    links.new(tc.outputs['UV'], brick.inputs['Vector'])
    links.new(brick.outputs['Color'], b.inputs['Base Color'])
    bump = nodes.new('ShaderNodeBump')
    bump.inputs['Strength'].default_value = 0.18
    bump.inputs['Distance'].default_value = 0.0012
    links.new(brick.outputs['Fac'], bump.inputs['Height'])
    links.new(bump.outputs['Normal'], b.inputs['Normal'])
    mr = nodes.new('ShaderNodeMapRange')
    mr.inputs['From Min'].default_value = 0.0
    mr.inputs['From Max'].default_value = 0.5
    mr.inputs['To Min'].default_value = 0.18
    mr.inputs['To Max'].default_value = 0.75
    links.new(brick.outputs['Fac'], mr.inputs['Value'])
    links.new(mr.outputs['Result'], b.inputs['Roughness'])
    return mat


def make_oak_mat():
    mat = bpy.data.materials.new('Roble_Tabla')
    mat.use_nodes = True
    nt = mat.node_tree
    nodes, links = nt.nodes, nt.links
    b = nodes.get('Principled BSDF')
    set_principled(b, color=(1, 1, 1, 1), rough=0.46, spec=0.45, coat=0.10, coat_rough=0.30)
    tc = nodes.new('ShaderNodeTexCoord')
    mp = nodes.new('ShaderNodeMapping')
    mp.inputs['Scale'].default_value = (1.0, 4.0, 1.0)
    links.new(tc.outputs['Object'], mp.inputs['Vector'])
    noise = nodes.new('ShaderNodeTexNoise')
    noise.inputs['Scale'].default_value = 3.0
    noise.inputs['Detail'].default_value = 4.0
    noise.inputs['Roughness'].default_value = 0.55
    noise.inputs['Distortion'].default_value = 0.4
    links.new(mp.outputs['Vector'], noise.inputs['Vector'])
    wave = nodes.new('ShaderNodeTexWave')
    wave.wave_type = 'BANDS'
    wave.bands_direction = 'X'
    wave.inputs['Scale'].default_value = 7.0
    wave.inputs['Distortion'].default_value = 6.0
    wave.inputs['Detail'].default_value = 4.0
    wave.inputs['Detail Scale'].default_value = 2.0
    links.new(mp.outputs['Vector'], wave.inputs['Vector'])
    mix = nodes.new('ShaderNodeMix')
    mix.data_type = 'FLOAT'
    mix.inputs['Factor'].default_value = 0.45
    links.new(noise.outputs['Fac'], mix.inputs['A'])
    links.new(wave.outputs['Fac'], mix.inputs['B'])
    ramp = nodes.new('ShaderNodeValToRGB')
    cr = ramp.color_ramp
    cr.elements[0].position = 0.25
    cr.elements[0].color = (*hexcol('#6e4c2f'), 1.0)
    cr.elements[1].position = 0.80
    cr.elements[1].color = (*hexcol('#b98a5a'), 1.0)
    cr.elements.new(0.55).color = (*hexcol('#94683f'), 1.0)
    links.new(mix.outputs['Result'], ramp.inputs['Fac'])
    links.new(ramp.outputs['Color'], b.inputs['Base Color'])
    bump = nodes.new('ShaderNodeBump')
    bump.inputs['Strength'].default_value = 0.10
    bump.inputs['Distance'].default_value = 0.0004
    links.new(noise.outputs['Fac'], bump.inputs['Height'])
    links.new(bump.outputs['Normal'], b.inputs['Normal'])
    return mat


def make_celadon_mat():
    mat = bpy.data.materials.new('Ceramica_Celadon')
    mat.use_nodes = True
    nt = mat.node_tree
    nodes, links = nt.nodes, nt.links
    b = nodes.get('Principled BSDF')
    set_principled(b, color=(*hexcol('#88a391'), 1.0), rough=0.28, spec=0.5, coat=0.35, coat_rough=0.12)
    noise = nodes.new('ShaderNodeTexNoise')
    noise.inputs['Scale'].default_value = 18.0
    noise.inputs['Detail'].default_value = 3.0
    tex = nodes.new('ShaderNodeTexCoord')
    links.new(tex.outputs['Object'], noise.inputs['Vector'])
    bump = nodes.new('ShaderNodeBump')
    bump.inputs['Strength'].default_value = 0.08
    bump.inputs['Distance'].default_value = 0.0008
    links.new(noise.outputs['Fac'], bump.inputs['Height'])
    links.new(bump.outputs['Normal'], b.inputs['Normal'])
    return mat


def make_lemon_mat():
    mat = bpy.data.materials.new('Limon')
    mat.use_nodes = True
    nt = mat.node_tree
    nodes, links = nt.nodes, nt.links
    b = nodes.get('Principled BSDF')
    set_principled(b, color=(*hexcol('#f0c02a'), 1.0), rough=0.38, spec=0.5, coat=0.08, coat_rough=0.30)
    tc = nodes.new('ShaderNodeTexCoord')
    noise = nodes.new('ShaderNodeTexNoise')
    noise.inputs['Scale'].default_value = 85.0
    noise.inputs['Detail'].default_value = 3.0
    links.new(tc.outputs['Object'], noise.inputs['Vector'])
    bump = nodes.new('ShaderNodeBump')
    bump.inputs['Strength'].default_value = 0.12
    bump.inputs['Distance'].default_value = 0.0005
    links.new(noise.outputs['Fac'], bump.inputs['Height'])
    links.new(bump.outputs['Normal'], b.inputs['Normal'])
    return mat


def add_bowl_and_lemons(bowl_x, bowl_y, bowl_z, m_celadon, m_lemon):
    profile = [(0.0, 0.008), (0.055, 0.008), (0.072, 0.0), (0.088, 0.0), (0.094, 0.012),
               (0.122, 0.028), (0.150, 0.052), (0.163, 0.070), (0.160, 0.078),
               (0.153, 0.078), (0.150, 0.070), (0.138, 0.055), (0.110, 0.036), (0.085, 0.026), (0.0, 0.024)]
    segs = 64
    bverts = []
    bfaces = []
    for (r, h) in profile:
        for s in range(segs):
            a = 2 * math.pi * s / segs
            bverts.append((bowl_x + max(r, 0.0005) * math.cos(a), bowl_y + max(r, 0.0005) * math.sin(a), bowl_z + h))
    for pi in range(len(profile) - 1):
        for s in range(segs):
            a0 = pi * segs + s
            a1 = pi * segs + (s + 1) % segs
            b0 = (pi + 1) * segs + s
            b1 = (pi + 1) * segs + (s + 1) % segs
            bfaces.append((a0, a1, b1, b0))
    bowl = add_mesh_obj('Bowl_Celadon', bverts, bfaces, m_celadon, smooth=True)
    bm = bmesh.new()
    bm.from_mesh(bowl.data)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    bm.to_mesh(bowl.data)
    bm.free()
    lemons = [
        (bowl_x - 0.055, bowl_y - 0.025, bowl_z + 0.058, 0.038, 0.030, 0.030, 0.5),
        (bowl_x + 0.050, bowl_y + 0.018, bowl_z + 0.060, 0.036, 0.029, 0.029, 1.2),
        (bowl_x + 0.004, bowl_y - 0.012, bowl_z + 0.084, 0.034, 0.028, 0.029, 2.4),
    ]
    for k, (lx, ly, lz, sx, sy, sz, rot) in enumerate(lemons):
        bm = bmesh.new()
        bmesh.ops.create_uvsphere(bm, u_segments=32, v_segments=20, radius=1.0)
        me = bpy.data.meshes.new(f'Limon_{k}')
        bm.to_mesh(me)
        bm.free()
        for p in me.polygons:
            p.use_smooth = True
        ob = bpy.data.objects.new(f'Limon_{k}', me)
        bpy.context.collection.objects.link(ob)
        ob.location = (lx, ly, lz)
        ob.scale = (sx, sy, sz)
        ob.rotation_euler = (0.3, 0.0, rot)
        me.materials.append(m_lemon)


def add_fixture(name, x, y, z_ceil, m_ring, m_glow):
    bpy.ops.mesh.primitive_cylinder_add(vertices=48, radius=0.058, depth=0.022, location=(x, y, z_ceil - 0.011))
    ring = bpy.context.object
    ring.name = name + '_aro'
    ring.data.materials.append(m_ring)
    mod = ring.modifiers.new('Bevel', 'BEVEL')
    mod.width = 0.003
    mod.segments = 2
    bpy.ops.mesh.primitive_cylinder_add(vertices=32, radius=0.034, depth=0.006, location=(x, y, z_ceil - 0.025))
    glow = bpy.context.object
    glow.name = name + '_luz'
    glow.data.materials.append(m_glow)


# ----------------------------------------------------------------------------
# Scene build
# ----------------------------------------------------------------------------
def build_scene(req):
    bounds = {'min_x': 0.0, 'max_x': 1.0, 'min_y': 0.0, 'max_y': 0.0, 'min_z': 0.0, 'max_z': 1.0}
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.context.preferences.addons['cycles'].preferences.compute_device_type = 'OPTIX'
    # Import GLB
    if not os.path.isfile(req['scene']):
        raise RuntimeError('scene not found: ' + req['scene'])
    bpy.ops.import_scene.gltf(filepath=req['scene'])
    meshes = [o for o in bpy.context.scene.objects if o.type == 'MESH']
    if not meshes:
        raise RuntimeError('scene has no meshes')
    mn = Vector((1e9, 1e9, 1e9))
    mx = Vector((-1e9, -1e9, -1e9))
    for o in meshes:
        for c in o.bound_box:
            w = o.matrix_world @ Vector(c)
            for k in range(3):
                mn[k] = min(mn[k], w[k])
                mx[k] = max(mx[k], w[k])
    bounds['min_x'], bounds['max_x'] = mn.x, mx.x
    bounds['min_y'], bounds['max_y'] = mn.y, mx.y
    bounds['min_z'], bounds['max_z'] = mn.z, mx.z
    min_x, max_x = mn.x, mx.x
    min_y, max_y = mn.y, mx.y
    width = max_x - min_x
    depth = max_y - min_y
    min_z, max_z = mn.z, mx.z
    height = max_z - min_z
    floor_z = 0.0

    has_room = False
    for o in bpy.context.scene.objects:
        cur = o
        while cur is not None:
            if cur.name.strip().lower().startswith('room'):
                has_room = True
                break
            cur = cur.parent
        if has_room:
            break
    staging = req.get('staging', 'auto')
    if staging == 'auto':
        if has_room:
            staging = 'none'
        elif height <= 1.15 and width >= 0.75 and depth <= 1.05:
            staging = 'kitchen'
        else:
            staging = 'room'
    kitchen = staging == 'kitchen'

    # Materials + bevels on the imported meshes.
    enhance_imported_materials()
    for o in meshes:
        me = o.data
        bm = bmesh.new()
        bm.from_mesh(me)
        bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-5)
        bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
        bm.to_mesh(me)
        bm.free()
        me.update()
        if len(me.polygons) > 40000:
            continue
        for p in me.polygons:
            p.use_smooth = False
        md = o.modifiers.new('Bevel', 'BEVEL')
        md.width = 0.0008
        md.segments = 2
        md.limit_method = 'ANGLE'
        md.angle_limit = math.radians(35)
        md.harden_normals = True
        wn = o.modifiers.new('WeightedNormal', 'WEIGHTED_NORMAL')
        wn.keep_sharp = True

    world_h = max(2.18, mx.z + 0.55)
    wall_face_y = max_y + 0.02
    if kitchen:
        front_y = min_y - 3.10
        x0 = min_x - 0.35
        x1 = max_x + 0.65
    else:
        front_y = min_y - max(3.10, 1.8 * width)
        x0 = min_x - max(0.35, 0.20 * width)
        x1 = max_x + max(0.65, 0.55 * width)

    # Staging room / floor / props.
    if staging in ('room', 'kitchen'):
        m_wall = make_plaster_mat()
        m_grout = make_simple_mat('Junta', hexcol('#4a443d'), rough=0.9)
        m_trim = make_simple_mat('Zocalo_Blanco', hexcol('#ecebe6'), rough=0.34, coat=0.15, coat_rough=0.20)
        m_floor_a = make_floor_mat('Porcelanato_A', hexcol('#d2c6b4'), hexcol('#b9aa94'))
        m_floor_b = make_floor_mat('Porcelanato_B', hexcol('#d6cbb9'), hexcol('#bcae98'))
        m_floor_c = make_floor_mat('Porcelanato_C', hexcol('#cec1ad'), hexcol('#b3a48d'))
        wall_t = 0.08
        add_box('Pared_fondo', (x0 - wall_t, wall_face_y, floor_z), (x1 + wall_t, wall_face_y + wall_t, world_h + wall_t), m_wall)
        add_box('Pared_izq', (x0 - wall_t, front_y, floor_z), (x0, wall_face_y + wall_t, world_h + wall_t), m_wall)
        add_box('Pared_der', (x1, front_y, floor_z), (x1 + wall_t, wall_face_y + wall_t, world_h + wall_t), m_wall)
        add_box('Techo', (x0 - wall_t, front_y, world_h), (x1 + wall_t, wall_face_y + wall_t, world_h + wall_t), m_wall)
        add_box('Piso_Junta', (x0 - 0.6, front_y - 0.6, floor_z - 0.02), (x1 + 0.6, wall_face_y, floor_z - 0.002), m_grout)
        tiles_mats = [m_floor_a, m_floor_b, m_floor_c]
        pitch = 0.60
        tile = 0.596
        ix = 0
        x = x0 - pitch
        while x < x1 + pitch:
            iy = 0
            y = wall_face_y + 0.05
            while y > front_y - pitch:
                cx_t = x + 0.30
                cy_t = y - 0.30
                mat = tiles_mats[((ix + 20) * 2 + (iy + 20) * 3 + (ix + 20) * (iy + 20)) % 3]
                ob = add_box_centered(f'Baldosa_{ix}_{iy}', (tile, tile, 0.012), mat, bevel=0.0012)
                ob.location = (cx_t, cy_t, floor_z - 0.006)
                ob.rotation_euler[2] = math.radians((((ix + 20) * 2 + (iy + 20) * 3) % 4) * 90)
                y -= pitch
                iy += 1
            x += pitch
            ix += 1
        bh = 0.085
        bt = 0.016
        add_box('Zocalo_fondo', (x0, wall_face_y - bt, floor_z), (x1, wall_face_y, floor_z + bh), m_trim, bevel=0.0015)
        add_box('Zocalo_izq', (x0, front_y, floor_z), (x0 + bt, wall_face_y, floor_z + bh), m_trim, bevel=0.0015)
        add_box('Zocalo_der', (x1 - bt, front_y, floor_z), (x1, wall_face_y, floor_z + bh), m_trim, bevel=0.0015)
        if kitchen:
            m_counter = make_counter_mat()
            m_splash = make_splash_mat()
            top_z = mx.z
            counter_z1 = top_z + 0.034
            counter_y0 = min_y - 0.045
            counter_y1 = wall_face_y - 0.006
            add_box('Mesada', (min_x - 0.03, counter_y0, top_z), (max_x + 0.03, counter_y1, counter_z1), m_counter, bevel=0.003)
            sp_y0 = wall_face_y - 0.008
            sp_x0 = min_x - 0.03
            sp_x1 = max_x + 0.03
            sp_z0 = counter_z1
            sp_z1 = counter_z1 + 0.45
            verts = [(sp_x0, sp_y0, sp_z0), (sp_x1, sp_y0, sp_z0), (sp_x1, sp_y0, sp_z1), (sp_x0, sp_y0, sp_z1)]
            sp = add_mesh_obj('Salpicadero', verts, [(0, 1, 2, 3)], m_splash)
            me = sp.data
            uv_layer = me.uv_layers.new(name='UVMap')
            for poly in me.polygons:
                for li in poly.loop_indices:
                    p = verts[me.loops[li].vertex_index]
                    uv_layer.data[li].uv = (p[0] - sp_x0, p[2] - sp_z0)
            if width >= 1.25:
                m_wood = make_oak_mat()
                m_celadon = make_celadon_mat()
                m_lemon = make_lemon_mat()
                board_x = min_x + width * 0.73
                board_y = min_y + depth * 0.55
                add_box('Tabla_Roble', (board_x - 0.18, board_y - 0.12, counter_z1),
                        (board_x + 0.18, board_y + 0.12, counter_z1 + 0.022), m_wood, bevel=0.005)
                bowl_x = min_x + width * 0.24
                bowl_y = min_y + depth * 0.54
                add_bowl_and_lemons(bowl_x, bowl_y, counter_z1, m_celadon, m_lemon)

    # Ceiling fixtures and lights.
    z_ceil = world_h
    scale = max(0.8, min(2.5, (max(1.0, x1 - x0) * max(1.0, world_h - floor_z)) / (3.2 * 2.18)))
    m_ring = make_simple_mat('Foco_Negro', (0.035, 0.035, 0.034), rough=0.30, metallic=0.9)
    m_glow = make_simple_mat('Foco_Luz', (1.0, 0.75, 0.45), rough=0.4,
                             emission=(1.0, 0.66, 0.36), emission_strength=12.0)
    spot_y_main = min_y - min(0.90, 0.35 + depth * 0.3)
    wash_y = wall_face_y - 0.52
    for i in range(4):
        sx = min_x + width * (i + 0.5) / 4.0
        add_fixture(f'Foco_{i}', sx, spot_y_main, z_ceil, m_ring, m_glow)
        add_spot(f'Spot_{i}', (sx, spot_y_main, z_ceil - 0.035),
                 (sx, min_y - 0.03, floor_z + max(0.35, (mx.z - floor_z) * 0.68)),
                 11.0 * scale, 58.0, 0.7, spec=0.7)
    for j in range(2):
        sx = min_x + width * (j + 0.5) / 2.0 + (-0.12 if j == 0 else 0.12)
        add_fixture(f'Foco_Pared_{j}', sx, wash_y, z_ceil, m_ring, m_glow)
        add_spot(f'Spot_Pared_{j}', (sx, wash_y, z_ceil - 0.035),
                 (sx, wall_face_y, floor_z + min(world_h * 0.58, mx.z + 0.50)),
                 22.0 * scale, 52.0, 0.75, spec=0.6)

    cx = (min_x + max_x) * 0.5
    if staging in ('room', 'kitchen'):
        add_area('Luz_Ventana', (x0 + 0.35, min_y - 1.9, floor_z + 1.55),
                 (cx, min_y + depth * 0.45, floor_z + 0.85),
                 48.0 * scale, 1.6, 1.5, (1.0, 0.965, 0.92))
        add_area('Luz_Relleno', (x1 - 0.15, min_y - 0.6, floor_z + 1.45),
                 (cx, min_y + depth * 0.4, floor_z + 0.8),
                 5.0 * scale, 1.4, 1.3, (0.90, 0.94, 1.0))
        add_area('Luz_Techo', (cx, min_y + depth * 0.45, z_ceil - 0.06),
                 (cx, min_y + depth * 0.45, floor_z),
                 6.0 * scale, 1.4, 1.1, (1.0, 0.97, 0.92))
    else:
        add_area('Luz_Ventana', (min_x + width * 0.15, min_y - max(1.8, width), min_z + 1.5),
                 (cx, (min_y + max_y) * 0.5, (min_z + max_z) * 0.5),
                 42.0, 1.5, 1.5, (1.0, 0.965, 0.92))

    world = bpy.data.worlds.new('World')
    bpy.context.scene.world = world
    world.use_nodes = True
    bg = world.node_tree.nodes.get('Background')
    bg.inputs['Color'].default_value = (0.05, 0.055, 0.065, 1.0)
    bg.inputs['Strength'].default_value = 0.35

    # Camera
    aspect = max(0.1, req['width'] / req['height'])
    view = req['view']
    vfov = 50.0 if view == 'three_quarter' else (40.0 if view == 'front' else 36.0)
    cam_data = bpy.data.cameras.new('Camara')
    cam_data.sensor_fit = 'VERTICAL'
    cam_data.sensor_height = 24.0
    cam_data.lens = 12.0 / math.tan(math.radians(vfov * 0.5))
    cam_data.clip_start = 0.03
    cam_data.clip_end = 100.0
    cam = bpy.data.objects.new('Camara', cam_data)
    bpy.context.scene.collection.objects.link(cam)
    bpy.context.scene.camera = cam
    base_kitchen_camera = kitchen or (
        staging == 'auto' and view == 'three_quarter' and height <= 1.15 and width >= 0.75
    )
    if base_kitchen_camera:
        target = Vector((cx + 0.05, min_y + depth * 0.45, floor_z + max(0.55, mx.z * 0.75 + 0.48)))
        if view == 'three_quarter':
            dist_h = max(2.6, width * 1.30)
            eye = Vector((target.x + 0.454 * dist_h, target.y - 0.891 * dist_h, target.z + 0.11 * dist_h))
        elif view == 'front':
            dist_h = max(2.5, (width * 0.5 + 0.45) / (math.tan(math.radians(vfov * 0.5)) * aspect))
            target = Vector((cx, min_y + depth * 0.35, floor_z + max(0.4, (mx.z - floor_z) * 0.72)))
            eye = Vector((cx, target.y - dist_h, target.z + 0.15 * dist_h))
        else:
            target = Vector((min_x + width * 0.72, min_y + depth * 0.25, floor_z + max(0.35, (mx.z - floor_z) * 0.55)))
            dist_h = max(1.5, width * 0.62)
            eye = Vector((target.x + 0.37 * dist_h, target.y - 0.92 * dist_h, target.z + 0.11 * dist_h))
    else:
        center = Vector(((min_x + max_x) * 0.5, (min_y + max_y) * 0.5, (min_z + max_z) * 0.5))
        radius = max(0.5, 0.5 * math.sqrt(width * width + depth * depth + height * height))
        vfov_tan = math.tan(math.radians(vfov * 0.5))
        hfov_tan = vfov_tan * aspect
        half_fov = min(vfov_tan, hfov_tan)
        if view == 'front':
            target = Vector((center.x, min_y, center.z))
            dist = radius / max(0.1, half_fov) * 1.05
            eye = Vector((center.x, target.y - dist, center.z))
        elif view == 'detail':
            target = Vector((min_x + width * 0.72, min_y, min_z + height * 0.58))
            dist = radius * 0.75 / max(0.1, half_fov)
            eye = target + Vector((0.37, -0.92, 0.11)).normalized() * dist
        else:
            target = center
            dist = radius / max(0.1, half_fov) * 1.10
            eye = target + Vector((0.48, -0.86, 0.16)).normalized() * dist
    cam.location = eye
    look_at(cam, target)
    return {
        'cam': cam, 'eye': eye.copy(), 'target': target.copy(), 'aspect': aspect,
        'kitchen_or_base': base_kitchen_camera,
        'staging': staging, 'world_h': z_ceil, 'floor_z': floor_z,
        'min_x': min_x, 'max_x': max_x, 'min_y': min_y, 'max_y': max_y,
    }


def setup_cycles(scene, samples):
    try:
        prefs = bpy.context.preferences.addons['cycles'].preferences
        prefs.compute_device_type = 'OPTIX'
        prefs.get_devices()
        use_optix = False
        for d in prefs.devices:
            d.use = (d.type == 'OPTIX')
            if d.type == 'OPTIX':
                use_optix = True
        if use_optix:
            scene.cycles.device = 'GPU'
        else:
            try:
                prefs.compute_device_type = 'CUDA'
                prefs.get_devices()
                use_cuda = False
                for d in prefs.devices:
                    d.use = (d.type == 'CUDA')
                    if d.type == 'CUDA':
                        use_cuda = True
                scene.cycles.device = 'GPU' if use_cuda else 'CPU'
            except Exception:
                scene.cycles.device = 'CPU'
    except Exception:
        scene.cycles.device = 'CPU'
    scene.render.engine = 'CYCLES'
    scene.cycles.samples = samples
    scene.cycles.use_adaptive_sampling = True
    scene.cycles.adaptive_threshold = 0.015 if samples >= 64 else 0.035
    scene.cycles.use_denoising = True
    try:
        scene.cycles.denoiser = 'OPTIX' if scene.cycles.device == 'GPU' else 'OPENIMAGEDENOISE'
    except Exception:
        try:
            scene.cycles.denoiser = 'OPENIMAGEDENOISE'
        except Exception:
            pass
    scene.cycles.max_bounces = 7
    scene.cycles.diffuse_bounces = 4
    scene.cycles.glossy_bounces = 4
    scene.cycles.transmission_bounces = 3
    scene.cycles.transparent_max_bounces = 6
    scene.cycles.caustics_reflective = False
    scene.cycles.caustics_refractive = False
    scene.cycles.sample_clamp_indirect = 4.0
    scene.render.film_transparent = False
    try:
        scene.view_settings.view_transform = 'AgX'
        scene.view_settings.look = 'AgX - Medium High Contrast'
    except Exception:
        pass
    scene.view_settings.exposure = 0.0
    scene.view_settings.gamma = 1.0


def render_still(scene, out, width, height):
    scene.render.resolution_x = width
    scene.render.resolution_y = height
    scene.render.resolution_percentage = 100
    if hasattr(scene.render.image_settings, 'media_type'):
        scene.render.image_settings.media_type = 'IMAGE'
    scene.render.image_settings.file_format = 'PNG'
    scene.render.image_settings.color_mode = 'RGB'
    scene.render.image_settings.compression = 15
    scene.render.filepath = out
    bpy.ops.render.render(write_still=True)


def render_video(scene, req, cam_info):
    out = req['out']
    width, height = req['width'], req['height']
    duration = max(0.1, req['duration'])
    fps = max(1, req['fps'])
    frames = max(1, int(round(duration * fps)))
    scene.render.resolution_x = width
    scene.render.resolution_y = height
    scene.render.resolution_percentage = 100
    scene.render.fps = fps
    scene.render.fps_base = 1.0
    scene.frame_start = 1
    scene.frame_end = frames
    cam = cam_info['cam']
    eye0 = cam_info['eye']
    target = cam_info['target']
    staged = cam_info['staging'] in ('room', 'kitchen')
    move = req.get('move', 'orbit')
    # Base azimuth/radius of the hero three-quarter camera around the target.
    dx = eye0.x - target.x
    dy = eye0.y - target.y
    radius = math.hypot(dx, dy)
    base_az = math.atan2(dx, -dy)  # 0 = straight in front (-Y)
    dz0 = eye0.z - target.z
    amp = math.radians(27.0) if staged else math.radians(180.0)
    for frame in range(1, frames + 1):
        t = (frame - 1) / max(1, frames - 1)
        s = smoothstep(t)
        if move == 'static':
            az = base_az
            lift = 0.0
        elif move == 'crane':
            az = base_az + (s * 2.0 - 1.0) * amp * 0.55
            lift = math.sin(math.pi * t) * 0.24
        else:  # orbit / turntable
            az = base_az + (s * 2.0 - 1.0) * amp
            lift = 0.0
        cam.location = (target.x + radius * math.sin(az), target.y - radius * math.cos(az), target.z + dz0 + lift)
        look_at(cam, target)
        cam.keyframe_insert(data_path='location', frame=frame)
        cam.keyframe_insert(data_path='rotation_euler', frame=frame)
    # Optional poster frame (first frame) for the internal viewer.
    if req.get('poster'):
        scene.frame_set(1)
        render_still(scene, req['poster'], width, height)
        scene.frame_set(1)
    # Movie render through Blender's FFmpeg writer.
    if hasattr(scene.render.image_settings, 'media_type'):
        scene.render.image_settings.media_type = 'VIDEO'
    scene.render.image_settings.file_format = 'FFMPEG'
    scene.render.ffmpeg.format = 'MPEG4'
    scene.render.ffmpeg.codec = 'H264'
    try:
        scene.render.ffmpeg.constant_rate_factor = 'HIGH'
        scene.render.ffmpeg.ffmpeg_preset = 'GOOD'
    except Exception:
        pass
    base, ext = os.path.splitext(out)
    if ext.lower() != '.mp4':
        out = base + '.mp4'
    scene.render.filepath = out
    bpy.ops.render.render(animation=True)
    return frames


def main():
    started = time.time()
    req = parse_args(sys.argv)
    if not req['scene']:
        raise RuntimeError('--scene is required')
    if not req['out']:
        raise RuntimeError('--out is required')
    info = build_scene(req)
    scene = bpy.context.scene
    setup_cycles(scene, req['samples'])
    frames = 1
    if req['mode'] == 'video':
        frames = render_video(scene, req, info)
    else:
        render_still(scene, req['out'], req['width'], req['height'])
    elapsed_ms = int(round((time.time() - started) * 1000.0))
    summary = {
        'renderer': 'blender-cycles',
        'width': req['width'],
        'height': req['height'],
        'duration_ms': elapsed_ms,
        'view': req['view'],
        'staging': info['staging'],
        'samples': req['samples'],
    }
    if req['mode'] == 'video':
        summary['duration'] = req['duration']
        summary['fps'] = req['fps']
        summary['move'] = req['move']
        summary['frames'] = frames
    print(json.dumps(summary), flush=True)


if __name__ == '__main__':
    try:
        main()
    except Exception:
        traceback.print_exc()
        sys.exit(1)