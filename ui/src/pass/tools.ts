// Free wasm tools. Stubs: a later task fills them in.
import type { PassCore } from './core.ts'
import type { PassApi } from './types.ts'

export const generatePassphrase = async (_core: PassCore, ..._a: Parameters<PassApi['generatePassphrase']>): ReturnType<PassApi['generatePassphrase']> => { throw new Error('not implemented') }
export const generatePin = async (_core: PassCore, ..._a: Parameters<PassApi['generatePin']>): ReturnType<PassApi['generatePin']> => { throw new Error('not implemented') }
export const sshKeygen = async (_core: PassCore, ..._a: Parameters<PassApi['sshKeygen']>): ReturnType<PassApi['sshKeygen']> => { throw new Error('not implemented') }
export const pinValid = async (_core: PassCore, ..._a: Parameters<PassApi['pinValid']>): ReturnType<PassApi['pinValid']> => { throw new Error('not implemented') }
