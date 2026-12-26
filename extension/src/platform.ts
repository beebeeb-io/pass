// What unlocks this browser through the desktop app, named after the computer it runs on. No imports: the in-page card uses it too.
export const isWindows = (ua = typeof navigator === 'undefined' ? '' : navigator.userAgent): boolean => /Win/i.test(ua) && !/Mac/i.test(ua)
export const isLinux = (ua = typeof navigator === 'undefined' ? '' : navigator.userAgent): boolean => /Linux|X11/i.test(ua)
/** Linux has no Touch ID or Hello: there the paired desktop app unlocks the browser with it. */
export const bioName = (win = isWindows(), linux = !win && isLinux()): string => (win ? 'Windows Hello' : linux ? 'Desktop app unlock' : 'Touch ID')
/** The same inside a sentence: "Unlock with …", "Use …". */
export const bioWith = (win = isWindows(), linux = !win && isLinux()): string => (linux ? 'the desktop app' : bioName(win, linux))
/** The title while the system asks. */
export const bioAsking = (win = isWindows(), linux = !win && isLinux()): string =>
  (win ? 'Verify with Windows Hello…' : linux ? 'Asking the desktop app…' : 'Touch the sensor…')
