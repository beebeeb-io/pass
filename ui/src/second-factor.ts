// The two-factor code step, for the web vault, the popup and the wizard. No DOM.
import type { PassApi } from './pass/types.ts'

/** The server or core turned the code itself down: a wrong one, or one of the wrong length. */
export const isWrongCode = (e: unknown): boolean => /wrong[_ ]code|invalid[_ ](input|code|totp)|code must be/i.test((e as Error)?.message ?? '')

/** A password that was accepted and waits for its code. The server keeps it 5 minutes and 10 tries. After the time it says so
 *  (`partial_token_expired`); after the tries, and on an older server, it answers "wrong code" to every code. The limit here is a
 *  little shorter, because the server's clock started first. */
const HALF_MS = 4.5 * 60_000
const HALF_TRIES = 10
export interface HalfSignIn { at: number; wrong: number }
/** Make one right after the sign-in that answered `second_factor`, and keep it as long as the code screen. */
export const halfSignIn = (): HalfSignIn => ({ at: Date.now(), wrong: 0 })

/** The half sign-in can be gone before the code is typed: too old for the server, or lost with the extension's idle worker.
 *  `again` makes it once more, with the same code. */
export async function verifyCode(pass: Pick<PassApi, 'signIn' | 'verifySecondFactor'>, code: string, half: HalfSignIn, again?: { email: string; password: string }): Promise<void> {
  const verify = async () => {
    try { await pass.verifySecondFactor(code) } catch (e) { if (isWrongCode(e)) half.wrong++; throw e }
  }
  const spent = Date.now() - half.at >= HALF_MS || half.wrong >= HALF_TRIES
  try { await verify() } catch (e) {
    const gone = isWrongCode(e) ? spent : /not[_ ]signed[_ ]in|wrong_state|partial_token_expired/i.test((e as Error)?.message ?? '')
    if (!again || !gone) throw e
    const out = await pass.signIn(again.email, again.password)
    Object.assign(half, halfSignIn())
    if (out === 'second_factor') await verify()
  }
}
