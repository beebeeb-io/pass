// Lock, PIN and passkey unlock. Stubs: a later task fills them in.
import type { PassCore } from './core.ts'
import type { PassApi } from './types.ts'

export const lockInfo = async (_core: PassCore, ..._a: Parameters<PassApi['lockInfo']>): ReturnType<PassApi['lockInfo']> => { throw new Error('not implemented') }
export const setPin = async (_core: PassCore, ..._a: Parameters<PassApi['setPin']>): ReturnType<PassApi['setPin']> => { throw new Error('not implemented') }
export const removePin = async (_core: PassCore, ..._a: Parameters<PassApi['removePin']>): ReturnType<PassApi['removePin']> => { throw new Error('not implemented') }
export const unlockWithPin = async (_core: PassCore, ..._a: Parameters<PassApi['unlockWithPin']>): ReturnType<PassApi['unlockWithPin']> => { throw new Error('not implemented') }
export const enrollPasskey = async (_core: PassCore, ..._a: Parameters<PassApi['enrollPasskey']>): ReturnType<PassApi['enrollPasskey']> => { throw new Error('not implemented') }
export const removePasskey = async (_core: PassCore, ..._a: Parameters<PassApi['removePasskey']>): ReturnType<PassApi['removePasskey']> => { throw new Error('not implemented') }
export const unlockWithPasskey = async (_core: PassCore, ..._a: Parameters<PassApi['unlockWithPasskey']>): ReturnType<PassApi['unlockWithPasskey']> => { throw new Error('not implemented') }
export const signInWithPasskey = async (_core: PassCore, ..._a: Parameters<PassApi['signInWithPasskey']>): ReturnType<PassApi['signInWithPasskey']> => { throw new Error('not implemented') }
export const online = async (_core: PassCore, ..._a: Parameters<PassApi['online']>): ReturnType<PassApi['online']> => { throw new Error('not implemented') }
export const lastSynced = async (_core: PassCore, ..._a: Parameters<PassApi['lastSynced']>): ReturnType<PassApi['lastSynced']> => { throw new Error('not implemented') }
