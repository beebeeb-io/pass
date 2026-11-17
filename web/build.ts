import { cp, mkdir, rm } from 'node:fs/promises'

const ext = '../extension'
const pkg = '../crates/beebeeb-pass-wasm/pkg'
await rm('dist', { recursive: true, force: true })
await mkdir('dist', { recursive: true })
const res = await Bun.build({
  entrypoints: ['src/main.ts'],
  outdir: 'dist',
  target: 'browser',
  format: 'esm',
  minify: false,
  define: {
    BB_API_URL: JSON.stringify(process.env.BB_API_URL ?? 'https://api.beebeeb.io/api'),
    BB_WASM_URL: JSON.stringify('/beebeeb_pass_wasm_bg.wasm'),
  },
})
if (!res.success) {
  for (const l of res.logs) console.error(l)
  process.exit(1)
}
await cp('index.html', 'dist/index.html')
for (const f of ['popup.css', 'vault.css']) await cp(`${ext}/${f}`, `dist/${f}`)
await cp(`${ext}/fonts`, 'dist/fonts', { recursive: true })
await cp(`${pkg}/beebeeb_pass_wasm_bg.wasm`, 'dist/beebeeb_pass_wasm_bg.wasm')
console.log('built dist/')
