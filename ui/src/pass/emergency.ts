// Emergency access. Stubs: a later task fills them in.
import type { PassCore } from './core.ts'
import type { PassApi } from './types.ts'

export const emergencyList = async (_core: PassCore, ..._a: Parameters<PassApi['emergencyList']>): ReturnType<PassApi['emergencyList']> => { throw new Error('not implemented') }
export const emergencyInvite = async (_core: PassCore, ..._a: Parameters<PassApi['emergencyInvite']>): ReturnType<PassApi['emergencyInvite']> => { throw new Error('not implemented') }
export const emergencyConfirm = async (_core: PassCore, ..._a: Parameters<PassApi['emergencyConfirm']>): ReturnType<PassApi['emergencyConfirm']> => { throw new Error('not implemented') }
export const emergencyRequest = async (_core: PassCore, ..._a: Parameters<PassApi['emergencyRequest']>): ReturnType<PassApi['emergencyRequest']> => { throw new Error('not implemented') }
export const emergencyDecide = async (_core: PassCore, ..._a: Parameters<PassApi['emergencyDecide']>): ReturnType<PassApi['emergencyDecide']> => { throw new Error('not implemented') }
export const emergencyOpen = async (_core: PassCore, ..._a: Parameters<PassApi['emergencyOpen']>): ReturnType<PassApi['emergencyOpen']> => { throw new Error('not implemented') }
