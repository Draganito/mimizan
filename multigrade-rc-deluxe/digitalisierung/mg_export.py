from mg_fit import *
from base64 import b64encode
from scipy.optimize import brentq
import csv,subprocess,io,json
from zipfile import ZipFile, ZIP_DEFLATED
from xml.etree import ElementTree as ET
from PIL import ImageDraw
root=Path(__file__).resolve().parent.parent
root.mkdir(exist_ok=True)
colors=['#ff4024','#00baff']
names=['00','5']
grades=[]
details=[]
out=[]
previews=[]
bases=[]
ends=[]
for i,name in enumerate(names):
    s,f,sep,measured=fit(i)
    x0,sx,y0,sy=axes(i)
    def xy(t):
        return np.stack([f(t)+t*.5,f(t)-t*.5],axis=-1)
    def slope(t):
        return np.stack([f(t,nu=1)+.5,f(t,nu=1)-.5],axis=-1)
    def invert(x):
        return brentq(lambda t: xy(t)[0]-x,s[0],s[-1])
    lo=s[0] if xy(s[0])[0]>x0 else invert(x0)
    hi=s[-1]
    # The curve ends where its centre leaves the drawn stroke.
    probe=np.linspace(lo,hi,30000)
    inked=map_coordinates(raw[i],xy(probe)[:,::-1].T,order=1)<100
    hi=probe[np.flatnonzero(inked)[-1]]
    assert inked[np.searchsorted(probe,lo+40):np.flatnonzero(inked)[-1]].all()
    grid=np.unique(np.r_[lo,f.t[(f.t>lo)&(f.t<hi)],hi])
    start=np.array([x0,xy(lo)[1]])
    def fmt(p):
        return '%.5f %.5f'%tuple(p+.5)
    path='M '+fmt(start)
    if xy(lo)[0]>x0:
        path+=' L '+fmt(xy(lo))
    for a,b in zip(grid[:-1],grid[1:]):
        c1=xy(a)+slope(a)*(b-a)/3
        c2=xy(b)-slope(b)*(b-a)/3
        path+=' C '+' '.join(map(fmt,[c1,c2,xy(b)]))
    rgb=colors[i]
    orig=Image.open(paths[i]).convert('RGB')
    w,h=orig.size
    base=root/('Gradation-'+name)
    svg=base.with_suffix('.svg')
    svg.write_text(f'''<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape" width="{w}" height="{h}" viewBox="0 0 {w} {h}">
<title>New Multigrade RC Deluxe – Gradation {name}</title>
<desc>Relative Log Exposure, Density. Geglättete Digitalisierung. Überlagerte Abschnitte rekonstruiert; Zuordnung siehe CSV. x = {x0+.5:.7f} + {sx:.7f} logH; y = {y0+.5:.7f} − {-sy:.7f} D.</desc>
<g inkscape:groupmode="layer" inkscape:label="Original" id="original"><image width="{w}" height="{h}" xlink:href="data:image/png;base64,{b64encode(paths[i].read_bytes()).decode()}"/></g>
<g inkscape:groupmode="layer" inkscape:label="Gradation {name}" id="gradation-{name}"><path d="{path}" stroke="{rgb}" stroke-width="2.2" stroke-linecap="round" fill="none"/></g>
</svg>''')
    ET.parse(svg)
    out.append(svg)
    scale=4
    bg=orig.resize((w*scale,h*scale),Image.Resampling.LANCZOS)
    samples=np.linspace(lo,hi,30000)
    pixels=xy(samples)
    # Transparent supersampled stroke in the exact coordinate frame of the SVG.
    line=np.vstack([start,pixels])+.5
    assert np.all(np.diff(line[:,0])>=-1e-7) and np.all(np.diff(line[:,1])<=1e-7)
    cairo='''
import cairo,json,sys
w,h,k,p=json.load(sys.stdin)
surface=cairo.ImageSurface(cairo.FORMAT_A8,w*k,h*k)
ctx=cairo.Context(surface)
ctx.scale(k,k)
ctx.set_line_width(2.2)
ctx.set_line_cap(cairo.LINE_CAP_ROUND)
ctx.set_line_join(cairo.LINE_JOIN_ROUND)
ctx.move_to(*p[0])
for xy in p[1:]:ctx.line_to(*xy)
ctx.stroke()
surface.flush()
sys.stdout.buffer.write(surface.get_data())
'''
    mask=Image.frombytes('L',bg.size,subprocess.check_output(['/usr/bin/python3','-c',cairo],input=json.dumps([w,h,scale,line.tolist()]).encode()))
    bg.paste(rgb,(0,0,*bg.size),mask)
    png=base.with_suffix('.png')
    bg.save(png,dpi=(400,400))
    out.append(png)
    previews.append(bg.resize((w,h),Image.Resampling.LANCZOS))
    # Independent check: samples along the true normal of the final curve.
    coords=xy(s)
    tangent=slope(s)
    normal=np.column_stack([-tangent[:,1],tangent[:,0]]) / np.linalg.norm(tangent,axis=1)[:,None]
    z=np.linspace(-7,7,281)
    pts=coords[:,None,:]+z[None,:,None]*normal[:,None,:]
    intensity=map_coordinates(raw[i],pts[...,::-1].transpose(2,0,1),order=1)
    check=[]
    for k,row in enumerate(intensity):
        if not sep[k]:continue
        l=np.where(row[:140]>=110)[0]
        r=np.where(row[140:]>=110)[0]
        if len(l)==0 or len(r)==0: continue
        l=l[-1]
        r=r[0]+140
        def edge(j,o):
            return z[j]+.05*o*(110-row[j])/(row[j+o]-row[j])
        a,b=edge(l,1),edge(r,-1)
        if 3.5<b-a<6.6:
            check.append(abs((a+b)*.5))
    ink=map_coordinates(raw[i],(line[:,::-1]-.5).T,order=1)
    print('normal check',len(check),np.percentile(check,[50,95,100]),'ink',ink.max())
    assert np.max(ink)<110
    logH=np.arange(int(np.floor((xy(hi)[0]-x0)/sx*1000))+1)/1000
    ts=np.interp(x0+sx*logH,pixels[:,0],samples)
    D=(xy(ts)[:,1]-y0)/sy
    assert np.all(np.diff(D)>-1e-10)
    def status(t):
        if i==0:
            if t<=-264 or t>=676:return 'gemeinsam'
            if -19<t<21:return 'Kreuzung'
            if 135<=t<=638:return 'getrennt'
        else:
            if t<=-141 or t>=506:return 'gemeinsam'
            if -121<=t<=254:return 'getrennt'
        return 'Rand'
    grades.append([(f'{d:.6f}',status(t)) for d,t in zip(D,ts)])
    details.append(f'Gradation {name}: logH = 0 … {logH[-1]:.3f}; x = {x0:.5f} + {sx:.5f} · logH; y = {y0:.5f} − {-sy:.5f} · D.\n  {len(check)} auswertbare Querprofile: Median {np.median(check):.2f} px, 95. Perzentil {np.percentile(check,95):.2f} px.')
    bases.append(float(np.interp(1.10 if i==0 else 1.70,logH,D))); ends.append(float(D[-1]))
    print('CSV range',logH[-1],D[0],D[-1],'base',bases[-1])
    del bg,mask
