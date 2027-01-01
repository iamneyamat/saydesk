---
name: photoshop
description: everything in Adobe Photoshop with exact commands instead of clicks: layers, text, cut-outs, colour, export
words: photoshop, ps, psd, ফটোশপ
---
If Photoshop is in the list of programs you can work inside, use its tools. Else drive it with a run script; it opens by itself and the user sees it happen. Not installed (no Photoshop under your programs): say so in one sentence and make the design as SVG + PNG instead.
$ps = New-Object -ComObject Photoshop.Application; $ps.Visible = $true
$js = @'
app.displayDialogs = DialogModes.NO; app.preferences.rulerUnits = Units.PIXELS; app.preferences.typeUnits = TypeUnits.PIXELS;
var d = app.documents.add(1080, 1350, 72, "poster", NewDocumentMode.RGB, DocumentFill.WHITE);
function rgb(h){var c=new SolidColor();c.rgb.hexValue=h;return c;}
function text(name,s,x,y,size,font,hex){var l=d.artLayers.add();l.kind=LayerKind.TEXT;l.name=name;var t=l.textItem;t.contents=s;t.size=new UnitValue(size,"px");t.font=font;t.color=rgb(hex);t.position=[x,y];return l;}
function place(path,name){var a=new ActionDescriptor();a.putPath(charIDToTypeID("null"),new File(path));a.putEnumerated(charIDToTypeID("FTcs"),charIDToTypeID("QCSt"),charIDToTypeID("Qcsa"));executeAction(charIDToTypeID("Plc "),a,DialogModes.NO);var l=d.activeLayer;l.name=name;return l;}
function box(l,x,y,w){var b=l.bounds;var s=w/(b[2].value-b[0].value)*100;l.resize(s,s,AnchorPosition.TOPLEFT);b=l.bounds;l.translate(x-b[0].value,y-b[1].value);}
function area(name,x,y,w,h,hex){var l=d.artLayers.add();l.name=name;d.selection.select([[x,y],[x+w,y],[x+w,y+h],[x,y+h]]);d.selection.fill(rgb(hex));d.selection.deselect();return l;}
// ... the work ...
d.layers.length + " layers";
'@
$ps.DoJavaScript($js)
- JavaScript here is ES3: var only, no arrow functions, no template strings. Paths with forward slashes. Bangla or other letters: write them as \u09xx.
- t.font is the PostScript name ("ArialMT", "Arial-BoldMT", "SegoeUI-Bold"). Find it: for(i..app.fonts.length) app.fonts[i].name / .postScriptName. t.position is the base line of the first line, not its top.
- place() takes PNG, JPG, SVG, PSD and keeps them as smart objects. Gradients, round boxes and icons: make them as SVG and place them.
- Cut out a person or product: select the layer, then executeAction(stringIDToTypeID("autoCutout"), (function(){var a=new ActionDescriptor();a.putBoolean(stringIDToTypeID("sampleAllLayers"),false);return a;})(), DialogModes.NO); then a mask: var m=new ActionDescriptor();m.putClass(charIDToTypeID("Nw  "),charIDToTypeID("Chnl"));var r=new ActionReference();r.putEnumerated(charIDToTypeID("Chnl"),charIDToTypeID("Chnl"),charIDToTypeID("Msk "));m.putReference(charIDToTypeID("At  "),r);m.putEnumerated(charIDToTypeID("Usng"),charIDToTypeID("UsrM"),charIDToTypeID("RvlS"));executeAction(charIDToTypeID("Mk  "),m,DialogModes.NO);
- Light and colour on a pixel layer: l.adjustBrightnessContrast(b,c); l.adjustLevels(0,245,1.1,0,255); l.adjustCurves([[0,0],[64,58],[192,200],[255,255]]); l.applyGaussianBlur(r); l.applyUnSharpMask(80,1.2,2). Duplicate the layer first: the original stays.
- l.opacity, l.blendMode=BlendMode.MULTIPLY, l.move(other,ElementPlacement.PLACEAFTER), d.layerSets.add() for groups.
- Save: d.saveAs(new File("C:/.../poster.psd"),new PhotoshopSaveOptions(),true); PNG: d.saveAs(new File("C:/.../poster.png"),new PNGSaveOptions(),true,Extension.LOWERCASE).
- See your work: save a PNG, then look with "beside" the reference. Everything in one undo step: d.suspendHistory("SayDesk","main()").
- "Call was rejected by callee": Photoshop is busy or has a window open. Look at the screen, close that window, try again once.
