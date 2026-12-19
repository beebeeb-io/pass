import sys, os, json
from PIL import Image
RAW = os.path.expanduser('~/code/bb-worktrees/pil-rc/store/ios/screenshots/en-US')
OUT = sys.argv[1]
os.makedirs(OUT, exist_ok=True)
f = 4.02
# key, raw, headline lines, lift rect (sheet coords), theme, lift background
FRAMES = [
 ('01-vault','01-vault.png',['Your logins,','only yours'],(13,221,287,268),'light'),
 ('02-autofill','02-autofill.png',['Fills in','one tap'],(13,126,287,172),'light'),
 ('03-codes','03-login-totp.png',['Codes,','built right in'],(13,308,287,340),'dark'),
 ('04-passkeys','04-passkey.png',['Passkeys','live here too'],(13,345,287,400),'light'),
 ('05-health','07-health.png',['Spot weak','passwords early'],(12,110,288,172),'light'),
 ('06-import','06-import.png',['Move in','from any app'],(16,174,284,246),'dark'),
 ('07-sharing','08-sharing.png',['Share with the','right person'],(13,218,287,342),'light'),
 ('08-offline','05-welcome.png',['No account','needed'],(16,244,284,390),'light'),
]
# canvas geometry
W,H = 1320,2868
PHONE_W = 890           # screen width inside the bezel
BEZEL = 20
scr_k = PHONE_W/1206
SCR_H = round(2622*scr_k)
PHONE_TOP = 690
LIFT = 1.32             # lifted element scale relative to the screen
pages=[]
for key,raw,lines,(a,b,c,d),theme in FRAMES:
    im = Image.open(f'{RAW}/{raw}').convert('RGB')
    im.save(f'{OUT}/{key}-screen.png')
    box=(round(a*f),round(b*f),round(c*f),round(d*f))
    im.crop(box).save(f'{OUT}/{key}-lift.png')
    lw = round((box[2]-box[0])*scr_k*LIFT)
    lh = round((box[3]-box[1])*scr_k*LIFT)
    # centre of the element on the canvas, where it sits in the screen
    cy = PHONE_TOP + BEZEL + (box[1]+box[3])/2*scr_k
    pages.append(dict(key=key,lines=lines,theme=theme,lw=lw,lh=lh,ly=round(cy-lh/2)))
tpl = open(os.path.join(os.path.dirname(__file__),'frame.html')).read()
for p in pages:
    html = (tpl.replace('{{KEY}}',p['key']).replace('{{THEME}}',p['theme'])
            .replace('{{H1}}','<br>'.join(p['lines']))
            .replace('{{LW}}',str(p['lw'])).replace('{{LH}}',str(p['lh'])).replace('{{LY}}',str(p['ly']))
            .replace('{{PW}}',str(PHONE_W)).replace('{{SH}}',str(SCR_H)).replace('{{PT}}',str(PHONE_TOP)).replace('{{BZ}}',str(BEZEL)))
    open(f"{OUT}/{p['key']}.html",'w').write(html)
json.dump([p['key'] for p in pages], open(f'{OUT}/keys.json','w'))
print(len(pages))
