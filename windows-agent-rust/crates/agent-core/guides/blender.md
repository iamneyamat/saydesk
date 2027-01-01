---
name: blender
description: 3D in Blender by Python in the background: models, materials, light, camera, animation, render
words: blender, 3d, 3d model, ব্লেন্ডার, থ্রিডি
---
If Blender is in the list of programs you can work inside, its tools change the OPEN window; for everything new use this way, it is faster and is checked:
Write temp/scene.py and start it in the same run script: Blender-Run temp/scene.py (an existing project: Blender-Run temp/change.py -Blend 'C:\full\a.blend'). It works unseen, needs no path, and brings ready parts. Keep the script short: say what stands where, and make only by hand what the kit has not. Example, a whole scene:
from saydesk_kit import *
start('#1a2238', .25)              # sky colour, strength
room(); table((1.2, .7, .74)); z = .74   # the table top: things on it stand at z
mug((.05, -.12, z), '#b01818'); book((-.27, -.02, z), '#27496d', turn=8); lamp((.36, .12, z))
T = (.03, 0, z + .13)              # the middle of what matters
light('key', T); light('rim', T); light('window', T)
camera((-.05, -1.25, z + .42), T, 50, blur=5.6)
render('temp/test.png', quick=True)
Metres, Z up, at = middle of the bottom. The kit:
- mat(kind, '#hex', rough, glow): plain, ceramic, metal, glass, wood, fabric, paper, liquid, glow.
- box(name,(w,d,h),at,mat,bevel,turn); lathe(name,[(radius,height),...],at,mat) for round things (bottle, vase, bowl, wheel; hollow: outside up, inside down); tube(name,[(x,y,z),...],radius,mat) for handles, cables, legs; text(name,'WORDS',size,at,mat); group(name,[parts],at,turn) makes one thing of its parts: build them around (0,0,0).
- mug, book, lamp, table, room; light(kind,target,side,power,color,far): key, fill, rim, window; far = about the size of the scene in metres; camera(at,target,mm,blur).
- render(file,(w,h),samples,quick,save='C:\\full\\a.blend') saves the project, renders and says CHECK (what floats, sinks in, is cut off) and the brightness; check() alone.
Everything of bpy works beside it. First render quick, LOOK, repair all at once, then the real one with save=. A quick one takes 5 to 10 s, 960x640 about 30 s on an ordinary PC.
- Use real sizes (a mug is 0.1 m high) and let things STAND on each other: the lowest z of one = the top of the other. Hollow things are hollow: a mug is a lathe (Screw modifier on a profile) or a cylinder with a Boolean, and has coffee inside. Add Bevel (0.002 m) and Subdivision, shade smooth; sharp edges look false.
- Mood: evening = dark blue sky .2, warm key, lamp on; day = sky #bcd4ee 1.0, window light; product = light plain wall, key large and soft, fill, rim.
- Camera: what matters fills 60% of the picture; 50 to 85 mm; a little from above.
- Animation: obj.keyframe_insert("location",frame=1). Render frames as PNG (scene.render.filepath="//frames/f_", bpy.ops.render.render(animation=True)), then ffmpeg. Short ones: 24 fps, 3 to 5 s; time one frame first and tell the user how long it takes.
- Save: bpy.ops.wm.save_as_mainfile(filepath=...); other programs: bpy.ops.export_scene.gltf(filepath="x.glb"). Free textures: {"action":"find","what":"wood","kind":"photo"}.
LOOK at the render and check: is everything there that was asked for? does anything float or go through another thing? too bright or flat? the right way up? For shapes, render a second view from the side. At most 3 rounds. Then open the picture for the user.
