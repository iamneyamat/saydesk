---
name: effectcraft
description: motion graphics in EffectCraft: titles, shapes, effects, keyframes, render, all through its own tools
words: effectcraft, effect craft, ইফেক্ট ক্রাফট, ইফেক্টক্রাফট, motion graphics, মোশন গ্রাফিক্স
---
EffectCraft is a free program like After Effects. Everything goes through its tools; the window stays closed, nothing is clicked. Times are seconds, the position of a thing is its middle [x,y] in pixels, layers are called by their name.
Plan the whole film first (what is seen from when to when), then build it with ONE or two command_batch calls:
{"action":"app","app":"EffectCraft","tool":"command_batch","args":{"steps":[
{"id":"comp.new","params":{"name":"Intro","width":1920,"height":1080,"frameRate":30,"duration":6,"background":"#0b1b3a"}},
{"id":"layer.newSolid","params":{"name":"bg","color":"#0b1b3a"}},
{"id":"layer.newShape","params":{"kind":"rounded","name":"line","size":[700,10],"fill":"#ff7a18","position":[960,690]}},
{"id":"layer.newText","params":{"text":"TITLE","name":"title","size":190,"fill":"#ffffff","font":"Segoe UI","style":"Bold","justify":"center","position":[960,600]}},
{"id":"layer.applyTextPreset","params":{"layer":"title","preset":"fadeUpCharacters"}}]}}
- New layers lie on top: make the ground first. kind: rect, rounded, ellipse, star, polygon. Text presets: typewriter, fadeUpCharacters, bounceInWords, trackingIn, scramble, blurIn, dropInLines. The y of a text is its base line. Bangla: font "Nirmala UI", only whole-layer motion (no preset by characters).
- Motion: add_keyframe {"layer":"line","path":"transform/scale","keys":[{"time":0.6,"value":[0,100]},{"time":1.2,"value":[100,100]}]}; paths: transform/position, transform/scale, transform/rotation, transform/opacity, transform/anchor. After the last key always command_batch: keys.selectAll {"layers":["line","title"]}, then keys.easyEase {}: without it motion looks cheap.
- WHAT MAKES IT GOOD. Without all of these it is not finished:
  1. Every part comes in by its own motion, 0.1 to 0.3 s after the one before: the picture slides or grows in, the title by its preset, the small line under it fades up. Nothing stands there from the first frame except the ground.
  2. Nothing ever stands quite still: the picture drifts (position 15 to 30 px over the whole time), small things float (wiggle(0.5,12) as set_property "expression" on transform/position), the ground has a slow moving light.
  3. The ground has depth and soft light, done like this (tried, looks good): add_effect {"layer":"bg","effect":"Gradient Ramp","values":{"startColor":"#6b2f16","endColor":"#1d0c06"}}; two ellipses "light1" [1100,900] and "light2" [800,700] in lighter colours of the design right above the ground, each with add_effect "Gaussian Blur" {"blurriness":300} and transform/opacity 45 and 30, and a position key at 0 and at the end 200 px apart. An ellipse behind everything without that blur has a hard edge and looks like a mistake.
  4. Air: at least 50 px between picture and title, 30 px between title and small line; all centred on the same line; nothing overlaps by accident. A title never lies across the edge of a circle or panel: fully inside it or fully outside. A picture of 400 px height centred on y=330 ends at y=530; a title of size 190 with base line y=720 begins at about y=585.
  5. An ending: in the last 0.6 s everything fades or moves out (opacity keys 100 to 0).
- Effects: add_effect {"layer":"bg","effect":"Gradient Ramp","values":{"startColor":"#16325c","endColor":"#060d1c"}} (without values it is black to white); Glow, Gaussian Blur, Drop Shadow, Lumetri Color, Fractal Noise and more: list_effects {"filter":"blur","compact":true}. The answer lists the paths for set_property.
- Files: command_run file.import {"paths":["C:\\...\\logo.png"]}, then layer.addItem {"item":"logo.png","time":0,"position":[960,400],"in":0,"out":5}. It opens PNG, JPG, video and sound from Pictures, Videos, Music, Downloads, Desktop and the work folder. SVG it does not take; what "find" saved has a .png beside it. Take a coloured one. A black one gets a colour of the design: add_effect {"layer":"logo.png","effect":"Fill","values":{"color":"#c8641e"}}.
- A command you do not know: command_list {"filter":"mask","compact":true}, then describe_command.
- LOOK: render_preview {"times":[0.2,0.6,1,1.5,3,5.5],"columns":3,"labels":true,"max_side":480} shows six moments at once. Text inside the edges, nothing covered, colours strong enough, the end clean? Repair in one batch and look again.
- FINISH, into the work folder (only there it may write; full paths): save_project {"path":"...\\Intro.ecproj"}; command_run renderQueue.add {"comp":"Intro","format":"h264","output":"...\\Intro.mp4"}; command_run renderQueue.render {}. A film of 5 s takes about 10 s. The answer to the last one proves the file and shows nine moments of it: judge them by the list above, repair if needed. Then open the MP4 for the user with a run script (Start-Process), unless the user does not want that, and say done. A copy elsewhere (Desktop): Copy-Item.
- Its run_script is switched off for programs from outside; use the commands.
- It has no colour page for long films and no multi-track cut: cut with ffmpeg (guide film), titles and motion here.
