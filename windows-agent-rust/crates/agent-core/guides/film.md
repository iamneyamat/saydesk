---
name: film
description: editing video and sound with exact commands: cuts, noise, voice, music, colour looks and LUTs, titles, slow motion
words: video, film, reel, reels, shorts, vlog, footage, cinematic, color grade, colour grade, noise, premiere, davinci, capcut, ভিডিও, ভিডিওটা, রিল, ফুটেজ, সিনেমাটিক, নয়েজ, প্রিমিয়ার
---
SayDesk has its own editing commands. Use them in run scripts: they measure the film, keep picture and sound together and check the result themselves. That is where hand-made ffmpeg lines fail.
1. Film-Info 'C:\full\a.mp4' tells length, loudness, noise, where somebody speaks, picture changes, colours, and makes temp/sheet.jpg: look at that. A few seconds.
2. If words matter (repeated takes, best moment first, subtitles): Film-Words 'a.mp4' gives the text with times. Several films: Film-Info for each.
3. The whole edit in ONE command:
Film-Edit -File 'C:\full\a.mp4' -Out 'C:\full\a-edited.mp4' -CutSilence -Voice -Look cinematic -Fade
- -CutSilence takes out pauses over 0.6 s (-Pause 1.0 keeps more). Instead of it: -Keep '3.0-9.0,24.3-29.7' = the parts that stay, IN THEIR ORDER IN THE FILM. Full sentences, nothing that is said twice; one pause before an important line may stay.
- -Voice learns the noise from a pause and removes it, makes the voice clear and brings it to -14 LUFS (-Loudness -16). Without it the sound is only brought to the right loudness.
- -Look evens out light and cast first: clean, cinematic (teal shadows, warm light), warm, cool, vivid, film, bw.
- -Tall = 1080x1920 for phones (-Person 0.3: where the person stands, 0 left to 1 right; look at the sheet). -Bars = cinema format. -Fade = fades at both ends.
- -Music 'song.mp3' (-MusicVolume 0.25) goes down by itself while somebody speaks. -Subtitles 'a.srt' (times of the finished film: first edit, then Film-Words on the result with -Srt 'temp/a.srt', -Short gives a few words at a time as in reels, then Film-Edit once more on the result with only -Subtitles).
- -MoreVideo 'eq=...' and -MoreSound '...' take any further ffmpeg filters.
4. It ends with "CHECKED: good" or "NOT GOOD YET: ...". Only with "CHECKED: good" the work is done; otherwise repair and run it again. Look once at temp/before-after.jpg.
- A LUT for Premiere, Resolve or After Effects: Film-Lut 'a.mp4' cinematic 'C:\full\look.cube'. Any other result of yours: Film-Check 'new.mp4' -From 'a.mp4'.
Other order of the parts, several films, pictures over the talk: make each part with Film-Edit, join them with ffmpeg concat (same size, fps, 48 kHz stereo), then Film-Check. A strong moment in the first 3 seconds, then the story, then an end. A sound effect belongs on the exact frame (adelay).
- TITLES: drawtext=fontfile='C\:/Windows/Fonts/segoeuib.ttf':text='...':fontsize=h/14:fontcolor=white:x=w*0.06:y=h*0.8:alpha='if(lt(t,0.4),t/0.4,1)':enable='between(t,1,4)'. Bangla: an .ass file with subtitles= and Fontname=Nirmala UI, drawtext breaks Bangla letters. Moving titles: EffectCraft or After Effects, with a clear ground.
- SPEED: setpts=PTS/2 with atempo=2; smooth slow motion: minterpolate=fps=60:mi_mode=mci then setpts=2*PTS (slow to make; short parts only). SHAKY: vidstabdetect=result=t.trf, then vidstabtransform=input=t.trf:smoothing=20,unsharp. UPRIGHT for phones: crop=ih*9/16:ih:x:0,scale=1080:1920 with x where the person is (look at frames). Film bars: crop to 2.39:1, not black boxes.
- Hand over the MP4 and tell in one or two sentences what was done, with the numbers of the check.
