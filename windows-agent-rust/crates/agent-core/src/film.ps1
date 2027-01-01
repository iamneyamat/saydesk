# Editing commands of SayDesk for films and sound. They measure instead of
# guessing, and every result is measured again. Needs ffmpeg and ffprobe.
$script:Inv = [Globalization.CultureInfo]::InvariantCulture
function Num($x, $places = 3) { ([double]$x).ToString('0.' + ('#' * $places), $script:Inv) }
function FullName([string]$p) { $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($p) }
function FF([string[]]$a) { $ErrorActionPreference = 'Continue'; (& ffmpeg -hide_banner -nostdin @a 2>&1 | ForEach-Object { "$_" }) -join "`n" }
function Temp([string]$name) { $d = Join-Path (Get-Location) 'temp'; [void][IO.Directory]::CreateDirectory($d); Join-Path $d $name }
function Middle($list, $part = 0.5) { $s = @($list | Sort-Object); if (!$s.Count) { return 0.0 }; [double]$s[[Math]::Min($s.Count - 1, [int][Math]::Floor($s.Count * $part))] }
function Times($pieces) { (@($pieces) | ForEach-Object { (Num $_[0] 2) + '-' + (Num $_[1] 2) }) -join ', ' }

# A Python script in Blender without its window, with the ready parts of
# saydesk_kit. -Blend: an existing project to change.
function Blender-Run([Parameter(Mandatory)][string]$Script, [string]$Blend) {
    $exe = Get-ChildItem "$env:ProgramFiles\Blender Foundation\*\blender.exe" -ErrorAction SilentlyContinue | Sort-Object FullName | Select-Object -Last 1
    if (!$exe) { throw 'Blender is not on this PC (winget install BlenderFoundation.Blender).' }
    $a = @('-b'); if ($Blend) { $a += (FullName $Blend) } else { $a += '--factory-startup' }
    $ErrorActionPreference = 'Continue'
    & $exe.FullName @a --python-exit-code 1 --python-expr "import sys; sys.path.insert(0, r'$PSScriptRoot')" -P (FullName $Script) 2>&1 | ForEach-Object { "$_" } | Where-Object { $_ -notmatch '^(Fra:|Blender \d|Read prefs|Saved: |Time: |\s*$|Blender quit|Info: |.*\| (Sample|Initializing|Updating|Loading|Synchronizing|Finish|Denois|Rendered))' }
    $global:LASTEXITCODE = $LASTEXITCODE
}

