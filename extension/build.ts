import { cp, mkdir, rm } from 'node:fs/promises'

const pkg = '../crates/beebeeb-pass-wasm/pkg'
await rm('dist', { recursive: true, force: true })
await mkdir('dist', { recursive: true })
const res = await Bun.build({
  entrypoints: ['src/popup.ts', 'src/background.ts', 'src/content.ts'],
  outdir: 'dist',
  target: 'browser',
  format: 'esm',
  minify: false,
})
if (!res.success) {
  for (const l of res.logs) console.error(l)
  process.exit(1)
}
for (const f of ['manifest.json', 'popup.html', 'popup.css']) await cp(f, `dist/${f}`)
await cp(`${pkg}/beebeeb_pass_wasm_bg.wasm`, 'dist/beebeeb_pass_wasm_bg.wasm')
console.log('built dist/')
