---
name: design
description: poster, banner, logo, thumbnail, card, social post; rebuilding a reference picture as an editable design
words: design, poster, banner, logo, flyer, thumbnail, brochure, business card, social media post, mockup, vector, reference, ডিজাইন, পোস্টার, ব্যানার, লোগো, থাম্বনেইল, ফ্লায়ার, ভিজিটিং কার্ড, ভেক্টর, রেফারেন্স, photoshop, illustrator, affinity, ফটোশপ, ইলাস্ট্রেটর, অ্যাফিনিটি
---
Do the whole design without asking in between. Ask only if the picture that is meant cannot be found at all.
1. SEE the reference first: {"action":"look","path":"..."}. If none is named: the newest picture in Downloads, Desktop or Pictures that fits. Write into "note": size in pixels, colours as #hex, every text word for word with its place and size in % of the height, fonts by kind (heavy sans, script...), shapes, pictures, distances from the edges.
2. GET what is needed: {"action":"find","what":"fish","kind":"vector"} (or "photo"). One simple English word. You see all of them at once; take the best. Each drawing also has a .png without a ground beside it. The user's own pictures and logo come before found ones. A simple shape is quicker drawn by yourself.
3. BUILD it in one go, not piece by piece:
- The user names a program (Photoshop, Illustrator, Affinity...): in that program, each text and picture its own named layer. Take its guide.
- Else: one SVG, the size of the reference, each part a <g id="title"> with a clear name, texts as <text> (so they can be changed), found drawings put in as inner <svg x y width height viewBox>, photos as <image href="data:image/png;base64,...">. Write it with a run script as UTF-8 without BOM: [IO.File]::WriteAllText($path,$svg,(New-Object Text.UTF8Encoding $false)).
- Bangla text: font-family "Nirmala UI" or "Kalpurush". Never spread the letters of Bangla.
4. COMPARE: {"action":"look","path":"new.svg","beside":"reference.png"} shows the reference on the left and yours on the right. Go through it: same proportions? text cut off or touching something? nothing outside the edge? colours? spacing? spelling? Repair everything you see in ONE script, then compare again. At most 3 rounds, then finish.
5. HAND OVER next to the reference (or Desktop): the editable file and a PNG. PNG from an SVG, also of your pages: Picture-Png -File 'C:\full\a.svg' -Out 'C:\full\a.png' -Width 2160 (a command of SayDesk for run scripts; -Clear leaves the ground out). Write the SVG and make the PNG in the same script. Open it for the user with Start-Process and say where it is.
Good design: one clear main thing, at most 2 fonts and 3 colours, strong contrast between text and ground, equal margins (at least 5%), big jumps in size (title 3 times the text), things lined up on the same edges, room around the main thing.
"Exactly the same": match places, sizes and colours from your notes. Somebody else's logo or mark is not rebuilt for another name. Name the makers when a found picture asks for it (assets/credits.txt).
