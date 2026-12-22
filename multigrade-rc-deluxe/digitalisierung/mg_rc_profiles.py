from pathlib import Path
from PIL import Image
import numpy as np

src=Path(__file__).resolve().parent
paths=[src/name for name in ('Vorlage-1-Gradation-00-bis-3.png','Vorlage-2-Gradation-4-und-5.png')]
raw=[np.asarray(Image.open(p).convert('L'),float) for p in paths]
def spans(line,level=115):
    bins=np.flatnonzero(line<level)
    return [(g[0].item(),g[-1].item()) for g in np.split(bins,np.where(np.diff(bins)>1)[0]+1) if len(g)]
def desc(line,offset=0):
    return ' '.join(f'{a+offset}–{b+offset}' for a,b in spans(line))
if __name__=='__main__':
    for n,img in enumerate(raw):
        print(n,img.shape)
        for v in (np.median(img[113:586,:],axis=0),np.median(img[:,90:929],axis=1)):
            print([(a,b,round(np.average(np.arange(a,b+1),weights=255-v[a:b+1]).item(),3),v[a:b+1].astype(int).tolist()) for a,b in spans(v,245)])
        for y in range(590,185,-6):
            x0=300 if n==0 else 440
            x1=(680 if y>260 else 862) if not n else 680
            print(y,desc(img[y,x0:x1],x0))
        for x in list(range(100,360,40))+list(range(360,510,6))+list(range(590,875,8)):
            print('col',x,desc(img[178:600,x],178))