# An SVG or a page as PNG, as wide as wanted. Edge draws it, unseen.
function Picture-Png([Parameter(Mandatory)][string]$File, [Parameter(Mandatory)][string]$Out, [int]$Width = 0, [switch]$Clear) {
    $File = FullName $File; $Out = FullName $Out; $text = [IO.File]::ReadAllText($File); $w = 1280.0; $h = 720.0
    if ($text -match '(?s)<svg[^>]*?viewBox=["'']\s*\S+\s+\S+\s+([\d.]+)\s+([\d.]+)') { $w = [double]::Parse($Matches[1], $script:Inv); $h = [double]::Parse($Matches[2], $script:Inv) }
    elseif ($text -match '(?s)<svg[^>]*?\swidth=["'']([\d.]+)' ) { $w = [double]::Parse($Matches[1], $script:Inv); if ($text -match '(?s)<svg[^>]*?\sheight=["'']([\d.]+)') { $h = [double]::Parse($Matches[1], $script:Inv) } }
    if (!$Width) { $Width = [int]$w }; $high = [int][Math]::Round($h * $Width / $w)
    $url = ([Uri]$File).AbsoluteUri; $page = $url
    if ($File -like '*.svg') { $p = Temp 'picture.html'; [IO.File]::WriteAllText($p, "<body style='margin:0;background:$(if ($Clear) { 'transparent' } else { '#fff' })'><img src='$($url.Replace("'", '%27'))' style='display:block;width:${Width}px;height:${high}px'>"); $page = ([Uri]$p).AbsoluteUri }
    $edge = "${env:ProgramFiles(x86)}", $env:ProgramFiles | ForEach-Object { "$_\Microsoft\Edge\Application\msedge.exe" } | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
    if (!$edge) { throw 'There is no Edge on this PC to draw it.' }
    if (Test-Path -LiteralPath $Out) { [IO.File]::Delete($Out) }
    $job = Start-Process $edge -PassThru -WindowStyle Hidden -ArgumentList "--headless=new --disable-gpu --hide-scrollbars --no-first-run --disable-extensions --force-device-scale-factor=1 --default-background-color=00000000 --user-data-dir=`"$env:TEMP\saydesk-show`" --window-size=$Width,$high --screenshot=`"$Out`" $page"
    for ($i = 0; $i -lt 250 -and !$job.HasExited; $i++) { Start-Sleep -Milliseconds 100 }
    if (!(Test-Path -LiteralPath $Out)) { throw "No picture was made of $File. Is it whole?" }
    "PICTURE: $Out (${Width}x$high)"
}

function Film-Probe([string]$File) {
    $ErrorActionPreference = 'Continue'
    $j = (& ffprobe -v error -show_entries 'format=duration:stream=codec_type,codec_name,width,height,avg_frame_rate,sample_rate,channels,duration' -of json $File 2>&1 | ForEach-Object { "$_" }) -join "`n" | ConvertFrom-Json
    $v = @($j.streams | Where-Object { $_.codec_type -eq 'video' -and $_.avg_frame_rate -ne '0/0' })[0]
    $a = @($j.streams | Where-Object { $_.codec_type -eq 'audio' })[0]
    $fps = 30.0
    if ($v) { $r = $v.avg_frame_rate.Split('/'); $fps = [double]$r[0] / [double]$r[1] }
    [pscustomobject]@{ Length = [double]::Parse($j.format.duration, $script:Inv); Video = $v; Audio = $a; Fps = $fps }
}

# How loud every 50 ms are, in the range of a voice.
function Film-Levels([string]$File) {
    $t = FF @('-i', $File, '-vn', '-af', 'aformat=channel_layouts=mono,highpass=f=150,lowpass=f=4000,aresample=16000,asetnsamples=800:p=0,astats=metadata=1:reset=1,ametadata=mode=print:key=lavfi.astats.Overall.RMS_level:file=-', '-f', 'null', '-')
    $out = New-Object System.Collections.Generic.List[double]
    foreach ($m in [regex]::Matches($t, 'RMS_level=(\S+)')) {
        $x = 0.0
        if (![double]::TryParse($m.Groups[1].Value, [Globalization.NumberStyles]::Float, $script:Inv, [ref]$x) -or $x -lt -90 -or [double]::IsNaN($x)) { $x = -90.0 }
        $out.Add($x)
    }
    , $out
}

# Where somebody speaks. The limit lies between the noise and the voice of
# THIS film, so it also works when the noise is strong.
function Film-Speech([string]$File, [double]$Pause = 0.6) {
    $l = Film-Levels $File
    $noise = Middle $l 0.1; $voice = Middle $l 0.92
    $r = [pscustomobject]@{ Noise = $noise; Voice = $voice; Pieces = @(); Clear = ($l.Count -gt 20 -and $voice - $noise -ge 7) }
    if (!$r.Clear) { return $r }
    $limit = $noise + [Math]::Max(4.0, 0.33 * ($voice - $noise))
    $runs = New-Object System.Collections.ArrayList; $start = -1
    for ($i = 0; $i -le $l.Count; $i++) {
        $on = $i -lt $l.Count -and $l[$i] -gt $limit
        if ($on -and $start -lt 0) { $start = $i }
        if (!$on -and $start -ge 0) { [void]$runs.Add(@(($start * 0.05), ($i * 0.05))); $start = -1 }
    }
    $joined = New-Object System.Collections.ArrayList
    foreach ($x in $runs) {
        if ($joined.Count -and $x[0] - $joined[$joined.Count - 1][1] -lt 0.3) { $joined[$joined.Count - 1][1] = $x[1] } else { [void]$joined.Add(@($x[0], $x[1])) }
    }
    $end = $l.Count * 0.05
    $keep = New-Object System.Collections.ArrayList
    foreach ($x in $joined) {
        if ($x[1] - $x[0] -lt 0.2) { continue }
        $a = [Math]::Max(0.0, $x[0] - 0.14); $b = [Math]::Min($end, $x[1] + 0.24)
        if ($keep.Count -and $a - $keep[$keep.Count - 1][1] -lt [Math]::Max(0.0, $Pause - 0.38)) { $keep[$keep.Count - 1][1] = $b } else { [void]$keep.Add(@($a, $b)) }
    }
    $r.Pieces = @($keep); $r
}

function Film-Loudness([string]$File) {
    $t = FF @('-i', $File, '-vn', '-af', 'ebur128=framelog=quiet:peak=true', '-f', 'null', '-')
    $i = [regex]::Matches($t, 'I:\s+(-?[\d.]+) LUFS'); $p = [regex]::Matches($t, 'Peak:\s+(-?[\d.]+) dBFS')
    [pscustomobject]@{ Lufs = $(if ($i.Count) { [double]::Parse($i[$i.Count - 1].Groups[1].Value, $script:Inv) } else { -70.0 }); Peak = $(if ($p.Count) { [double]::Parse($p[$p.Count - 1].Groups[1].Value, $script:Inv) } else { -70.0 }) }
}

function Film-Colours([string]$File, [double]$Length) {
    $every = [Math]::Max(0.5, $Length / 24)
    $t = FF @('-i', $File, '-an', '-vf', "fps=1/$(Num $every),scale=320:-2,format=yuv420p,signalstats,metadata=mode=print:file=-", '-f', 'null', '-')
    $r = @{}
    foreach ($k in 'YLOW', 'YHIGH', 'YAVG', 'UAVG', 'VAVG', 'SATAVG') { $r[$k] = Middle @([regex]::Matches($t, "signalstats\.$k=(\S+)") | ForEach-Object { [double]::Parse($_.Groups[1].Value, $script:Inv) }) }
    $r
}

# What is said, with times; also as subtitles. Quick, and good enough to
# choose the cuts; -Bangla is exact for Bangla but takes long.
function Film-Words([Parameter(Mandatory)][string]$File, [string]$Language = 'auto', [switch]$Bangla, [switch]$Short, [string]$Srt) {
    $home1 = Join-Path $env:LOCALAPPDATA 'SayDesk\speech'; $exe = Join-Path $home1 'b5907\Release\whisper-cli.exe'
    $model = @($(if ($Bangla) { 'bengali' }), 'small', 'base', 'bengali') | Where-Object { $_ } | ForEach-Object { Join-Path $home1 "$_.bin" } | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
    if (!(Test-Path -LiteralPath $exe) -or !$model) { throw 'There is no speech to text on this PC. Cut by the pauses (Film-Info).' }
    $wav = Temp 'words.wav'; [void](FF @('-v', 'error', '-y', '-i', (FullName $File), '-vn', '-ac', '1', '-ar', '16000', $wav))
    if ($Bangla) { $Language = 'bn' }
    $ErrorActionPreference = 'Continue'; $base = Temp 'words'
    $few = if ($Short) { @('-ml', '28', '-sow') } else { @() }
    $t = @(& $exe -m $model -l $Language -t 4 -np @few -osrt -of $base -f $wav 2>$null | ForEach-Object { "$_" } | Where-Object { $_ -match '-->' })
    $t | ForEach-Object { $_ -replace '^\[00:(\d\d:\d\d\.\d)\d* --> 00:(\d\d:\d\d\.\d)\d*\]\s*', '$1-$2 ' }
    if ($Srt) { Copy-Item -LiteralPath "$base.srt" (FullName $Srt) -Force; "SUBTITLES: $(FullName $Srt)" }
    $global:LASTEXITCODE = 0
}

function Film-Sheet([string]$File, [string]$Out = 'temp/sheet.jpg', [int]$Count = 24) {
    $p = Film-Probe $File; $n = [Math]::Min($Count, [Math]::Max(4, [int]($p.Length)))
    $every = $p.Length / $n; $cols = [Math]::Min(6, [Math]::Ceiling([Math]::Sqrt($n)))
    $font = 'C\:/Windows/Fonts/arial.ttf'
    [void](FF @('-v', 'error', '-y', '-i', $File, '-an', '-vf', "fps=1/$(Num $every),scale=320:-2,drawtext=fontfile='$font':text='%{pts\:hms}':fontsize=22:fontcolor=white:box=1:boxcolor=black@0.6:x=6:y=6,tile=${cols}x$([Math]::Ceiling($n / $cols))", '-frames:v', '1', (FullName $Out)))
    "SHEET: $(FullName $Out) (a frame every $(Num $every 1) s)"
}

function Film-Info([Parameter(Mandatory)][string]$File, [double]$Pause = 0.6) {
    $File = FullName $File; $p = Film-Probe $File
    $pic = if ($p.Video) { "$($p.Video.width)x$($p.Video.height), $(Num $p.Fps 2) fps" } else { 'no picture' }
    "FILM: $(Num $p.Length 2) s, $pic, sound: $(if ($p.Audio) { "$($p.Audio.codec_name) $($p.Audio.sample_rate) Hz" } else { 'none' })"
    if ($p.Audio) {
        $l = Film-Loudness $File; $s = Film-Speech $File $Pause
        "LOUDNESS: $(Num $l.Lufs 1) LUFS, peak $(Num $l.Peak 1) dB. Voice stands $(Num ($s.Voice - $s.Noise) 0) dB over the noise (under 25 is noisy)."
        if ($s.Clear) {
            $sum = 0.0; foreach ($x in $s.Pieces) { $sum += $x[1] - $x[0] }
            "SPEECH (pauses over $Pause s left out): $(Times $s.Pieces) = $(Num $sum 1) s of $(Num $p.Length 1) s"
        } else { 'SPEECH: not clear, the sound is equally loud all the time. Choose the cuts by what is seen or said.' }
    }
    if ($p.Video) {
        $t = FF @('-i', $File, '-an', '-vf', "scale=320:-2,select='gt(scene,0.3)',showinfo", '-f', 'null', '-')
        $c = @([regex]::Matches($t, 'pts_time:([\d.]+)') | Select-Object -First 60 | ForEach-Object { Num ([double]::Parse($_.Groups[1].Value, $script:Inv)) 2 })
        "PICTURE CHANGES AT: $(if ($c.Count) { $c -join ', ' } else { 'nowhere, one shot' })"
        $k = Film-Colours $File $p.Length
        "COLOUR: darkest $([int]$k.YLOW), brightest $([int]$k.YHIGH) of 16-235$(if ($k.YHIGH - $k.YLOW -lt 130) { ' (flat)' }), cast blue $([int]($k.UAVG - 128)) red $([int]($k.VAVG - 128))"
        Film-Sheet $File 'temp/sheet.jpg'
    }
}

# Evens the picture out (light, cast), then lays the look on it.
function Film-LookFilter([string]$File, [string]$Look, [double]$Length) {
    $k = Film-Colours $File $Length
    $lo = [Math]::Min(0.14, [Math]::Max(0.0, ($k.YLOW - 24) / 219 * 0.8)); $hi = [Math]::Max(0.74, [Math]::Min(1.0, 1 - (225 - $k.YHIGH) / 219 * 0.8))
    $du = [Math]::Max(-7, [Math]::Min(7, ($k.UAVG - 128) * 0.5)); $dv = [Math]::Max(-7, [Math]::Min(7, ($k.VAVG - 128) * 0.35))
    $even = "format=yuv420p,lutyuv=u='clip(val-($(Num $du)),16,240)':v='clip(val-($(Num $dv)),16,240)',format=gbrp,colorlevels=rimin=$(Num $lo):gimin=$(Num $lo):bimin=$(Num $lo):rimax=$(Num $hi):gimax=$(Num $hi):bimax=$(Num $hi)"
    # Stretched, a bright picture would become too bright and a dark one too dark.
    $mean = [Math]::Max(0.05, [Math]::Min(0.95, (($k.YAVG - 16) / 219 - $lo) / ($hi - $lo)))
    $gamma = [Math]::Max(0.75, [Math]::Min(1.35, 1 + 0.7 * ([Math]::Log($mean) / [Math]::Log(0.46) - 1)))
    $even += ",eq=gamma=$(Num $gamma)"
    $looks = @{
        clean = 'eq=saturation=1.06'
        cinematic = "curves=master='0/0.015 0.25/0.21 0.5/0.49 0.75/0.77 1/0.975',colorbalance=rs=-.07:gs=.01:bs=.07:rm=.01:bm=-.01:rh=.05:gh=.01:bh=-.06,eq=saturation=1.08,vignette=PI/6"
        warm = "colorbalance=rs=.02:bs=-.03:rm=.04:bm=-.04:rh=.04:bh=-.05,eq=saturation=1.08"
        cool = "colorbalance=rs=-.03:bs=.04:rm=-.02:bm=.04:bh=.03,eq=saturation=0.98"
        vivid = "curves=master='0/0 0.25/0.2 0.75/0.8 1/1',eq=saturation=1.28"
        film = "curves=master='0/0.05 0.25/0.24 0.75/0.77 1/0.95',colorbalance=rs=.02:bs=.03:rh=.04:bh=-.05,eq=saturation=0.88,noise=alls=5:allf=t"
        bw = "hue=s=0,curves=master='0/0 0.25/0.19 0.75/0.8 1/1'"
    }
    if (!$looks.ContainsKey($Look)) { throw "No look '$Look'. There are: $(($looks.Keys | Sort-Object) -join ', ')" }
    $even, $looks[$Look]
}

# The look as a .cube file for Premiere, Resolve, After Effects, Photoshop.
function Film-Lut([Parameter(Mandatory)][string]$File, [string]$Look = 'cinematic', [Parameter(Mandatory)][string]$Out) {
    $File = FullName $File; $f = (Film-LookFilter $File $Look (Film-Probe $File).Length) -join ','
    $f = ($f -split ',(?=vignette|noise)')[0]; $png = Temp 'lut.png'
    [void](FF @('-v', 'error', '-y', '-f', 'lavfi', '-i', 'haldclutsrc=level=5', '-vf', "$f,format=rgb24", '-frames:v', '1', $png))
    Add-Type -AssemblyName System.Drawing; $b = New-Object Drawing.Bitmap $png
    $t = New-Object Text.StringBuilder; [void]$t.AppendLine("TITLE `"$Look`"").AppendLine('LUT_3D_SIZE 25')
    for ($i = 0; $i -lt 15625; $i++) { $c = $b.GetPixel($i % $b.Width, [Math]::Floor($i / $b.Width)); [void]$t.AppendLine("$(Num ($c.R / 255) 5) $(Num ($c.G / 255) 5) $(Num ($c.B / 255) 5)") }
    $b.Dispose(); [IO.File]::WriteAllText((FullName $Out), $t.ToString()); "LUT: $(FullName $Out)"
}

# The voice without its noise. The noise is learned from the longest pause
# of this very film.
function Film-CleanSound([string]$File, $Speech, [string]$Out) {
    $best = $null; $at = 0.0; $end = (Film-Probe $File).Length
    foreach ($x in @($Speech.Pieces) + , @($end, $end)) { if (!$best -or $x[0] - $at -gt $best[1] - $best[0]) { $best = @($at, $x[0]) }; $at = $x[1] }
    $tone = 'equalizer=f=220:t=q:w=1:g=-2,equalizer=f=3200:t=q:w=1:g=2.5,acompressor=threshold=-22dB:ratio=2.5:attack=8:release=160:makeup=2,deesser=i=0.2'
    $a = $best[0] + 0.08; $b = [Math]::Min($best[1] - 0.08, $a + 3); $gap = $Speech.Voice - $Speech.Noise
    if ($b - $a -ge 0.25 -and $gap -lt 45) {
        $nr = [int][Math]::Max(10, [Math]::Min(26, 40 - $gap)); $d = $b - $a
        $g = "[0:a]highpass=f=80,aresample=48000,asplit=2[x][y];[x]atrim=$(Num $a):$(Num $b),asetpts=PTS-STARTPTS[n];[n][y]concat=n=2:v=0:a=1,asendcmd=c='0.0 afftdn sn start\; $(Num ($d - 0.03)) afftdn sn stop',afftdn=nr=${nr}:nf=-50:tn=0:gs=8,atrim=start=$(Num $d),asetpts=PTS-STARTPTS,$tone[o]"
    } else { $g = "[0:a]highpass=f=80,aresample=48000,afftdn=nr=10:nf=-45:tn=1,$tone[o]" }
    $r = FF @('-v', 'error', '-y', '-i', $File, '-filter_complex', $g, '-map', '[o]', '-c:a', 'pcm_s16le', $Out)
    if (!(Test-Path -LiteralPath $Out)) { throw "The sound could not be cleaned: $r" }
}

function Film-Edit {
    param(
        [Parameter(Mandatory)][string]$File, [Parameter(Mandatory)][string]$Out,
        [string[]]$Keep, [switch]$CutSilence, [double]$Pause = 0.6, [switch]$Voice, [string]$Look,
        [switch]$Tall, [double]$Person = 0.5, [switch]$Bars, [switch]$Fade, [string]$Music, [double]$MusicVolume = 0.25,
        [string]$Subtitles, [string]$MoreVideo, [string]$MoreSound, [double]$Loudness = -14
    )
    $ErrorActionPreference = 'Stop'
    $File = FullName $File; $Out = FullName $Out
    if ($File -eq $Out) { throw 'The original stays as it is: give the new film another name.' }
    $p = Film-Probe $File; $speech = $null
    if ($p.Audio) { $speech = Film-Speech $File $Pause }
    # What stays, on whole frames, so that picture and sound stay together.
    $pieces = @()
    if ($Keep) { foreach ($k in ($Keep -join ',').Split(',')) { $e = $k.Trim().Split('-'); $pieces += , @([double]::Parse($e[0], $script:Inv), [double]::Parse($e[1], $script:Inv)) } }
    elseif ($CutSilence) {
        if (!$speech -or !$speech.Clear) { throw 'No clear pauses were found in the sound. Give the parts to keep: -Keep 0-12.5,20-31' }
        $pieces = @($speech.Pieces)
    } else { $pieces = , @(0.0, $p.Length) }
    $fps = $p.Fps; $total = 0.0; $on = @()
    foreach ($x in $pieces) {
        $a = [Math]::Round([Math]::Max(0.0, $x[0]) * $fps); $b = [Math]::Round([Math]::Min($p.Length, $x[1]) * $fps)
        if ($b - $a -ge 2) { $on += , @($a, $b); $total += ($b - $a) / $fps }
    }
    if (!$on.Count) { throw 'Nothing would be left of the film.' }
    $in = @('-i', $File); $graph = @(); $wav = $null
    if ($p.Audio) {
        $from = $File
        if ($Voice) { $from = Temp 'clean.wav'; Film-CleanSound $File $speech $from }
        $g = @("[0:a]aresample=48000,aformat=channel_layouts=stereo$(if ($MoreSound) { ",$MoreSound" }),asplit=$($on.Count)$((0..($on.Count - 1) | ForEach-Object { "[s$_]" }) -join '')"); $i = 0
        foreach ($x in $on) {
            $d = ($x[1] - $x[0]) / $fps; $soft = if ($on.Count -gt 1) { ",afade=t=in:d=0.012,afade=t=out:st=$(Num ($d - 0.015)):d=0.015" } else { '' }
            $g += "[s$i]atrim=$(Num ($x[0] / $fps) 5):$(Num ($x[1] / $fps) 5),asetpts=PTS-STARTPTS,apad=whole_dur=$(Num $d 5)$soft[c$i]"; $i++
        }
        $g += "$((0..($on.Count - 1) | ForEach-Object { "[c$_]" }) -join '')concat=n=$($on.Count):v=0:a=1[o]"
        $script = Temp 'sound.txt'; [IO.File]::WriteAllText($script, ($g -join ";`n")); $cut = Temp 'cut.wav'
        $r = FF @('-v', 'error', '-y', '-i', $from, '-/filter_complex', $script, '-map', '[o]', '-c:a', 'pcm_s16le', $cut)
        if (!(Test-Path -LiteralPath $cut)) { throw "The sound could not be cut: $r" }
        $gain = [Math]::Min(30, $Loudness - (Film-Loudness $cut).Lufs); $wav = Temp 'sound.wav'
        $end = if ($Fade) { ",afade=t=in:d=0.3,afade=t=out:st=$(Num ([Math]::Max(0, $total - 0.8))):d=0.8" } else { '' }
        # The limiter takes a little away, so it is measured once more.
        foreach ($round in 1, 2) {
            $limit = "volume=$(Num $gain 2)dB,alimiter=limit=0.84:level=0:attack=3:release=60"
            if ($Music) {
                $a = @('-v', 'error', '-y', '-i', $cut, '-stream_loop', '-1', '-i', (FullName $Music), '-filter_complex', "[0:a]$limit,asplit=2[v][k];[1:a]aresample=48000,aformat=channel_layouts=stereo,loudnorm=I=-16,volume=$(Num $MusicVolume),atrim=0:$(Num $total),afade=t=in:d=1,afade=t=out:st=$(Num ([Math]::Max(0, $total - 2))):d=2[m];[m][k]sidechaincompress=threshold=0.04:ratio=6:attack=20:release=450[d];[v][d]amix=inputs=2:duration=first:normalize=0,alimiter=limit=0.84:level=0$end[o]", '-map', '[o]', $wav)
            } else { $a = @('-v', 'error', '-y', '-i', $cut, '-af', "$limit$end", $wav) }
            $r = FF $a
            if (!(Test-Path -LiteralPath $wav)) { throw "The sound could not be made: $r" }
            $off = $Loudness - (Film-Loudness $wav).Lufs
            if ([Math]::Abs($off) -lt 0.5) { break }; $gain += $off
        }
    }
    if (!$p.Video) {
        $r = FF @('-v', 'error', '-y', '-i', $wav, '-b:a', '192k', $Out)
    } else {
        $chosen = ($on | ForEach-Object { "between(n,$($_[0]),$($_[1] - 1))" }) -join '+'
        $v = @("fps=$(Num $fps 5)", "select='$chosen'", "setpts=N/$(Num $fps 5)/TB")
        if ($Look) { $v += Film-LookFilter $File $Look $p.Length }
        if ($MoreVideo) { $v += $MoreVideo }
        if ($Tall) { $v += "crop='min(iw,ih*9/16)':ih:(iw-ow)*$(Num $Person):0,scale=1080:1920:flags=lanczos" }
        if ($Bars) { $v += "crop=iw:'trunc(min(ih,iw/2.39)/2)*2'" }
        if ($Subtitles) { $s = Temp 'words.srt'; Copy-Item -LiteralPath (FullName $Subtitles) $s -Force; $v += "subtitles=temp/words.srt:force_style='Fontname=Nirmala UI,Fontsize=18,Outline=1,Shadow=0,MarginV=28'" }
        if ($Fade) { $v += "fade=t=in:d=0.4,fade=t=out:st=$(Num ([Math]::Max(0, $total - 0.8))):d=0.8" }
        $v += 'format=yuv420p'; $script = Temp 'picture.txt'; [IO.File]::WriteAllText($script, "[0:v]$($v -join ',')[v]")
        $a = @('-v', 'error', '-stats', '-y', '-i', $File); if ($wav) { $a += @('-i', $wav) }
        $a += @('-/filter_complex', $script, '-map', '[v]'); if ($wav) { $a += @('-map', '1:a', '-c:a', 'aac', '-b:a', '192k', '-ar', '48000') }
        $a += @('-c:v', 'libx264', '-crf', '18', '-preset', 'veryfast', '-movflags', '+faststart', '-t', (Num $total 5), $Out)
        $ErrorActionPreference = 'Continue'; & ffmpeg -hide_banner -nostdin @a 2>&1 | ForEach-Object { "$_" }
    }
    if (!(Test-Path -LiteralPath $Out)) { throw 'The film was not made; the reason stands above.' }
    Film-Check $Out -From $File -Length $total -Loudness $Loudness -Voice:$Voice
}

# Is the result what it should be? Measured, not believed.
function Film-Check([Parameter(Mandatory)][string]$File, [string]$From, [double]$Length = 0, [double]$Loudness = -14, [switch]$Voice) {
    $File = FullName $File; $p = Film-Probe $File; $bad = @()
    $line = "RESULT: $File, $(Num $p.Length 2) s"
    if ($From) { $old = Film-Probe (FullName $From); $line += " (before $(Num $old.Length 2) s)" }
    if ($Length -gt 0 -and [Math]::Abs($p.Length - $Length) -gt 0.25) { $bad += "it should be $(Num $Length 2) s long" }
    if ($p.Audio) {
        $l = Film-Loudness $File; $s = Film-Speech $File; $gap = $s.Voice - $s.Noise
        $line += ", $(Num $l.Lufs 1) LUFS, peak $(Num $l.Peak 1) dB"
        if ([Math]::Abs($l.Lufs - $Loudness) -gt 1.5) { $bad += "loudness is $(Num $l.Lufs 1), not $Loudness LUFS" }
        if ($l.Peak -gt -0.3) { $bad += 'the sound is too close to clipping' }
        if ($From -and $old.Audio) {
            $was = Film-Speech (FullName $From); $before = $was.Voice - $was.Noise
            if ($Voice) { $line += ", voice over noise $(Num $before 0) dB before, $(Num $gap 0) dB now"; if ($gap -lt $before + 3 -and $gap -lt 30) { $bad += 'the noise is not less than before' } }
        }
        if ($p.Video) { $d = [double]::Parse($p.Video.duration, $script:Inv) - [double]::Parse($p.Audio.duration, $script:Inv); if ([Math]::Abs($d) -gt 0.2) { $bad += "picture and sound differ by $(Num $d 2) s" } }
    }
    if ($p.Video) {
        $t = FF @('-i', $File, '-an', '-vf', 'scale=320:-2,blackdetect=d=0.6:pix_th=0.06', '-f', 'null', '-')
        foreach ($m in [regex]::Matches($t, 'black_start:([\d.]+) black_end:([\d.]+)')) { if ([double]::Parse($m.Groups[1].Value, $script:Inv) -gt 0.5 -and [double]::Parse($m.Groups[2].Value, $script:Inv) -lt $p.Length - 1) { $bad += "black at $($m.Groups[1].Value) s" } }
        if ($From -and $old.Video) {
            # Before and after next to each other, to judge the colours.
            $both = Temp 'before-after.jpg'
            [void](FF @('-v', 'error', '-y', '-ss', (Num ($old.Length * 0.4)), '-i', (FullName $From), '-ss', (Num ($p.Length * 0.4)), '-i', $File, '-filter_complex', '[0:v]scale=-2:540[a];[1:v]scale=-2:540[b];[a][b]hstack', '-frames:v', '1', $both))
        }
    }
    $line
    if ($p.Video -and $From) { "BEFORE AND AFTER: $(Temp 'before-after.jpg'), and $(Film-Sheet $File 'temp/result.jpg' 16)" }
    if ($bad.Count) { "NOT GOOD YET: $($bad -join '; ')" } else { 'CHECKED: good' }
    $global:LASTEXITCODE = 0
}
