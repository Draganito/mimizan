"""Writes crates/mimizan-core/src/paper/multigrade.rs from Gradation-00-5.csv.

Also a reference evaluation that mirrors `Emulsion` in paper.rs; the pinned
fractions of its tests come from here. Needs numpy.
"""
import csv, math
from pathlib import Path
import numpy as np
HERE=Path(__file__).resolve().parent
CSV=HERE/'Gradation-00-5.csv'
MODULE=HERE.parent/'crates/mimizan-core/src/paper/multigrade.rs'
rows=list(csv.DictReader(open(CSV)))
def column(name):
    x=np.array([float(r['relative_log_exposure']) for r in rows if r[name]])
    d=np.array([float(r[name]) for r in rows if r[name]])
    return x,d
# Density of the line before its foot, read where the line is level.
BASE_AT={'density_00':(1.02,1.20),'density_5':(1.00,1.85)}
# The plateau, the paper's black. From a relative log exposure of about 3.6
# the strokes of both charts climb again, at the same exposure whatever the
# grade: that is not the emulsion's curve, and a table ends before it.
# Grade 5 ends where its stroke is level. Grade 00 ends where its stroke
# runs into the level strokes of the harder grades.
PLATEAU={'density_00':3.66,'density_5':3.42}
def chart(name,step,floor=0.01):
    x,d=column(name)
    lo,hi=BASE_AT[name]
    base=round(float(np.median(d[(x>=lo)&(x<=hi)])),4)
    n_end=int(round(PLATEAU[name]/step))
    grid=np.round(np.arange(0,n_end+1)*step,6)
    dens=np.round(np.interp(grid,x,d),4)
    top=dens[-1]
    frac=(dens-base)/(top-base)
    first=int(np.flatnonzero(frac>=floor)[0])
    if name=='density_5':
        # Level: nothing gained over the next 0.06, and not level a step before.
        ahead=lambda at: float(np.round(np.interp(at+0.06,x,d),4)-np.round(np.interp(at,x,d),4))
        assert ahead(PLATEAU[name])==0.0 and ahead(PLATEAU[name]-step)>0.0
    else:
        # The first step at which the stroke is under the others.
        status={float(r['relative_log_exposure']):r['status_00'] for r in rows}
        assert status[round(PLATEAU[name],3)]=='gemeinsam' and status[round(PLATEAU[name]-step,3)]=='Rand'
    return dict(start=float(grid[first]),step=step,base=base,density=dens[first:],x=x,d=d)
def logit(f): return math.log(f/(1-f))
class Emulsion:
    """Mirror of `Emulsion::on_chart` and `Emulsion::placed` in paper.rs."""
    def __init__(self,c,iso_r,speed_fraction=0.3,r_low=0.02,r_high=0.9):
        d=np.asarray(c['density'],float); self.n=len(d)
        top=d[-1]; f=(d-c['base'])/(top-c['base']); self.f=f
        h=c['step']
        delta=np.diff(f)/h
        m=np.zeros(self.n)
        for i in range(1,self.n-1):
            a,b=delta[i-1],delta[i]
            m[i]=0.0 if a<=0 or b<=0 else 2*a*b/(a+b)
        # Foot: the logit goes on in a straight line below the first entry.
        z=[logit(v) for v in f[:3]]
        self.foot_chart=(-3*z[0]+4*z[1]-z[2])/(2*h)
        m[0]=min(self.foot_chart*f[0]*(1-f[0]),3*delta[0])
        m[-1]=0.0
        self.m=m; self.h=h; self.x0=c['start']
        # Speed point and range on the chart's own axis.
        xs=self.solve(speed_fraction); self.chart_speed=xs
        self.chart_range=100*(self.solve(r_high)-self.solve(r_low))
        self.scale=iso_r/self.chart_range
    def chart_fraction(self,x):
        t=(x-self.x0)/self.h
        if t<=0:
            z=logit(self.f[0])+self.foot_chart*(x-self.x0)
            return 1/(1+math.exp(-z))
        if t>=self.n-1: return 1.0
        i=int(t); t-=i
        f0,f1,m0,m1=self.f[i],self.f[i+1],self.m[i]*self.h,self.m[i+1]*self.h
        return (1+2*t)*(1-t)**2*f0 + t*(1-t)**2*m0 + t*t*(3-2*t)*f1 + t*t*(t-1)*m1
    def solve(self,target):
        lo,hi=self.x0-5,self.x0+self.h*(self.n-1)
        for _ in range(200):
            mid=.5*(lo+hi)
            if self.chart_fraction(mid)<target: lo=mid
            else: hi=mid
        return .5*(lo+hi)
    def fraction(self,u):
        """u: log10 exposure from the speed point, on the program's axis."""
        return self.chart_fraction(self.chart_speed+u/self.scale)
