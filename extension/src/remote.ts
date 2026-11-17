// Popup-side proxy for the service worker's Pass: same API, every call is a message.
import type { PassApi } from '../../ui/src/pass.ts'
import type { PopupMsg, PopupReply } from './messages.ts'

function toB64(d: Uint8Array | string): string {
  if (typeof d === 'string') return d
  let s = ''
  for (let i = 0; i < d.length; i += 0x8000) s += String.fromCharCode(...d.subarray(i, i + 0x8000))
  return btoa(s)
}

export function remotePass(): PassApi {
  const call = async (op: PopupMsg['op'], ...args: unknown[]) => {
    const r = (await chrome.runtime.sendMessage({ t: 'popup', op, args } satisfies PopupMsg)) as PopupReply | undefined
    if (!r) throw new Error('Beebeeb Pass is not responding')
    if (!r.ok) throw new Error(r.error)
    return r.value as any
  }
  return {
    pickTarget: () => call('pickTarget'),
    fillPick: (v, i, h) => call('fillPick', v, i, h),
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
    generate: (o) => call('generate', o),
    entropy: (o) => call('entropy', o),
    importPreview: (f, d) => call('importPreview', f, toB64(d)),
    importCommit: (v, f, d) => call('importCommit', v, f, toB64(d)),
    autoLockMinutes: () => call('autoLockMinutes'),
    setAutoLockMinutes: (m) => call('setAutoLockMinutes', m),
    neverOfferList: () => call('neverOfferList'),
    setNeverOffer: (h, on) => call('setNeverOffer', h, on),
    createVault: (n) => call('createVault', n),
    renameVault: (v, n, r) => call('renameVault', v, n, r),
    forgetDevice: () => call('forgetDevice'),
    staleKey: () => call('staleKey'),
  }
}
