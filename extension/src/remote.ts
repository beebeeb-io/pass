// Popup-side proxy for the service worker's Pass: same API, every call is a message.
import type { PassApi } from './pass.ts'
import type { PopupMsg, PopupOp, PopupReply } from './messages.ts'

export function remotePass(): PassApi {
  const call = async (op: PopupOp, ...args: unknown[]) => {
    const r = (await chrome.runtime.sendMessage({ t: 'popup', op, args } satisfies PopupMsg)) as PopupReply | undefined
    if (!r) throw new Error('Beebeeb Pass is not responding')
    if (!r.ok) throw new Error(r.error)
    return r.value as any
  }
  return {
    state: () => call('state'),
    email: () => call('email'),
    signIn: (e, p) => call('signIn', e, p),
    verifySecondFactor: (c) => call('verifySecondFactor', c),
    needsPhrase: () => call('needsPhrase'),
    unlockWithPhrase: (ph, p) => call('unlockWithPhrase', ph, p),
    unlock: (p) => call('unlock', p),
    touch: () => call('touch'),
    lock: () => call('lock'),
    signOut: () => call('signOut'),
    vaults: () => call('vaults'),
    items: (v) => call('items', v),
    totp: (s) => call('totp', s),
    saveItem: (v, i, it, r) => call('saveItem', v, i, it, r),
    createItem: (v, it) => call('createItem', v, it),
    deleteItem: (v, i, r) => call('deleteItem', v, i, r),
  }
}
