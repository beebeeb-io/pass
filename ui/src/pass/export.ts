// Encrypted and CSV export. Stubs: a later task fills them in.
import type { PassCore } from './core.ts'
import type { PassApi } from './types.ts'

export const exportEncrypted = async (_core: PassCore, ..._a: Parameters<PassApi['exportEncrypted']>): ReturnType<PassApi['exportEncrypted']> => { throw new Error('not implemented') }
export const exportCsv = async (_core: PassCore, ..._a: Parameters<PassApi['exportCsv']>): ReturnType<PassApi['exportCsv']> => { throw new Error('not implemented') }
