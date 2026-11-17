// Vault and item sharing. Stubs: a later task fills them in.
import type { PassCore } from './core.ts'
import type { PassApi } from './types.ts'

export const members = async (_core: PassCore, ..._a: Parameters<PassApi['members']>): ReturnType<PassApi['members']> => { throw new Error('not implemented') }
export const invite = async (_core: PassCore, ..._a: Parameters<PassApi['invite']>): ReturnType<PassApi['invite']> => { throw new Error('not implemented') }
export const invites = async (_core: PassCore, ..._a: Parameters<PassApi['invites']>): ReturnType<PassApi['invites']> => { throw new Error('not implemented') }
export const acceptInvite = async (_core: PassCore, ..._a: Parameters<PassApi['acceptInvite']>): ReturnType<PassApi['acceptInvite']> => { throw new Error('not implemented') }
export const approveInvite = async (_core: PassCore, ..._a: Parameters<PassApi['approveInvite']>): ReturnType<PassApi['approveInvite']> => { throw new Error('not implemented') }
export const fingerprint = async (_core: PassCore, ..._a: Parameters<PassApi['fingerprint']>): ReturnType<PassApi['fingerprint']> => { throw new Error('not implemented') }
export const setRole = async (_core: PassCore, ..._a: Parameters<PassApi['setRole']>): ReturnType<PassApi['setRole']> => { throw new Error('not implemented') }
export const removeMember = async (_core: PassCore, ..._a: Parameters<PassApi['removeMember']>): ReturnType<PassApi['removeMember']> => { throw new Error('not implemented') }
export const transferOwnership = async (_core: PassCore, ..._a: Parameters<PassApi['transferOwnership']>): ReturnType<PassApi['transferOwnership']> => { throw new Error('not implemented') }
export const leaveVault = async (_core: PassCore, ..._a: Parameters<PassApi['leaveVault']>): ReturnType<PassApi['leaveVault']> => { throw new Error('not implemented') }
export const shareItem = async (_core: PassCore, ..._a: Parameters<PassApi['shareItem']>): ReturnType<PassApi['shareItem']> => { throw new Error('not implemented') }
export const sharedItems = async (_core: PassCore, ..._a: Parameters<PassApi['sharedItems']>): ReturnType<PassApi['sharedItems']> => { throw new Error('not implemented') }
