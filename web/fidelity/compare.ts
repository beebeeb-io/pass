// Builds out/compare/<id>.html (current | frame, side by side, light and dark, notes) + index.html, and UNDRAWN.md.
// Needs out/current (run capture.ts first). Usage: bun run fidelity/compare.ts [--current DIR] [--frames DIR]
import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { FRAME_MAP } from './frames.ts'

const here = dirname(fileURLToPath(import.meta.url))
const arg = (k: string, d: string) => { const i = process.argv.indexOf(k); return i > 0 ? resolve(process.argv[i + 1]) : d }
const CUR = arg('--current', join(here, 'out/current'))
const FRAMES = (() => { const i = process.argv.indexOf('--frames'); if (i < 0 || !process.argv[i + 1]) { console.error('--frames DIR is required (the folder of design frame PNGs)'); process.exit(2) } return resolve(process.argv[i + 1]) })()
const OUT = join(here, 'out/compare')
type Shot = { theme: string; width: number; viewport: string; file: string }
type St = { id: string; group: string; screen: string; state: string; status: string; reason?: string; shots: Shot[] }
const man = JSON.parse(readFileSync(join(CUR, 'manifest.json'), 'utf8')) as { states: St[] }
const esc = (s: string) => s.replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]!)

const CSS = `<style>body{font:14px system-ui;margin:16px 24px;background:#f6f6f4;color:#222}h2{margin:24px 0 8px;font-size:15px}.meta{color:#555;margin:2px 0}.ok{color:#176a2e}.warn{color:#a4400b}
.row{display:flex;gap:12px;align-items:flex-start;margin-bottom:12px}.row figure{flex:1 1 0;min-width:0;margin:0}.row.mob figure{flex:0 1 390px}
figcaption{font-size:12px;color:#666;margin-bottom:3px}img{width:100%;height:auto;border:1px solid #ccc;display:block;background:#fff}.row.mob img{max-width:393px}
.missing{border:1px dashed #b55;padding:40px 12px;color:#a33;text-align:center}textarea{width:100%;display:block;margin-top:4px}table{border-collapse:collapse;width:100%}td{padding:3px 8px;border-bottom:1px solid #ddd}tr.und{background:#fff1e6}</style>`

rmSync(OUT, { recursive: true, force: true }); mkdirSync(join(OUT, 'img'), { recursive: true })
const copied = new Set<string>()
const take = (dir: string, file: string): string | null => {
  const src = join(dir, file); if (!existsSync(src)) return null
  const key = (dir === CUR ? 'c-' : 'f-') + file
  if (!copied.has(key)) { copyFileSync(src, join(OUT, 'img', key)); copied.add(key) }
  return 'img/' + key
}
const pane = (title: string, src: string | null, note = '') =>
  `<figure><figcaption>${esc(title)}</figcaption>${src ? `<img src="${src}" alt="${esc(title)}">` : `<div class="missing">${esc(note || 'no image')}</div>`}</figure>`

const problems: string[] = []
const ids = new Set(man.states.map((s) => s.id))
for (const k of Object.keys(FRAME_MAP)) if (!ids.has(k)) problems.push(`frames.ts has "${k}" which is not in the manifest`)
const rows: { s: St; frames: string[]; nearest?: string; why?: string }[] = []

