import sys, os, json
from PIL import Image
RAW = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'en-US-69')
OUT = sys.argv[1]
os.makedirs(OUT, exist_ok=True)
RAW_W, RAW_H = 1320, 2868   # iPhone 17 Pro Max
# key, raw, headline lines, lift rect (x0,y0,x1,y1 in pixels of the raw file), theme, optional:
#   r = corner radius of the element in raw pixels, k = lift scale, dy = shift in raw pixels
# 01: the lift is moved down on purpose, over the row "Beebeeb Pass, Account": that word must not stand under "No account needed".
FRAMES = [
 ('01-offline','01-offline.png',['No account','needed'],(60,625,1260,1680),'light',dict(r=84,k=1.36,dy=185)),
 ('02-autofill','02-autofill.png',['Fills in','your logins'],(82,1671,1238,2144),'light',dict(r=84,dy=-16)),
 ('03-passkeys','03-passkey.png',['Passkeys','live here too'],(60,1511,1260,1744),'light',dict(dy=-6)),
 ('04-codes','04-login-code.png',['Codes,','built right in'],(60,1235,1260,1373),'dark',dict(r=69,dy=-8)),
 ('05-vault','05-vault.png',['Your logins,','only yours'],(60,2070,1260,2281),'light',dict(r=84,k=1.24,dy=-4)),
 ('06-import','06-import.png',['Bring your','logins with you'],(62,659,1254,1436),'dark',dict(k=1.35,dy=-64)),
 ('07-health','07-health.png',['Spot weak','passwords early'],(60,960,1260,2015),'light',dict(r=84,dy=14)),
 ('08-sharing','08-sharing.png',['Share with the','right person'],(62,707,1258,844),'light',{}),
]
# canvas geometry
W,H = 1320,2868
PHONE_W = 890           # screen width inside the bezel
BEZEL = 20
scr_k = PHONE_W/RAW_W
SCR_H = round(RAW_H*scr_k)
PHONE_TOP = 690
LIFT = 1.32             # lifted element scale relative to the screen
pages=[]
for key,raw,lines,box,theme,opt in FRAMES:
    im = Image.open(f'{RAW}/{raw}').convert('RGB')
    assert im.size == (RAW_W, RAW_H), (raw, im.size)
    k = opt.get('k', LIFT)
    im.save(f'{OUT}/{key}-screen.png')
    im.crop(box).save(f'{OUT}/{key}-lift.png')
    lw = round((box[2]-box[0])*scr_k*k)
    lh = round((box[3]-box[1])*scr_k*k)
    rad = max(56, round(opt.get('r', 0)*scr_k*k))
    # centre of the element on the canvas, where it sits in the screen
    cy = PHONE_TOP + BEZEL + ((box[1]+box[3])/2 + opt.get('dy', 0))*scr_k
    pages.append(dict(key=key,lines=lines,theme=theme,lw=lw,lh=lh,ly=round(cy-lh/2),rad=rad))
tpl = open(os.path.join(os.path.dirname(__file__),'frame.html')).read()
for p in pages:
    html = (tpl.replace('{{KEY}}',p['key']).replace('{{THEME}}',p['theme'])
            .replace('{{H1}}','<br>'.join(p['lines']))
            .replace('{{LW}}',str(p['lw'])).replace('{{LH}}',str(p['lh'])).replace('{{LY}}',str(p['ly'])).replace('{{LR}}',str(p['rad']))
            .replace('{{PW}}',str(PHONE_W)).replace('{{SH}}',str(SCR_H)).replace('{{PT}}',str(PHONE_TOP)).replace('{{BZ}}',str(BEZEL)))
    open(f"{OUT}/{p['key']}.html",'w').write(html)
json.dump([p['key'] for p in pages], open(f'{OUT}/keys.json','w'))
print(len(pages))
