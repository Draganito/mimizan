from mg_fit import *
def band(i,x,ymid,span=30):
    col=raw[i][:,x]; cov=1-col/255
    a=ymid
    while a>ymid-span and col[a-1]<250: a-=1
    b=ymid
    while b<ymid+span and col[b+1]<250: b+=1
    top=(ymid+.5)-cov[a:ymid+1].sum()
    bot=(ymid-.5)+cov[ymid:b+1].sum()
    return top,bot
def grid(i,x): return min(abs(x-g) for g in X[i])<4
if __name__=='__main__':
    for i,(xs,guess) in enumerate([(range(90,470,6),None),(range(100,580,6),None)]):
        x0,sx,y0,sy=axes(i)
        print('chart',i,'base region: x logH top bottom thickness')
        for x in xs:
            if grid(i,x): continue
            # locate darkest row near baseline
            col=raw[i][640:692,x]; ymid=640+int(np.argmin(col+np.abs(np.arange(52)-43)*1e-3)) if col.min()<5 else None
            if ymid is None: continue
            # walk to centre of black run
            r=ymid
            while raw[i][r+1,x]<5: r+=1
            q=ymid
            while raw[i][q-1,x]<5: q-=1
            t,b=band(i,x,(q+r)//2)
            print('%4d %.3f  %.2f %.2f  %.2f'%(x,(x-x0)/sx,t,b,b-t))
        print('chart',i,'plateau: x logH top bottom thickness')
        for x in range(700,1004,6):
            if grid(i,x): continue
            col=raw[i][205:232,x]
            if col.min()>5: continue
            ymid=205+int(np.argmin(col)); r=ymid
            while raw[i][r+1,x]<5: r+=1
            t,b=band(i,x,(ymid+r)//2)
            print('%4d %.3f  %.2f %.2f  %.2f'%(x,(x-x0)/sx,t,b,b-t))
