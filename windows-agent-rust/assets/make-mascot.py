import numpy as np
from PIL import Image, ImageFilter
from scipy import ndimage

SRC = "/home/hatch/workspace/remote-pc-agent/docs/logo-options/media-generation-saydesk-mascot-1-0-7e24baea-c356-490c-9d37-61431936984d.webp"
im = Image.open(SRC).convert("RGB")
a = np.asarray(im).astype(np.float32)
mx = a.max(axis=2); mn = a.min(axis=2); sat = mx - mn
print("maxc percentiles", np.percentile(mx, [50, 70, 80, 85, 90, 95]))
# background: dark and low saturation. Creature: bright or saturated.
# score combines brightness and saturation
score = np.maximum(mx, sat * 1.6)
print("score pct", np.percentile(score, [50, 70, 80, 85, 90]))
# sample bg halo near creature top, and creature shadow
for y, x in [(100, 800), (300, 800), (380, 800), (700, 350), (1100, 800), (800, 150), (800, 80)]:
    print(y, x, a[y, x], "score", score[y, x])

lo, hi = 52.0, 115.0
alpha = np.clip((score - lo) / (hi - lo), 0, 1)
# keep only largest connected component of solid mask (drop halo noise)
solid = alpha > 0.5
lab, n = ndimage.label(solid)
sizes = ndimage.sum(solid, lab, range(1, n + 1))
big = (lab == (np.argmax(sizes) + 1))
print("components", n, "biggest frac", big.mean())
# alpha outside dilated big component -> 0 (kills halo)
near = ndimage.binary_dilation(big, iterations=6)
alpha = np.where(near, alpha, 0)
# fill interior holes (eyes, mouth) fully opaque
filled = ndimage.binary_fill_holes(big)
alpha = np.where(filled, 1.0, alpha)
# erode slightly to remove dark fringe, then feather
alpha_img = Image.fromarray((alpha * 255).astype(np.uint8))
alpha_img = alpha_img.filter(ImageFilter.MinFilter(5))  # ~1px erode at 1600
alpha_img = alpha_img.filter(ImageFilter.GaussianBlur(1.2))
alpha = np.asarray(alpha_img).astype(np.float32) / 255.0
alpha = np.clip((alpha - 0.22) / 0.62, 0, 1)
alpha = np.where(filled, np.maximum(alpha, 0.999), alpha)
# colour-dilate: semi pixels take nearest solid colour (no dark fringe)
_, inds = ndimage.distance_transform_edt(alpha < 0.98, return_indices=True)
a = a[inds[0], inds[1]]
# decontaminate: bg ~ black, un-premultiply semi pixels
rgb = a.copy()
semi = (alpha > 0.02) & (alpha < 0.98)
for c in range(3):
    rgb[..., c] = np.where(semi, np.clip(a[..., c] / np.maximum(alpha, 0.12), 0, 255), a[..., c])
out = np.dstack([rgb, alpha * 255]).astype(np.uint8)
img = Image.fromarray(out, "RGBA")
bbox = img.getbbox()
print("bbox", bbox)
pad = 40
crop = img.crop((max(0, bbox[0]-pad), max(0, bbox[1]-pad), min(1600, bbox[2]+pad), min(1600, bbox[3]+pad)))
print("crop", crop.size)
# square 1024 canvas, mascot width ~88%
canvas = Image.new("RGBA", (1024, 1024), (0, 0, 0, 0))
target_w = 900
scale = target_w / crop.width
nw, nh = target_w, round(crop.height * scale)
resized = crop.resize((nw, nh), Image.LANCZOS)
canvas.alpha_composite(resized, ((1024-nw)//2, (1024-nh)//2))
canvas.save("/tmp/mascot-cutout.png")
# preview sheet: light, dark, checker + zoom edge crops
sheet = Image.new("RGB", (1536, 1024), (255, 255, 255))
for i, bg in enumerate([(255,255,255), (11,18,32), (240,240,240)]):
    tile = Image.new("RGBA", (512, 512), bg + (255,))
    if i == 2:
        for yy in range(0, 512, 32):
            for xx in range(0, 512, 32):
                if (xx//32 + yy//32) % 2:
                    tile.paste((190,190,190,255), (xx, yy, xx+32, yy+32))
    tile.alpha_composite(canvas.resize((512, 512), Image.LANCZOS))
    sheet.paste(tile.convert("RGB"), (i*512, 0))
# zoom: wing tip + top edge at 3x from full-res crop
zoom_src = crop.crop((0, int(crop.height*0.25), 420, int(crop.height*0.25)+300)).resize((768, 512), Image.NEAREST)
for i, bg in enumerate([(255,255,255), (11,18,32)]):
    tile = Image.new("RGBA", (768, 512), bg + (255,))
    tile.alpha_composite(zoom_src)
    sheet.paste(tile.convert("RGB"), (i*768, 512))
sheet.save("/tmp/mascot-preview.png")
print("alpha>0 frac", (alpha > 0.02).mean(), "semi frac", semi.mean())
