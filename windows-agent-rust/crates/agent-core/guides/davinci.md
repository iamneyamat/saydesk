---
name: davinci
description: DaVinci Resolve: bring in a finished timeline, colour, render
words: davinci, resolve, davinci resolve, ডাভিঞ্চি, দা ভিঞ্চি
---
If Resolve is in the list of programs you can work inside (Resolve Studio from 21.1 brings that along: File > Setup AI Assistants), use its tools. The free version takes no commands from outside. There:
1. Cut as in the guide premiere: write cut.xml (Final Cut Pro 7 XML) and prepared sound and LUTs (guide film).
2. In Resolve: File > Import > Timeline (ctrl+shift+i), type the full path, Enter.
3. Colour page (shift+6): right-click the clip > LUTs, after the .cube was copied to C:\ProgramData\Blackmagic Design\DaVinci Resolve\Support\LUT. Deliver page (shift+8): H.264 Master, file name, Add to Render Queue, Render All.
Also hand over a finished MP4 made with ffmpeg from the same cuts.
