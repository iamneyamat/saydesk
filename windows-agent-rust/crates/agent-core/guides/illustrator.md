---
name: illustrator
description: vector work in Adobe Illustrator with exact commands: logos, icons, print files
words: illustrator, ইলাস্ট্রেটর
---
Drive it with a run script: $ai = New-Object -ComObject Illustrator.Application; $ai.DoJavaScript($js). Not installed: make an SVG instead; Illustrator opens it later with all parts editable.
ES3 JavaScript: var d=app.documents.add(DocumentColorSpace.RGB,1080,1080); y counts UPWARDS from the bottom of the artboard.
- Colour: var c=new RGBColor();c.red=11;c.green=61;c.blue=46;
- Shapes: d.pathItems.rectangle(top,left,w,h); d.pathItems.roundedRectangle(top,left,w,h,rx,ry); d.pathItems.ellipse(top,left,w,h); var p=d.pathItems.add();p.setEntirePath([[x,y],...]);p.closed=true; then p.filled=true;p.fillColor=c;p.stroked=false;p.name="sun".
- Text: var t=d.textFrames.add();t.contents="...";t.textRange.characterAttributes.size=60;t.textRange.characterAttributes.textFont=app.textFonts.getByName("Arial-BoldMT");t.textRange.characterAttributes.fillColor=c;t.position=[left,top]; outlines for print: t.createOutline().
- Bring in an SVG or picture: var g=d.groupItems.createFromFile(new File("C:/.../fish.svg"));g.width=300;g.position=[left,top]; photos: var i=d.placedItems.add();i.file=new File(path).
- Save: d.saveAs(new File("C:/.../x.ai")); SVG: d.exportFile(new File(path),ExportType.SVG,new ExportOptionsSVG()); PNG: var o=new ExportOptionsPNG24();o.artBoardClipping=true;o.horizontalScale=o.verticalScale=200;d.exportFile(new File(path),ExportType.PNG24,o); PDF for print: d.saveAs(new File("C:/.../x.pdf"),new PDFSaveOptions()).
Look at the PNG beside the reference before you finish.
