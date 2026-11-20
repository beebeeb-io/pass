// The only file that imports the wasm pkg. Loads it from its URL (BB_WASM_URL, set at build time).
import type * as Pkg from '../../crates/beebeeb-pass-wasm/pkg/beebeeb_pass_wasm.js'

declare const BB_WASM_URL: string | undefined
const WASM_URL = typeof BB_WASM_URL === 'string' && BB_WASM_URL ? BB_WASM_URL : '/beebeeb_pass_wasm_bg.wasm'

let ready: Promise<typeof Pkg> | undefined
export function wasm(): Promise<typeof Pkg> {
  return (ready ??= (async () => {
    const mod = await import('../../crates/beebeeb-pass-wasm/pkg/beebeeb_pass_wasm.js')
    await mod.default({ module_or_path: WASM_URL })
    return mod
  })())
}
