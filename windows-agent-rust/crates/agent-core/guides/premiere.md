---
name: premiere
description: cutting in Adobe Premiere Pro: a finished timeline with cuts, sound and colour, still editable
words: premiere, premiere pro, প্রিমিয়ার
---
If Premiere is in the list of programs you can work inside, use its tools for cuts, effects and export, and read back what it did. Else the quickest exact way is a timeline file; Premiere opens it as an ordinary sequence with every cut editable:
1. Study the films (guide film): ffprobe, sheets of frames, silence, speech to text. Decide the cuts with times; write them in "note".
2. Prepare what Premiere has no command for, as NEW files next to the originals, with ffmpeg (guide film): cleaned voice as 48 kHz WAV, slow or fast parts, stabilised parts, a LUT as .cube.
3. Write cut.xml (Final Cut Pro 7 XML). All times in frames of the sequence. A linked sound clip has the same start/end/in/out. Every <file> is described whole the first time and only as <file id="f1"/> later:
<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE xmeml><xmeml version="4"><sequence id="s1"><name>Cut</name><duration>900</duration><rate><timebase>30</timebase><ntsc>FALSE</ntsc></rate><media><video><format><samplecharacteristics><width>1920</width><height>1080</height></samplecharacteristics></format><track>
<clipitem id="v1"><name>a.mp4</name><duration>9000</duration><rate><timebase>30</timebase><ntsc>FALSE</ntsc></rate><start>0</start><end>120</end><in>300</in><out>420</out><file id="f1"><name>a.mp4</name><pathurl>file://localhost/C%3a/Users/A/Videos/a.mp4</pathurl><rate><timebase>30</timebase><ntsc>FALSE</ntsc></rate><duration>9000</duration><media><video/><audio><channelcount>2</channelcount></audio></media></file></clipitem>
</track></video><audio><track><clipitem id="a1">... <sourcetrack><mediatype>audio</mediatype><trackindex>1</trackindex></sourcetrack></clipitem></track></audio></media></sequence></xmeml>
29.97 is timebase 30 with ntsc TRUE, 23.976 is 24 with TRUE. Music goes on a second audio track, other pictures over the speaker on a second video track. A cross fade between clips: <transitionitem><start>..</start><end>..</end><alignment>center</alignment><effect><name>Cross Dissolve</name><effectid>Cross Dissolve</effectid><effecttype>transition</effecttype><mediatype>video</mediatype></effect></transitionitem>.
4. Open it: Premiere, File > Import (ctrl+i), type the full path, Enter; then double-click the new sequence.
5. What is left is done on the screen with shortcuts: Lumetri (click_path "Window > Lumetri Color"; under Creative > Look choose Browse for the .cube), Essential Sound > Dialogue > Enhance, titles with T. Export: ctrl+m.
Also hand over a finished MP4 made with ffmpeg from the same cuts, so the user can watch it at once. Not installed: only that MP4 and cut.xml (DaVinci Resolve opens it too).
Cannot be set by command in Premiere: the speed of a clip, text on the timeline, Enhance Speech. Do those beforehand or on the screen.
