// "Extension hello": a Beebeeb page asks whether this extension is installed. The answer is {installed, version} and
// nothing else. This file never touches the Pass session, the vault or the account.

export const HELLO = 'bb-pass-hello'

/** Match patterns of the form scheme://host/* (as in manifest externally_connectable); the port is ignored, as Chrome does. */
export function originAllowed(origin: string | undefined, matches: string[]): boolean {
  if (!origin) return false
  let u: URL
  try { u = new URL(origin) } catch { return false }
  return matches.some((m) => {
    const r = /^(https?):\/\/([^/:]+)\/\*$/.exec(m)
    return !!r && r[1] + ':' === u.protocol && r[2] === u.hostname
  })
}

/** The answer for one external message, or undefined when there is none (wrong origin, wrong type, any other shape). */
export function externalReply(msg: unknown, senderOrigin: string | undefined, matches: string[], version: string): { installed: true; version: string } | undefined {
  if (!originAllowed(senderOrigin, matches)) return undefined
  if (typeof msg !== 'object' || msg === null || (msg as { type?: unknown }).type !== HELLO) return undefined
  return { installed: true, version }
}

export function listenExternal(): void {
  chrome.runtime.onMessageExternal.addListener((msg, sender, send) => {
    const m = chrome.runtime.getManifest()
    const reply = externalReply(msg, sender.origin, m.externally_connectable?.matches ?? [], m.version)
    if (reply) send(reply)
    return false
  })
}
