// Password health, breach check. Stubs: a later task fills them in.
import type { PassCore } from './core.ts'
import type { PassApi } from './types.ts'

export const healthReport = async (_core: PassCore, ..._a: Parameters<PassApi['healthReport']>): ReturnType<PassApi['healthReport']> => { throw new Error('not implemented') }
export const breachCheck = async (_core: PassCore, ..._a: Parameters<PassApi['breachCheck']>): ReturnType<PassApi['breachCheck']> => { throw new Error('not implemented') }
export const strength = async (_core: PassCore, ..._a: Parameters<PassApi['strength']>): ReturnType<PassApi['strength']> => { throw new Error('not implemented') }
