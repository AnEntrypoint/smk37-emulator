import sys, numpy as np
b=open(sys.argv[1],'rb').read(); d=np.frombuffer(b[44:44+(len(b)-44)//4*4],'<i2').reshape(-1,2).astype(float)
print("LAB wav",len(d),"mean",d.mean(0),"rms",d.std(0),"most",abs(d).max(0))
print("LAB first",d[:48,0].astype(int).tolist())
x=d[:,0]-d[:,0].mean(); f=abs(np.fft.rfft(x*np.hanning(len(x)))); q=np.fft.rfftfreq(len(x),1/float(sys.argv[2]))
o=np.argsort(f)[::-1][:12]; print("LAB peaks",[(round(q[i],1),round(20*np.log10(f[i]/f.max()+1e-9),1)) for i in o])
n=len(d)//8; print("LAB rms over time",[round(d[i*n:(i+1)*n,0].std(),1) for i in range(8)])
