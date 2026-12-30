// The question before a sign-out, from the popup or a vault tab, to the other open vault tabs (vault.ts answers).

/** Is an item being typed in an open vault tab? Only such a tab answers; the question never waits longer than this. */
export const TYPING_WAIT_MS = 300
export async function typingInTab(): Promise<boolean> {
  const asked = (async () => (await chrome.runtime.sendMessage({ t: 'bb-typing' })) === true)().catch(() => false) // no page listens
  return Promise.race([asked, new Promise<boolean>((ok) => setTimeout(() => ok(false), TYPING_WAIT_MS))])
}
