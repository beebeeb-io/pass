// Travel mode. Stubs: a later task fills them in.
import type { PassCore } from './core.ts'
import type { PassApi } from './types.ts'

export const travelState = async (_core: PassCore, ..._a: Parameters<PassApi['travelState']>): ReturnType<PassApi['travelState']> => { throw new Error('not implemented') }
export const travelSet = async (_core: PassCore, ..._a: Parameters<PassApi['travelSet']>): ReturnType<PassApi['travelSet']> => { throw new Error('not implemented') }
export const vaultTravelSafe = async (_core: PassCore, ..._a: Parameters<PassApi['vaultTravelSafe']>): ReturnType<PassApi['vaultTravelSafe']> => { throw new Error('not implemented') }
