// Bundles the component page: kit.js (classic script, so index.html also works from file://) and kit.css (ui/styles, fonts re-pointed).
import { join } from 'node:path'
import { readdir } from 'node:fs/promises'
const here = import.meta.dir
const r = await Bun.build({ entrypoints: [join(here, 'main.ts')], format: 'iife', target: 'browser', minify: false })
if (!r.success) { for (const l of r.logs) console.error(l); process.exit(1) }
await Bun.write(join(here, 'kit.js'), await r.outputs[0]!.text())
const dir = join(here, '../../../ui/styles')
const files = (await readdir(dir)).filter((f) => f.endsWith('.css')).sort((a, b) => (a === 'base.css' ? -1 : b === 'base.css' ? 1 : a.localeCompare(b)))
let css = ''
for (const f of files) css += (await Bun.file(join(dir, f)).text()) + '\n'
await Bun.write(join(here, 'kit.css'), css.replace(/url\((['"]?)fonts\//g, 'url($1../../../ui/styles/fonts/'))
console.log('built kit.js kit.css')
