// Auto-lock "Immediately": lock as soon as the vault tab is hidden or the popup closes. chrome.alarms cannot do
// less than 30 s, so the alarm is only the fallback. One fire-and-forget message; the worker decides (setting and
// state), so a locked or signed-out session is never touched. No blur: a click on another window is not leaving.

export function lockOnLeave(send: () => unknown, target: { addEventListener(t: string, f: () => void): void } | undefined = typeof window === 'undefined' ? undefined : window): void {
  if (!target || typeof document === 'undefined') return // no page (tests)
  const leave = () => { try { void Promise.resolve(send()).catch(() => undefined) } catch { /* worker gone */ } }
  target.addEventListener('pagehide', leave)
  document.addEventListener('visibilitychange', () => { if (document.visibilityState === 'hidden') leave() })
}
