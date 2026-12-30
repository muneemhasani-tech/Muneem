from PIL import Image, ImageDraw, ImageFont, ImageFilter
import math
NAVY=(11,22,62); NAVY2=(20,33,80); GOLD=(200,146,42); WHITE=(255,255,255); IVORY=(244,241,234)
F='/home/claude/muneem/zerobrain/assets/design/'
mark=Image.open(__import__('os').path.join(__import__('os').path.dirname(__file__), 'mark_mask.png')).convert('L')

def put_mark(img, width, cx, cy, color=WHITE, alpha=255):
    m=mark.resize((width, round(mark.height*width/mark.width)), Image.LANCZOS)
    if alpha<255: m=m.point(lambda v: v*alpha//255)
    layer=Image.new('RGB', m.size, color)
    img.paste(layer, (cx-m.width//2, cy-m.height//2), m)

def roof(d, x, y, s, fill, w):
    # MRA's roofline from the logo: main roof, chimney, second ridge
    d.line([(x, y+0.55*s), (x+0.42*s, y), (x+0.84*s, y+0.55*s)], fill=fill, width=w, joint='curve')
    d.line([(x+0.50*s, y+0.10*s), (x+0.60*s, y-0.02*s), (x+1.0*s, y+0.42*s)], fill=fill, width=w, joint='curve')
    d.line([(x+0.13*s, y+0.37*s), (x+0.13*s, y+0.12*s), (x+0.22*s, y+0.12*s), (x+0.22*s, y+0.25*s)], fill=fill, width=w, joint='curve')

def pattern(W, H, bg, line, accent, size=150, w=5, every=7):
    img=Image.new('RGB',(W,H),bg); d=ImageDraw.Draw(img)
    gx, gy = size*2.3, size*1.6
    r=0; n=0
    y=-size
    while y < H+size:
        x=-size + (gx/2 if r%2 else 0)
        while x < W+size:
            n+=1
            roof(d, x, y, size, accent if n%every==0 else line, w)
            x+=gx
        y+=gy; r+=1
    return img

# 1 profile photo 640x640 (Telegram shows it as a circle)
p=Image.new('RGB',(640,640),NAVY); put_mark(p, 380, 320, 312); 
d=ImageDraw.Draw(p); d.line([(262,456),(378,456)], fill=GOLD, width=3)
p.save('1-bot-photo.png')


def tagline(d, cx, y, size, ink, gold, plain='Own Dhaka property with ', key='certainty.'):
    """mrarealestatebd.com's headline: plain words, then the key word in gold italic (Newsreader)."""
    fp=ImageFont.truetype(F+'Poppins-Regular.ttf', size); fk=ImageFont.truetype(F+'Newsreader-Italic.ttf', int(size*1.22))
    w1=d.textlength(plain, font=fp); w2=d.textlength(key, font=fk); x=cx-(w1+w2)/2
    d.text((x,y), plain, font=fp, fill=ink, anchor='ls'); d.text((x+w1,y), key, font=fk, fill=gold, anchor='ls')

# 2 wallpapers for an iPhone (1290 x 2796): a soft gradient, MRA's logo as a large quiet watermark in the middle,
#   a thin gold rule under it, and the roofline pattern so faint it reads as texture. Bubbles sit on top of it all.
W,H=1290,2796
def gradient(top, bottom):
    g=Image.new('RGB',(1,H)); 
    for y in range(H):
        t=y/(H-1); g.putpixel((0,y), tuple(round(top[i]+(bottom[i]-top[i])*t) for i in range(3)))
    return g.resize((W,H))
def wallpaper(top, bottom, texture, mark_color, mark_alpha, rule, ink, gold, name):
    img=gradient(top, bottom)
    tex=pattern(W,H,(0,0,0),(255,255,255),(255,255,255),size=170,w=4,every=10**6).convert('L')
    img.paste(Image.new('RGB',(W,H),texture),(0,0),tex.point(lambda v: v*18//255))
    put_mark(img, 980, W//2, int(H*0.47), color=mark_color, alpha=mark_alpha)
    d=ImageDraw.Draw(img); y=int(H*0.47)+330
    d.line([(W//2-120,y),(W//2+120,y)], fill=rule, width=4)
    tagline(d, W//2, y+110, 46, ink, gold)
    fs=ImageFont.truetype(F+'Poppins-Regular.ttf', 30)
    d.text((W//2, y+190), 'VERIFIED PROPERTY BROKERAGE', font=fs, fill=ink, anchor='mm')
    img.save(name)
wallpaper((16,30,78),(7,15,44),(60,80,140),(255,255,255),26,(122,98,52),(64,78,120),(140,112,60),'2-wallpaper-navy.png')
wallpaper((247,244,238),(236,231,220),(196,186,164),(11,22,62),30,(200,160,90),(196,190,176),(206,170,104),'3-wallpaper-ivory.png')

# 4 description picture 640x360 (shows on the empty chat before Start)
dp=Image.new('RGB',(640,360),NAVY); put_mark(dp, 210, 320, 120)
d=ImageDraw.Draw(dp)
f=ImageFont.truetype(F+'Newsreader-Italic.ttf', 34); f2=ImageFont.truetype(F+'Poppins-Regular.ttf', 17)
tagline(d, 320, 262, 26, WHITE, GOLD)
d.text((320,308), 'MRA REAL ESTATE  ·  ZEROBRAIN', font=f2, fill=(200,205,220), anchor='mm')
dp.save('4-description-picture.png')
print('ok')
