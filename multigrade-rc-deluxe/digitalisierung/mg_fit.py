from mg_measure import *
from scipy.interpolate import BSpline
from scipy.optimize import lsq_linear

X=[[86.5,197.5,308,418.5,529.5,640.5,751.5,862.5,973,1083],
   [98,207.5,316.5,427,537.5,648,758.5,869,979.5,1089.5]]
Y=[[696,581,467.5,352.5,238.5,123.5],[695.5,582.5,467.5,353,238,123]]
def axes(i):
    sx,x0=np.polyfit(np.arange(10)/2,X[i],1)
    sy,y0=np.polyfit(np.arange(6)/2,Y[i],1)
    return x0,sx,y0,sy

def clipfit(s,target,stiffness):
    # Cubic B-spline in rotated pixel coordinates. Bound its derivative to keep
    # x strictly increasing and D nondecreasing, including the flat regions.
    k=3
    knots=np.r_[[s[0]]*3,np.arange(s[0],s[-1]-4,8),[s[-1]]*4]
    n=len(knots)-k-1
    basis=BSpline(knots,np.eye(n),k)
    g=np.array([np.mean(knots[j+1:j+4]) for j in range(n)])
    m=np.tri(n)*np.r_[1.,np.diff(g)]
    a=basis(s)@m
    w=stiffness*np.diff(np.eye(n-1),2,axis=0)*8
    a=np.vstack([a,np.column_stack((np.zeros(len(w)),w))])
    y=np.r_[target,np.zeros(len(w))]
    res=lsq_linear(a,y,bounds=(np.r_[-np.inf,np.full(n-1,-.47)],np.r_[np.inf,np.full(n-1,.5)]),method='bvls')
    assert res.success
    return BSpline(knots,m@res.x,k)

def fit(i):
    s,b,seg=profiles(i)
    def measure(j):
        t=s[j]
        if t<(-295 if i==0 else -195) or t>=(678 if i==0 else 506):
            return np.nan
        # The 00 label is outside the guide, occasionally in the profile.
        ranges=[(l,h) for l,h in seg[j] if l < b[j]+5 and h>b[j]-5]
        if not ranges:return np.nan
        if i==0 and t<=1:
            return ranges[0][0]
        return ranges[-1][1]
    edge=np.array([measure(j) for j in range(len(s))])
    ok=np.isfinite(edge)
    d=np.gradient(gaussian_filter1d(np.interp(s,s[ok],edge[ok]),8))
    # Width perpendicular to the stroke, from separated sections
    half=np.hypot(.5,d)*np.where(i==0,5.10,5.01)/np.sqrt(2)
    center=edge+np.where((i==0)&(s<=1),half,-half)
    separate=np.zeros(len(s),bool)
    for j,t in enumerate(s):
        if (not i and 115<=t<=646) or (i and -130<=t<=330):
            if not ok[j]:continue
            l,h=min(seg[j],key=lambda rg:abs(rg[1]-edge[j]))
            if 1.32*half[j]<h-l<2.67*half[j]:
                center[j]=(l+h)*.5
                separate[j]=True
    # Where strokes coincide, rely on their common band, not the outside
    # contour of another grade. Choose a smooth transition to the visible edge.
    def anchors(points,start,end):
        p,q=np.array(points).T
        mask=(s>=start)&(s<=end)
        # Straight segments between the points; the spline rounds the corners.
        center[mask]=np.interp(s[mask],p-q,(p+q)*.5)
    if not i:
        # Foot: 00 is the topmost stroke of the band, so its centre is the
        # band's upper edge (by coverage) plus half a stroke (5.0 px).
        anchors([(70,683.0),(270,683.0),(288,682.47),(312,682.07),(354,682.07),(381,681.67),(402,681.53),(408,681.27),(414,681.13),(420,680.85)],-700,-264)
        # Plateau: 00 arrives at the band's lower edge and is the stroke
        # that runs on to the end of the chart.
        anchors([(892,220.0),(920,219.35),(953,218.75),(985,218.1),(994,217.95),(1015,217.95)],676,800)
    else:
        # Grade 5 is the lower stroke of the pair: the band's lower edge
        # (by coverage) minus half a stroke, at the foot and on the plateau.
        anchors([(80,683.0),(256,683.0),(298,682.87),(520,682.87),(526,682.73),(532,682.6),(541,682.1)],-700,-141)
        anchors([(723,230.4),(735,227.9),(752,225.3),(766,224.07),(790,223.0),(808,222.47),(830,222.0),(895,221.75),(907,220.8),(922,220.0),(940,219.5),(961,219.0),(988,218.5),(1010,218.3)],506,800)
    ok=np.isfinite(center)
    center=np.interp(s,s[ok],center[ok])
    curve=clipfit(s,center,4.0 if not i else 6.5)
    normal=(curve(s)-center)/np.hypot(.5,curve(s,nu=1))/np.sqrt(2)
    x=curve(s)+s/2
    y=curve(s)-s/2
    print('axes',axes(i),'limits', x[[0,-1]], y[[0,-1]])
    for mask in [separate,~separate]:
        err=normal[mask]
        print('count',len(err),'abs. normal distance [px]',np.percentile(abs(err),[50,95,100]),'outliers',s[mask][abs(err)>1.5])
    return s,curve,separate,center
if __name__=='__main__':
    for i in (0,1):
        s,curve,sep,center=fit(i)
        x0,sx,y0,sy=axes(i)
        for j in range(0,len(s),12):
            if s[j]<-280 and j%120:continue
            t=s[j]
            x=curve(t)+t/2
            y=curve(t)-t/2
            d=curve(t,nu=1)
            print('%4d %6.1f %6.1f %.3f %.3f %.2f'%(t,x,y,(x-x0)/sx,(y-y0)/sy,(.5-d)/(.5+d)))