dest=root/'Gradation-00-5.csv'
with dest.open('w',newline='') as fi:
    wr=csv.writer(fi)
    wr.writerow(['relative_log_exposure','density_00','density_5','status_00','status_5'])
    for n in range(max(map(len,grades))):
        a,b=[g[n] if n<len(g) else ('','') for g in grades]
        wr.writerow([f'{n/1000:.3f}',a[0],b[0],a[1],b[1]])
out.append(dest)
notes=root/'Hinweise.txt'
notes.write_text('''NEW MULTIGRADE RC DELUXE – Gradationen 00 und 5

Die PNGs zeigen die digitalisierte Kurve auf der jeweiligen Originalzeichnung
in vierfacher Kantenlänge. In den SVGs sind die unveränderte Vorlage und die
Gradation getrennte Ebenen. Die Vektorkurve ist ein kubischer Bézierpfad.

CSV: Spalte 1 = relative logarithmische Belichtung (logH) wie im Diagramm,
Spalten 2 und 3 = optische Dichte D einschließlich Grunddichte, kein Abzug.
Dezimalpunkt, Komma als Trennzeichen. Leere Zellen: außerhalb des sichtbaren
Kurvenzugs. Beide Kurven enden am jeweils letzten sichtbaren Linienband.
Die Schrittweite 0.001 ist ein Interpolationsraster, keine Messgenauigkeit.

status_00 und status_5 beschreiben die Zuordnung abschnittsweise:
  getrennt   – überwiegend isolierter Strich, Mitte aus beiden Flanken
  Rand       – teilweise überdeckt, Mitte aus Außenkante und Strichbreite
  Kreuzung   – Zuordnung im Schnittbereich aus dem Kurvenverlauf geschätzt
  gemeinsam  – Fuß oder oberes Plateau, wo mehrere Striche aufeinanderliegen:
               Mitte aus der Bandkante und der halben Strichbreite (5,0 px).
               00 ist am Fuß der oberste Strich des Bands, 5 im zweiten Bild
               am Fuß und auf dem Plateau der unterste. Auf dem Plateau des
               ersten Bilds ist 00 verdeckt; der Verlauf bis zum Strichende
               ist dort geschätzt.

Grundlage: zwei bereitgestellte PNGs, jeweils 1183 × 828 px. Beide Achsen
je Bild separat linear an alle Rasterlinien angepasst. Indizes x,y ab 0
an den Pixelmitten, Ursprung links oben. Die SVG-Koordinaten sind um 0.5
versetzt. Querprofile der schwarzen Linien, typische Strichbreite etwa 5 px.
Gradation 00 verläuft unterhalb des Schnitts auf der linken, oberhalb auf der
rechten Seite der Kurvenschar. Gradation 5 ist der rechte Ast im zweiten Bild.
Geglättete, monoton nicht fallende kubische Splines. Keine Hersteller-Messdaten.

Grunddichte unmittelbar vor dem Kurvenfuß: 00 D = {b0:.4f}, 5 D = {b1:.4f}.
Links davon (logH < 0,9) liegen beide Linien rund 1 px tiefer; diese Stufe
steckt in beiden Zeichnungen. Dichte am Strichende: 00 D = {e0:.4f},
5 D = {e1:.4f}.

Im Programm (crates/mimizan-core/src/paper/multigrade.rs, geschrieben von
tabelle.py aus der CSV) endet jede Kurve am Plateau, dem Schwarz des Papiers:
00 bei logH = 3,66 (D = 2,0799), 5 bei logH = 3,42 (D = 2,0704). Ab etwa
logH = 3,6 steigen die Striche beider Zeichnungen noch einmal an, bei
derselben Belichtung unabhängig von der Gradation; dieser Anstieg gehört
nicht zur Kurve einer Emulsion und steht nicht in der Tabelle.

Neu erzeugen: digitalisierung/mg_export.py (Python mit numpy, scipy, Pillow;
pycairo im System-Python) schreibt PNG, SVG, CSV und diese Datei aus den
beiden Vorlagen in digitalisierung/. Danach schreibt tabelle.py die Tabelle
des Programms. Im Repository liegen die Skripte, die CSV und diese Datei.
Die beiden Vorlagen (Vorlage-1-Gradation-00-bis-3.png und
Vorlage-2-Gradation-4-und-5.png) und die Bilder, die die Zeichnungen des
Herstellers enthalten, liegen dort nicht.

Kontrolle: absoluter Abstand der digitalisierten Kurve von der Strichmitte,
senkrecht zur Kurventangente in trennbaren Abschnitten (Originalpixel).
Das ist eine Prüfung der Deckung im Bild, keine absolute Dichtegenauigkeit.
'''.format(b0=bases[0],b1=bases[1],e0=ends[0],e1=ends[1])+'\n'.join(details)+'\n')
out.append(notes)
with ZipFile(root/'Multigrade-RC-Deluxe.zip','w',compression=ZIP_DEFLATED) as z:
    for p in out:z.write(p,p.name)
    assert z.testzip() is None
from PIL import ImageFont
preview=Image.new('RGB',(1070,640),'white')
draw=ImageDraw.Draw(preview)
font=ImageFont.truetype('/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf',21)
for i,(p,box) in enumerate(zip(previews,[(361,123,935,699),(438,123,874,699)])):
    x=17 if i==0 else 617
    preview.paste(p.crop(box),(x,46))
    draw.line((x,24,x+34,24),fill=colors[i],width=4)
    draw.text((x+45,23),'Gradation '+names[i],font=font,anchor='lm',fill='#1a1a1a')
preview.save(root/'Ausschnitte.png')
