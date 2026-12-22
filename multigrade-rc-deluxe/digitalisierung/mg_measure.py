from mg_rc_profiles import *
from scipy.ndimage import map_coordinates,gaussian_filter1d
from scipy.interpolate import PchipInterpolator
def profiles(i):
    # coarse guide selects relevant area only, not the measured center
    if not i:
        xy=[(86,684),(410,683),(438,679),(474,655),(505,618),(553,555),(602,504),(681,406),(751,316),(814,254),(854,232),(886,221),(1003,218)]
    else:
        xy=[(98,683),(510,682),(550,681),(572,674),(590,647),(610,585),(636,468),(665,320),(683,267),(706,238),(745,225),(801,222),(998,217)]
    x,y=np.array(xy).T
    s=np.arange(x[0]-y[0],x[-1]-y[-1]+1.)
    b=PchipInterpolator(x-y,(x+y)/2)(s)
    z=np.arange(-16,16.01,.05)
    v=map_coordinates(raw[i],[(b-s/2)[:,None]+z,(b+s/2)[:,None]+z],order=1,cval=255)
    mask=v<110
    segment=[]
    for k in range(len(s)):
        a=np.flatnonzero(mask[k])
        groups=np.split(a,np.where(np.diff(a)>1)[0]+1)
        intervals=[]
        for group in groups:
            if len(group)<12:continue
            l,r=group[0],group[-1]
            if not l or r==len(z)-1:continue
            def edge(j,d):
                return z[j]+d*.05*(110-v[k,j])/(v[k,j+d]-v[k,j])
            intervals.append((edge(l,-1)+b[k],edge(r,1)+b[k]))
        segment.append(intervals)
    return s,b,segment
if __name__=='__main__':
    for i in (0,1):
        s,b,seg=profiles(i)
        print('s x y [normal distance from guide]')
        for j in range(0,len(s),10):
            if s[j]<-300 and j%100:continue
            if s[j]>695 and j%40:continue
            print('%4d %4d %4d'%(s[j],round(b[j]+s[j]*.5),round(b[j]-s[j]*.5)), ' '.join('%.1f:%.1f'%((l-b[j])*1.414,(r-b[j])*1.414) for l,r in seg[j]))
