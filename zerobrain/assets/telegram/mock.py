from PIL import Image, ImageDraw, ImageFont
F='/home/claude/muneem/zerobrain/assets/design/'
R=ImageFont.truetype(F+'Poppins-Regular.ttf',15); B=ImageFont.truetype(F+'Poppins-SemiBold.ttf',15); S=ImageFont.truetype(F+'Poppins-Regular.ttf',12); H=ImageFont.truetype(F+'Poppins-SemiBold.ttf',16)
NAVY=(11,22,62)
def phone(wall, dark):
    W,Hh=430,932
    img=Image.open(wall).resize((W,Hh)); d=ImageDraw.Draw(img)
    head=(23,33,58) if dark else (250,250,250); ink=(255,255,255) if dark else (20,20,30); sub=(150,160,185) if dark else (120,120,130)
    d.rectangle([0,0,W,96],fill=head)
    photo=Image.open('1-bot-photo.png').resize((44,44)); m=Image.new('L',(44,44),0); ImageDraw.Draw(m).ellipse([0,0,43,43],fill=255)
    img.paste(photo,(W//2-22,30),m)
    d.text((W//2,86),'ZeroBrain by MRA',font=S,fill=ink,anchor='mm')
    bub=(35,46,78) if dark else (255,255,255); bink=(240,242,248) if dark else (25,25,35); mine=(46,92,160) if dark else (226,240,214); mink=(255,255,255) if dark else (25,25,35)
    def bubble(y, lines, right=False):
        w=max(d.textlength(t,font=f) for t,f in lines)+28; h=22*len(lines)+16
        x= W-16-w if right else 16
        d.rounded_rectangle([x,y,x+w,y+h],radius=16,fill=mine if right else bub)
        for i,(t,f) in enumerate(lines): d.text((x+14,y+9+22*i),t,font=f,fill=mink if right else bink)
        return y+h+10
    y=130
    y=bubble(y,[('Loan payment',R)],right=True)
    y=bubble(y,[('Your loan payment is Tk 78,400 a month.',B),('',R),('Price: 95 lakh',R),('Bank rate: 11%, for 20 years',R),('Down payment: 20%',R),('',R),('Rates change by bank; ask yours first.',S)])
    # inline buttons
    def btn(y,t):
        d.rounded_rectangle([16,y,W-16,y+38],radius=10,fill=(255,255,255,0) if False else ((46,58,92) if dark else (236,236,238)))
        d.text((W//2,y+19),t,font=R,fill=ink,anchor='mm'); return y+44
    for t in ['Rent or buy','Rental income','Back    ·    Home']: y=btn(y,t)
    # bottom keyboard
    d.rectangle([0,Hh-150,W,Hh],fill=head)
    xs=[(12,148),(150,286),(288,418)]
    for (a,b),t in zip(xs,['My day','Property','MRA']):
        d.rounded_rectangle([a,Hh-138,b,Hh-96],radius=10,fill=(46,58,92) if dark else (255,255,255))
        d.text(((a+b)//2,Hh-117),t,font=B,fill=ink,anchor='mm')
    d.rounded_rectangle([12,Hh-80,W-12,Hh-42],radius=19,fill=(35,46,78) if dark else (255,255,255))
    d.text((30,Hh-61),'Ask anything, or tap a button',font=R,fill=sub,anchor='lm')
    return img
a=phone('2-wallpaper-navy.png',True); b=phone('3-wallpaper-ivory.png',False)
c=Image.new('RGB',(430*2+40,932),(255,255,255)); c.paste(a,(0,0)); c.paste(b,(470,0)); c.save('5-preview-both.png')
