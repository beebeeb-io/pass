// The popup's entry: everything lives in popup/ (router.ts picks the screen, one file per screen).
import { boot } from './popup/router.ts'

// popup.html#window: the larger window (menu: Larger window) fills the window instead of a 380 x 600 popup.
if (typeof location !== 'undefined' && location.hash === '#window') document.documentElement?.classList?.add('win')

boot()
