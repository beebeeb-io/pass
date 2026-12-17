// Frame numbers for the UI leg: renders design/pass-ext-2026-12/journey-a.html (the source of the frames/ PNGs) in headless
// Chromium and writes a class outline (tag.class WxH, a few levels) of each frame (#f01 ... #f66) to <out>/frames-px.json, so a
// capture's metrics (manifest.json) can be read next to the frame's own sizes.
//   bun run fidelity/ext/frame-px.ts --html <journey-a.html> [--out <dir>] [--only <regex on frame id>] [--depth <n>]
import '../guard.ts'
import { chromium } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'

const arg = (n: string) => { const i = process.argv.indexOf(n); return i < 0 ? undefined : process.argv[i + 1] }
const html = resolve(arg('--html') ?? '../../beebeeb.io/design/pass-ext-2026-12/journey-a.html')
const out = resolve(arg('--out') ?? 'fidelity/out/ext')
const only = arg('--only') ? new RegExp(arg('--only')!) : undefined
const depth = Number(arg('--depth') ?? 6)

const browser = await chromium.launch()
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } })
await page.goto('file://' + html)
await page.waitForTimeout(800)
const res = await page.evaluate(([d, re]) => {
  const rx = re ? new RegExp(re as string) : undefined
  const w = (e: Element, n: number, ox: number, oy: number): string => {
    const r = e.getBoundingClientRect()
    const cls = typeof e.className === 'string' && e.className ? '.' + e.className.trim().split(/\s+/).join('.') : (e.getAttribute('class') ? '.' + e.getAttribute('class')!.trim().split(/\s+/).join('.') : '')
    const txt = e.children.length ? '' : (e.textContent ?? '').trim().slice(0, 24)
    const fs = getComputedStyle(e).fontSize
    const own = '  '.repeat(n) + e.tagName.toLowerCase() + cls + ' ' + Math.round(r.width) + 'x' + Math.round(r.height) + ' @' + Math.round(r.x - ox) + ',' + Math.round(r.y - oy) + ' fs' + fs + (txt ? ' "' + txt + '"' : '')
    return own + '\n' + (n < (d as number) ? [...e.children].slice(0, 30).map((c) => w(c, n + 1, ox, oy)).join('') : '')
  }
  const o: Record<string, string> = {}
  for (const f of document.querySelectorAll('[id^="f"]')) {
    if (!/^f\d/.test(f.id) || (rx && !rx.test(f.id))) continue
    const r = f.getBoundingClientRect()
    o[f.id] = w(f, 0, r.x, r.y)
  }
  return o
}, [depth, only?.source ?? null] as const)
writeFileSync(join(out, 'frames-px.json'), JSON.stringify(res, null, 1))
console.log(`${Object.keys(res).length} frames -> ${join(out, 'frames-px.json')}`)
await browser.close()
