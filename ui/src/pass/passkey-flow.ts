// Passkey enrol / unlock as compositions of the four worker-safe PassApi calls and a Webauthn (navigator) adapter.
import type { PassApi, Webauthn } from './types.ts'

export class PasskeyUnavailable extends Error { constructor(why: string) { super(why) } }

export type PasskeyCalls = Pick<PassApi, 'passkeyEnrollBegin' | 'passkeyEnrollFinish' | 'passkeyUnlockBegin' | 'passkeyUnlockFinish'>

/** create -> PRF result ? finish : prfEnabled === false ? passkey_no_prf : one get() -> PRF result ? finish : passkey_no_prf.
 *  A NotAllowedError (cancelled) from the adapter propagates before anything is stored. */
export async function enrollPasskeyFlow(api: PasskeyCalls, wa: Webauthn): Promise<void> {
  const made = await wa.create(await api.passkeyEnrollBegin())
  if (made.prf) return api.passkeyEnrollFinish(made.credentialId, made.prf)
  if (made.prfEnabled === false) throw new PasskeyUnavailable('passkey_no_prf') // cannot unlock, only sign in
  const got = await wa.get(await api.passkeyUnlockBegin(made.credentialId))
  if (!got.prf) throw new PasskeyUnavailable('passkey_no_prf')
  await api.passkeyEnrollFinish(made.credentialId, got.prf)
}

export async function unlockPasskeyFlow(api: PasskeyCalls, wa: Webauthn): Promise<void> {
  const got = await wa.get(await api.passkeyUnlockBegin())
  if (!got.prf) throw new PasskeyUnavailable('passkey_no_prf')
  await api.passkeyUnlockFinish(got.prf)
}
