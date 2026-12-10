import zlib,struct,sys
n=1024
def px(x,y):
    cx=cy=n/2; dx=x-cx; dy=y-cy
    # rounded square
    r=n*0.22; hx=n*0.44
    ax=abs(dx)-(hx-r); ay=abs(dy)-(hx-r)
    inside = (max(ax,0)**2+max(ay,0)**2)**0.5 <= r
    if not inside: return (0,0,0,0)
    d=(dx*dx+dy*dy)**0.5
    if abs(d-n*0.26)<n*0.045: return (196,167,231,255)
    if d<n*0.075: return (246,193,119,255)
    return (25,23,36,255)
raw=b''.join(b'\x00'+b''.join(bytes(px(x,y)) for x in range(n)) for y in range(n))
def ch(t,d): 
    c=struct.pack('>I',len(d))+t+d
    return c+struct.pack('>I',zlib.crc32(t+d)&0xffffffff)
open(sys.argv[1],'wb').write(b'\x89PNG\r\n\x1a\n'+ch(b'IHDR',struct.pack('>IIBBBBB',n,n,8,6,0,0,0))+ch(b'IDAT',zlib.compress(raw,9))+ch(b'IEND',b''))
