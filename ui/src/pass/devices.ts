// Step-up, account delete, sessions, devices, activity. Stubs: a later task fills them in.
import type { PassCore } from './core.ts'
import type { PassApi } from './types.ts'

export const stepUp = async (_core: PassCore, ..._a: Parameters<PassApi['stepUp']>): ReturnType<PassApi['stepUp']> => { throw new Error('not implemented') }
export const deleteAccount = async (_core: PassCore, ..._a: Parameters<PassApi['deleteAccount']>): ReturnType<PassApi['deleteAccount']> => { throw new Error('not implemented') }
export const sessions = async (_core: PassCore, ..._a: Parameters<PassApi['sessions']>): ReturnType<PassApi['sessions']> => { throw new Error('not implemented') }
export const revokeSession = async (_core: PassCore, ..._a: Parameters<PassApi['revokeSession']>): ReturnType<PassApi['revokeSession']> => { throw new Error('not implemented') }
export const revokeOthers = async (_core: PassCore, ..._a: Parameters<PassApi['revokeOthers']>): ReturnType<PassApi['revokeOthers']> => { throw new Error('not implemented') }
export const devices = async (_core: PassCore, ..._a: Parameters<PassApi['devices']>): ReturnType<PassApi['devices']> => { throw new Error('not implemented') }
export const activity = async (_core: PassCore, ..._a: Parameters<PassApi['activity']>): ReturnType<PassApi['activity']> => { throw new Error('not implemented') }
