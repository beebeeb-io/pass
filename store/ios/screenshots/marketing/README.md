App Store marketing screenshots for Pass iOS (1320x2868, APP_IPHONE_67). Raw screens come from ../en-US-69 (1320x2868,
iPhone 17 Pro Max, app 1.1.0); lift rectangles in build.py are pixels of the raw file. File name order is the store order.

    python3 build.py <workdir>
    PLAYWRIGHT_MODULE=<playwright>/index.mjs CHROME_PATH=<chrome> node render.mjs <workdir>
    copy <workdir>/<key>.png to out/, then: python3 -I ../upload.py out APP_IPHONE_67

Look (Guus 12-19): calm canvas, heavy headline, slim phone, one real UI element lifted out of the phone with a
Beebeeb-yellow glow behind it. Per picture `k` (scale) and `dy` (shift) keep the lift from cutting a line of text in half.

Since 1.2.0: `out-ipad/` (2752x2064, APP_IPAD_PRO_3GEN_129) and `out-duo/` (2853x2007) are from marketing, made from `ios/BeebeebPassUITests/StoreShots.swift`.
"06-import" is out of the store: it lifts other companies' names out of the screen. The texts in Dutch and German have no pictures of their own; the App Store shows the English ones.
