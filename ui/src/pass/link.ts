// Device link (new browser by QR + code) and approval from a signed-in device. Stubs: a later task fills them in.
import type { PassCore } from './core.ts'
import type { PassApi } from './types.ts'

export const linkStart = async (_core: PassCore, ..._a: Parameters<PassApi['linkStart']>): ReturnType<PassApi['linkStart']> => { throw new Error('not implemented') }
export const linkPoll = async (_core: PassCore, ..._a: Parameters<PassApi['linkPoll']>): ReturnType<PassApi['linkPoll']> => { throw new Error('not implemented') }
export const linkFinish = async (_core: PassCore, ..._a: Parameters<PassApi['linkFinish']>): ReturnType<PassApi['linkFinish']> => { throw new Error('not implemented') }
export const linkPending = async (_core: PassCore, ..._a: Parameters<PassApi['linkPending']>): ReturnType<PassApi['linkPending']> => { throw new Error('not implemented') }
export const linkApprove = async (_core: PassCore, ..._a: Parameters<PassApi['linkApprove']>): ReturnType<PassApi['linkApprove']> => { throw new Error('not implemented') }
export const linkDeny = async (_core: PassCore, ..._a: Parameters<PassApi['linkDeny']>): ReturnType<PassApi['linkDeny']> => { throw new Error('not implemented') }
