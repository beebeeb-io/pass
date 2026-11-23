// Free wasm tools: no session needed. They run through `env.tools`, which the host wires to the wasm exports.
import type { PassCore } from './core.ts'
import type { PassApi, Tools } from './types.ts'

const tool = <K extends keyof Tools>(core: PassCore, k: K): Tools[K] => {
  const f = core.env.tools?.[k]
  if (!f) throw new Error('tool unavailable')
  return f
}

export const generatePassphrase = (core: PassCore, ...a: Parameters<PassApi['generatePassphrase']>): ReturnType<PassApi['generatePassphrase']> => tool(core, 'generatePassphrase')(...a)
export const generatePin = (core: PassCore, ...a: Parameters<PassApi['generatePin']>): ReturnType<PassApi['generatePin']> => tool(core, 'generatePin')(...a)
export const sshInspect = (core: PassCore, ...a: Parameters<PassApi['sshInspect']>): ReturnType<PassApi['sshInspect']> => tool(core, 'sshInspect')(...a)
export const sshKeygen = (core: PassCore, ...a: Parameters<PassApi['sshKeygen']>): ReturnType<PassApi['sshKeygen']> => tool(core, 'sshKeygen')(...a)
export const pinValid = (core: PassCore, ...a: Parameters<PassApi['pinValid']>): ReturnType<PassApi['pinValid']> => tool(core, 'pinValid')(...a)