for (const s of man.states) {
  const e = FRAME_MAP[s.id]
  if (!e) { problems.push(`no map entry for ${s.id}`); continue }
  const shown = e.frames.length ? e.frames : e.nearest ? [e.nearest] : []
  if (!shown.length) problems.push(`${s.id}: neither frame nor nearest`)
  rows.push({ s, frames: e.frames, nearest: e.nearest, why: e.why })
  const shot = (t: string, w: number) => s.shots.find((x) => x.theme === t && x.width === w)?.file
  const body: string[] = []
  for (const theme of ['light', 'dark']) {
    const sfx = theme === 'dark' ? '-dark' : ''
    body.push(`<h2>${theme} - desktop 1440 vs macOS frame${shown.length > 1 ? 's' : ''}</h2>`)
    for (const f of shown) {
      const cur = shot(theme, 1440), fr = take(FRAMES, `${f}${sfx}.png`)
      if (!fr) problems.push(`${s.id}: frame image ${f}${sfx}.png missing`)
      body.push(`<div class="row">${pane(`current ${theme} 1440x900`, cur ? take(CUR, cur) : null, s.status === 'unreachable' ? `unreachable in capture: ${s.reason ?? ''}` : 'not captured')}${pane(`${f}${e.frames.length ? '' : ' (nearest, state undrawn)'} ${theme}`, fr)}</div>`)
    }
  }
  const mob = shot('light', 390)
  if (mob) {
    body.push('<h2>mobile 390x844 vs iOS twin frame</h2>')
    for (const theme of ['light', 'dark']) {
      const sfx = theme === 'dark' ? '-dark' : ''
      const panes = [pane(`current ${theme} 390x844`, take(CUR, shot(theme, 390)!))]
      for (const f of shown) { const pi = take(FRAMES, `${f.replace('PM-', 'PI-')}${sfx}.png`); if (pi) panes.push(pane(`${f.replace('PM-', 'PI-')} ${theme}`, pi)) }
      body.push(`<div class="row mob">${panes.join('')}</div>`)
    }
  }
  const status = e.frames.length ? `mapped to ${e.frames.join(', ')}` : `UNDRAWN, nearest ${e.nearest}: ${e.why ?? ''}`
  writeFileSync(join(OUT, `${s.id}.html`), `<!doctype html><meta charset="utf-8"><title>${esc(s.id)} compare</title>${CSS}
<p><a href="index.html">index</a></p><h1>${esc(s.id)}</h1>
<p class="meta">${esc(s.screen)} / ${esc(s.state)} · session ${esc((s as any).session ?? '')} · capture ${esc(s.status)}</p><p class="meta ${e.frames.length ? 'ok' : 'warn'}">${esc(status)}</p>
<label>Notes (kept in this browser)<textarea id="n" rows="5" placeholder="differences, fixes, priority"></textarea></label>
${body.join('\n')}
<script>const n=document.getElementById('n'),k='pf-note-${s.id}';try{n.value=localStorage.getItem(k)||''}catch(e){}n.addEventListener('input',()=>{try{localStorage.setItem(k,n.value)}catch(e){}})</script>`)
}

const mapped = rows.filter((r) => r.frames.length), undrawn = rows.filter((r) => !r.frames.length)
const groups = [...new Set(rows.map((r) => r.s.group))]
const idx = groups.map((g) => `<h2>${esc(g)}</h2><table>${rows.filter((r) => r.s.group === g).map((r) => `<tr class="${r.frames.length ? '' : 'und'}"><td><a href="${r.s.id}.html">${esc(r.s.id)}</a></td><td>${esc(r.s.screen)} / ${esc(r.s.state)}</td><td>${r.frames.length ? r.frames.join(', ') : 'undrawn, nearest ' + r.nearest}</td><td>${r.s.status}</td></tr>`).join('')}</table>`).join('')
writeFileSync(join(OUT, 'index.html'), `<!doctype html><meta charset="utf-8"><title>Pass fidelity compare</title>${CSS}<h1>Pass fidelity compare</h1>
<p><b>${rows.length}</b> states: <b>${mapped.length}</b> mapped to a frame, <b>${undrawn.length}</b> undrawn (nearest frame shown). Capture ${esc((man as any).generated ?? '')}.</p>${idx}`)

writeFileSync(join(here, 'UNDRAWN.md'), `# Undrawn states

States of the Pass web app (inventory in \`screens.ts\`) with no macOS frame in the frames folder, each with the nearest frame.
Generated by \`compare.ts\` from \`frames.ts\`; edit the map, not this file. ${undrawn.length} of ${rows.length} states are undrawn, ${mapped.length} are mapped.

| State id | Screen / state | Nearest frame | Why undrawn |
| --- | --- | --- | --- |
${undrawn.map((r) => `| ${r.s.id} | ${r.s.screen} / ${r.s.state.replace(/\|/g, '/')} | ${r.nearest} | ${r.why ?? ''} |`).join('\n')}
`)
const screens = new Set(rows.map((r) => r.s.screen)), undrawnScreens = [...screens].filter((sc) => rows.filter((r) => r.s.screen === sc).every((r) => !r.frames.length))
console.log(`states ${rows.length}  mapped ${mapped.length}  undrawn ${undrawn.length}  screens ${screens.size} (fully undrawn: ${undrawnScreens.length})`)
console.log(`pages ${rows.length + 1} in ${OUT}`)
if (problems.length) { console.error('PROBLEMS:\n' + problems.join('\n')); process.exit(1) }
