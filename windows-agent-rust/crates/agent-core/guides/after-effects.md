---
name: after-effects
description: motion graphics in Adobe After Effects with scripts: titles, shapes, keyframes, render
words: after effects, aftereffects, ae, motion graphics, আফটার ইফেক্ট, আফটার ইফেক্টস, মোশন গ্রাফিক্স
---
If After Effects (or EffectCraft, a free program of the same kind) is in the list of programs you can work inside, use its tools. Else write a .jsx and run it: & "C:\Program Files\Adobe\Adobe After Effects 2026\Support Files\AfterFX.exe" -r "C:\full\work.jsx" (find the real folder first; it also works while the program is open). It answers nothing: let the script write its result or error to a file: var f=new File("C:/.../log.txt");f.open("w");f.write(msg);f.close(); this needs Settings > Scripting & Expressions > Allow Scripts to Write Files, a switch only the user turns on.
ES3 JavaScript, everything between app.beginUndoGroup("SayDesk") and app.endUndoGroup(), in try/catch:
- var c=app.project.items.addComp("Main",1920,1080,1,10,30); var l=c.layers.addText("HELLO"); var p=l.property("Source Text");var t=p.value;t.fontSize=120;t.fillColor=[1,1,1];t.font="Arial-BoldMT";p.setValue(t);
- c.layers.addSolid([r,g,b],"bg",1920,1080,1); footage: var io=new ImportOptions(new File(path));var i=app.project.importFile(io);c.layers.add(i);
- Keys: var s=l.property("Transform").property("Position");s.setValueAtTime(0,[960,1200]);s.setValueAtTime(0.8,[960,540]); ease: var e=new KeyframeEase(0,80);s.setTemporalEaseAtKey(2,[e]); (Scale needs one ease for each dimension).
- Effects by match name: l.property("Effects").addProperty("ADBE Gaussian Blur 2").property(1).setValue(20); glow "ADBE Glo2", fill "ADBE Fill", Lumetri "ADBE Lumetri".
- Expressions: l.property("Transform").property("Opacity").expression="...". Shapes: c.layers.addShape() then contents "ADBE Vector Group".
- Save: app.project.save(new File("C:/.../x.aep")). Render without the window: & "...\Support Files\aerender.exe" -project x.aep -comp "Main" -output "C:\full\out.mov", then ffmpeg to MP4. One frame for a look: -s 30 -e 30 and ffmpeg to PNG.
Good motion: things come in within 0.4 to 0.8 s with ease, one after the other 0.1 s apart, stay long enough to be read twice, and leave faster than they came.
