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

# 2 wallpapers for an iPhone (1290 x 2796)
W,H=1290,2796
dark=pattern(W,H,NAVY,NAVY2,(70,58,44),size=170,w=5,every=11)
dark.save('2-wallpaper-navy.png')
light=pattern(W,H,IVORY,(229,224,213),(225,208,172),size=170,w=5,every=11)
light.save('3-wallpaper-ivory.png')

# 4 description picture 640x360 (shows on the empty chat before Start)
dp=Image.new('RGB',(640,360),NAVY); put_mark(dp, 210, 320, 120)
d=ImageDraw.Draw(dp)
f=ImageFont.truetype(F+'Newsreader-Italic.ttf', 34); f2=ImageFont.truetype(F+'Poppins-Regular.ttf', 17)
t='Dhaka property, made simple'
d.text((320,250), t, font=f, fill=GOLD, anchor='mm')
d.text((320,300), 'MRA REAL ESTATE  ·  ZEROBRAIN', font=f2, fill=(200,205,220), anchor='mm')
dp.save('4-description-picture.png')
print('ok')
