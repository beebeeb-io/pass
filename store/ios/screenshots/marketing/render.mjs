const { chromium } = await import(process.env.PLAYWRIGHT_MODULE);
import fs from 'fs';
const dir = process.argv[2];
const keys = JSON.parse(fs.readFileSync(dir + '/keys.json'));
const b = await chromium.launch({ executablePath: process.env.CHROME_PATH || undefined });
const p = await b.newPage({ viewport: { width: 1320, height: 2868 }, deviceScaleFactor: 1 });
for (const k of keys) {
  await p.goto('file://' + dir + '/' + k + '.html');
  await p.evaluate(() => document.fonts.ready);
  await p.waitForTimeout(300);
  await p.screenshot({ path: dir + '/' + k + '.png' });
}
await b.close();