HEADER='''//! The characteristic curves of Ilford Multigrade RC Deluxe, grade 00 and
//! grade 5, read from the two charts of the maker's data sheet.
//!
//! The charts are drawings, each 1183 × 828 px: a unit of relative log
//! exposure is 221 px, a unit of density 229 px, a stroke 5 px wide. Where
//! the stroke of a grade runs apart from the others its centre was taken
//! between its two edges, every pixel along it, and a smooth curve that
//! never falls laid through the centres; half of them lie within 0.2 px
//! of it, 95 in 100 within 0.6 px. Where strokes lie on each other the
//! centre is half a stroke from the edge of the band that is the grade's
//! own: grade 00 is the uppermost stroke at the foot of its chart, grade
//! 5 the lowest of its pair at the foot and on the plateau. On the plateau
//! of the first chart grade 00 is under the others; it is taken as the
//! stroke that runs on to the end. Where grade 00 crosses the other
//! grades, near a density of 0.6, the curve is laid between the stroke
//! it comes from and the stroke it leaves by.
//!
//! A table ends at the plateau, the paper's black. From a relative log
//! exposure of about 3.6 the strokes of both charts climb again, by four
//! pixels at the most, and at that same exposure whatever the grade, though
//! grade 3 has reached its shoulder at 2.6 and grade 5 at 2.9. That is no
//! part of an emulsion's curve. Grade 5 ends where its stroke is level,
//! grade 00 where it runs into the level strokes of the harder grades.
//!
//! The numbers are the drawing's, not a measurement of the paper: a pixel
//! is 0.0045 of log exposure and 0.0044 of density.
//!
//! Written by `multigrade-rc-deluxe/tabelle.py` from the digitised curves;
//! not to be edited by hand.

/// One curve of a chart.
pub(super) struct Chart {
    /// Relative log exposure of the first entry, as the chart counts it.
    pub start: f64,
    /// Log exposure from one entry to the next.
    pub step: f64,
    /// Density of the line before its foot: the paper's base and fog.
    pub base: f64,
    /// Density at each step, the base included. The first entry is where
    /// the stroke stands a hundredth of the way to its top, clear of the
    /// base line; the last is the plateau.
    pub density: &'static [f64],
}
'''
def rust(name,label,c):
    d=c['density']
    lines=['    density: &[']
    for i in range(0,len(d),8):
        lines.append('        '+' '.join('%.4f,'%v for v in d[i:i+8]))
    lines.append('    ],')
    return ('\n/// %s\n#[rustfmt::skip]\npub(super) const %s: Chart = Chart {\n    start: %.2f,\n    step: %.2f,\n    base: %.4f,\n'%(label,name,c['start'],c['step'],c['base'])
            +'\n'.join(lines)+'\n};\n')
def module(step=0.02):
    a=chart('density_00',step); b=chart('density_5',step)
    return (HEADER+rust('GRADE_00','Grade 00, the softest: the first chart, from %.2f to %.2f.'%(a['start'],a['start']+step*(len(a['density'])-1)),a)
            +rust('GRADE_5','Grade 5, the hardest: the second chart, from %.2f to %.2f.'%(b['start'],b['start']+step*(len(b['density'])-1)),b))

if __name__=='__main__':
    MODULE.write_text(module())
    print('written',MODULE)
    for name,iso in (('density_00',160),('density_5',50)):
        for step in (0.02,0.01):
            c=chart(name,step); e=Emulsion(c,iso)
            x,d=c['x'],c['d']; top=c['density'][-1]
            sel=(x>=c['start'])&(x<=PLATEAU[name])
            dense=np.array([e.chart_fraction(v) for v in x[sel]])*(top-c['base'])+c['base']
            err=np.abs(dense-np.minimum(d[sel],top))
            print(name,'step',step,'n',e.n,'start',c['start'],'base',c['base'],'top',top,'f0 %.4f'%e.f[0],
                  'interp err D max %.5f rms %.5f'%(err.max(),np.sqrt((err**2).mean())),
                  'chart R %.2f scale %.4f speed %.4f foot %.2f'%(e.chart_range,e.scale,e.chart_speed,e.foot_chart))
        c=chart(name,0.02); x,d=c['x'],c['d']; top=c['density'][-1]
        print(' logit of the foot (chart logH, f, logit, local slope):')
        prev=None
        for v in np.arange(c['start']-0.16,c['start']+0.30,0.02):
            f=(np.interp(v,x,d)-c['base'])/(top-c['base'])
            if f<=0: continue
            z=logit(f); print('  %.2f %.5f %.3f %s'%(v,f,z,'' if prev is None else '%.1f'%((z-prev)/0.02))); prev=z
