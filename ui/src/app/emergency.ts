// PM-24 / PM-24b: emergency access. Trusted contacts (grantor) and access to someone else's vaults (grantee).
import { h, icon, toast } from './dom.ts'
import { avatar, callout, confirmDialog, field, pill as uiPill, segmented } from './ui.ts'
import type { Ctx, Panel } from './ctx.ts'
import { mayWrite, planRefusalIn } from '../pass.ts'
import type { EmergencyGrant, Field } from '../pass.ts'
import type { EmergencyItem, EmergencyVault } from '../pass/emergency.ts'
import { copyText } from './clipboard.ts'
import { totpField } from './item.ts'
import { storedExtras } from './key-entry.ts'
import { normalizeTotp } from '../edit.ts'
import { t } from '../i18n.ts'
import { fmtDate, fmtDay } from './format.ts'
import { fpGroups } from './share.ts'
import { peerError } from '../pass/share.ts'

/** The confirm step: the grantor must have seen the safety number and said it matches, else nothing is sent. False: confirmed, but
 *  without one-time codes. */
export async function confirmWithSafety(pass: Pick<Ctx['pass'], 'emergencyConfirm'>, id: string, seen: boolean, matches: boolean, keyFp: string, repinEmail?: string): Promise<boolean> {
  if (!seen || !matches || !keyFp) throw new Error(t('emergency.safety.required'))
  return pass.emergencyConfirm(id, true, keyFp, repinEmail)
}

/** Whether the grantee may open now: the grant is released, or the wait is over and the request mail was delivered. */
export function canOpen(g: Pick<EmergencyGrant, 'state' | 'releaseAt' | 'mailPending' | 'waitDays' | 'requestedAt' | 'waitStartedAt'>, now = Date.now()): boolean {
  if (g.state === 'released') return true
  if (g.state !== 'requested' || g.mailPending) return false
  return opensAtMs(g) <= now
}
function opensAtMs(g: Pick<EmergencyGrant, 'releaseAt' | 'waitDays' | 'requestedAt' | 'waitStartedAt'>): number {
  return g.releaseAt ?? (g.waitStartedAt ?? g.requestedAt ?? Date.now()) + g.waitDays * DAY
}

const DAY = 86_400_000
const opensAt = (g: EmergencyGrant) => opensAtMs(g)
const daysLeft = (g: EmergencyGrant) => Math.max(0, Math.ceil((opensAt(g) - Date.now()) / DAY))
const STATES = ['invited', 'accepted', 'active', 'requested', 'released']
const state = (g: EmergencyGrant) => (STATES.includes(g.state) ? g.state : 'invited')
const TONE: Record<string, 'neutral' | 'ok' | 'bad' | 'warn'> = { active: 'ok', released: 'ok', requested: 'bad' }
const pill = (g: EmergencyGrant) => uiPill(t('emergency.state.' + state(g)), TONE[state(g)] ?? 'neutral', state(g) === 'active')
const av = (email: string) => avatar(email, 32)

/** The shared lines of a request: when the mail went out and when access opens, or the delivery warning (server times, same on both sides). */
function requestLine(g: EmergencyGrant): string {
  if (g.mailPending) return t('emergency.mailPending')
  const date = fmtDate(g.waitStartedAt ?? g.requestedAt ?? Date.now())
  const open = fmtDay(opensAt(g))
  return g.direction === 'grantor' ? t('emergency.mailedYou', { date, open }) : t('emergency.mailedThem', { email: g.email, date, open })
}

export function emergencyPanel(ctx: Ctx, _panel?: Panel): HTMLElement {
  const root = h('div', { class: 'em' })
  let view: { k: 'list' } | { k: 'grant'; id: string } | { k: 'add' } | { k: 'open'; id: string } = { k: 'list' }
  const err = h('div', { class: 'error', role: 'alert', hidden: true })
  const fail = (e: unknown) => { err.hidden = false; err.textContent = planRefusalIn(e instanceof Error ? e.message : String(e)) ? t('emergency.noPlan') : ctx.fail(e) }
  /** Pass may change things on this plan. Denying and taking access back never wait for it. */
  let write = true
  let last: EmergencyGrant[] = []
  /** Grants that ended here. Once the server said so it is done, whatever a later read says. */
  const ended = new Set<string>()

  /** `kept`: when the list can't be read, the last one stands under the error (something that ended here is out of it). */
  async function draw(kept = false) {
    err.hidden = true
    let grants: EmergencyGrant[]
    let unread: unknown
    try { grants = last = await ctx.pass.emergencyList() } catch (e) {
      if (!kept) { root.replaceChildren(head(), err); fail(e); return }
      unread = e; grants = last
    }
    grants = grants.filter((g) => !ended.has(g.id))
    write = mayWrite(await ctx.pass.plan().catch(() => null)) // no request: what is known; not known is yes, and the server decides
    grants = grants.map((g) => (g.email ? g : { ...g, email: t('emergency.unknownContact') }))
    const body =
      view.k === 'add' ? addView()
      : view.k === 'grant' ? grantView(grants.find((g) => g.id === (view as { id: string }).id))
      : view.k === 'open' ? openView(grants.find((g) => g.id === (view as { id: string }).id))
      : listView(grants)
    root.replaceChildren(head(), err, body)
    if (unread !== undefined) fail(unread)
  }
  const to = (v: typeof view) => { view = v; void draw() }
  const act = async (fn: () => Promise<void>, next: typeof view = { k: 'list' }) => { try { await fn(); view = next; await draw() } catch (e) { fail(e) } }
  /** The vaults' data moved on: a rename with the revision on screen would be refused. When this read fails the next one brings it. */
  const vaultsMoved = () => ctx.reloadVaults().catch(() => undefined)

  /** A button that asks first. It waits while the call runs. */
  function askButton(cls: string, label: string, q: { title: string; body: string; ok: string }, run: () => Promise<void>, next: typeof view) {
    const b = h('button', { class: cls, type: 'button' }, label)
    b.addEventListener('click', async () => {
      if (!(await confirmDialog({ title: q.title, body: q.body, confirm: q.ok, cancel: t('emergency.cancel'), danger: true }))) return
      b.disabled = true
      await hold(rest(b), () => act(run, next)).finally(() => { b.disabled = false })
    })
    return b
  }

  // The end of a grant: Remove contact, Stop being a contact and Decline (WB-50, WB-51). On every plan.
  /** The name for a sentence: undefined while the server keeps the address of an open invite back. */
  const named = (g: EmergencyGrant) => (g.email === t('emergency.unknownContact') ? undefined : g.email)
  /** Did not work: what, and why. It does not say that nothing changed, an answer can get lost. */
  const failed = (what: string, e: unknown) => {
    const offline = /^\s*network\b|failed to fetch|networkerror|load failed|not responding/i.test(e instanceof Error ? e.message : String(e))
    err.hidden = false; err.textContent = `${what}. ${offline ? t('emergency.offline') : ctx.fail(e)}`
    err.scrollIntoView?.({ block: 'nearest' })
  }
  /** The other buttons of this page that do something, as they are now. Back stays. */
  const rest = (b: HTMLElement): HTMLButtonElement[] => [...(b.closest('.em-body')?.querySelectorAll('button') ?? [])].filter((x) => x !== b && !x.classList.contains('em-back'))
  /** `others` do nothing while it runs. */
  async function hold(others: HTMLButtonElement[], run: () => Promise<void>): Promise<void> {
    for (const x of others) x.setAttribute('aria-disabled', 'true')
    try { await run() } finally { for (const x of others) x.removeAttribute('aria-disabled') }
  }
  // Every button that waits for another one: a press on it does nothing, whatever it does otherwise.
  root.addEventListener('click', (e) => {
    if ((e.target as Element | null)?.closest?.('button[aria-disabled]')) { e.preventDefault(); e.stopImmediatePropagation() }
  }, true)
  /** Turns while it runs. Marked and not `disabled`, so the focus stays on it. A press while it runs does nothing. */
  async function busy(b: HTMLButtonElement, others: HTMLButtonElement[], run: () => Promise<void>): Promise<void> {
    if ([b, ...others].some((x) => x.hasAttribute('aria-disabled'))) return
    const turn = h('span', { class: 'auth-spin', 'aria-hidden': 'true' })
    for (const x of [b, ...others]) x.setAttribute('aria-disabled', 'true')
    b.prepend(turn)
    try { await run() } finally { turn.remove(); for (const x of [b, ...others]) x.removeAttribute('aria-disabled') }
  }
  async function end(g: EmergencyGrant, done: string, what: string) {
    err.hidden = true
    try { await ctx.pass.emergencyRemove!(g.id) } catch (e) { if (root.isConnected) failed(what, e); else toast(what); return }
    ended.add(g.id)
    toast(done)
    view = { k: 'list' }
    if (root.isConnected) await draw(true)
  }
  /** The red text button at the end of a contact's page, with its question. */
  function endButton(g: EmergencyGrant): HTMLElement[] {
    if (!ctx.pass.emergencyRemove) return []
    const mine = g.direction === 'grantor'
    const name = named(g)
    const who = { email: name ?? t('emergency.thisPerson') }
    const label = t(mine ? 'emergency.remove' : 'emergency.stop')
    const q = !mine ? t('emergency.stop.q', who) : name ? t('emergency.remove.q', who) : t('emergency.remove.qThis')
    const done = !mine ? t('emergency.stop.done', who) : name ? t('emergency.remove.done', who) : t('emergency.remove.doneThis')
    const what = !mine ? t('emergency.stop.failed', who) : name ? t('emergency.remove.failed', who) : t('emergency.remove.failedThis')
    const b = h('button', { class: 'link danger-text em-end', type: 'button' }, label)
    b.addEventListener('click', async () => {
      if (b.hasAttribute('aria-disabled')) return
      if (!(await confirmDialog({ title: q, body: t(mine ? 'emergency.remove.body' : 'emergency.stop.body'), confirm: label, cancel: t('emergency.cancel'), danger: true }))) return
      if (!b.isConnected) return // another page meanwhile, or locked
      await busy(b, rest(b), () => end(g, done, what))
    })
    return [b]
  }

  /** One-time codes of an own contact: whether they are part of it, and the button that changes it. Nothing is written before the yes. */
  function codesCard(g: EmergencyGrant): HTMLElement[] {
    const card = (...body: Node[]) => [h('div', { class: 'em-info em-codes' }, icon('clock', 18), h('div', {}, h('b', {}, t('emergency.codes.title')), ...body))]
    if (g.codes === undefined) return g.travel ? [h('p', { class: 'em-foot' }, t('emergency.codes.travel'))] : []
    const who = { email: g.email }
    const set = (allow: boolean, done: string) => async () => {
      try { await ctx.pass.emergencyCodes(g.id, allow) } finally { await vaultsMoved() }
      toast(t(done, who))
    }
    const here: typeof view = { k: 'grant', id: g.id }
    const change = !write ? h('p', {}, t('emergency.noPlan'))
      : g.codes ? askButton('secondary sm', t('emergency.codes.leaveOut'), { title: t('emergency.codes.leaveAsk'), body: t('emergency.codes.leaveBody', who), ok: t('emergency.codes.leaveOk') }, set(false, 'emergency.codes.left'), here)
      : askButton('secondary sm', t('emergency.codes.include'), { title: t('emergency.codes.ask'), body: t('emergency.codes.askBody', who), ok: t('emergency.codes.ok') }, set(true, 'emergency.codes.done'), here)
    return card(h('p', {}, g.codes ? t('emergency.codes.on') : t('emergency.codes.body', who)), change)
  }

  async function invite(addr: string, days: number) {
    try {
      await ctx.pass.emergencyInvite(addr, days)
      toast(t('emergency.invited'))
      view = { k: 'list' }; await draw()
    } catch (e) { fail(e) }
  }

  const head = () => h('div', { class: 'em-head' }, h('h1', {}, t('emergency.title')), h('p', { class: 'sub' }, t('emergency.sub')))

  function row(g: EmergencyGrant, go: () => void) {
    const sentAt = g.waitStartedAt ?? g.requestedAt
    const meta = state(g) === 'invited' && sentAt ? t('emergency.inviteSent', { date: fmtDay(sentAt) }) : t('emergency.meta.' + state(g), { wait: t('emergency.waitMeta', { n: g.waitDays }) })
    return h('button', { class: 'em-row', type: 'button', onclick: go },
      av(g.email), h('span', { class: 'em-who' }, h('b', {}, g.email), h('small', {}, meta)), pill(g), icon('back', 14))
  }

  /** A grant someone offered me that I have not answered: not a link to a detail view, it carries Decline, and Accept while Pass may change things. */
  function inviteRow(g: EmergencyGrant) {
    const btn = h('button', { class: 'primary sm', type: 'button' }, t('emergency.accept'))
    const no = h('button', { class: 'sm', type: 'button' }, t('emergency.decline'))
    btn.addEventListener('click', () => void busy(btn, [no], async () => {
      try {
        if (!ctx.pass.emergencyAccept) throw new Error(t('emergency.acceptHere'))
        err.hidden = true
        await ctx.pass.emergencyAccept(g.id)
        toast(t('emergency.accepted'))
        await draw()
      } catch (e) { fail(e) }
    }))
    // No question: nothing is lost, they can invite again.
    no.addEventListener('click', () => void busy(no, [btn], () => end(g, t('emergency.declined'), t('emergency.decline.failed', { email: named(g) ?? t('emergency.thisPerson') }))))
    return h('div', { class: 'em-row em-invite' },
      av(g.email), h('span', { class: 'em-who' }, h('b', {}, g.email), h('small', {}, t('emergency.meta.invitedYou', { wait: t('emergency.waitMeta', { n: g.waitDays }) }))),
      h('span', { class: 'em-acts' }, ...(ctx.pass.emergencyRemove ? [no] : []), ...(write ? [btn] : [])))
  }

  function listView(grants: EmergencyGrant[]) {
    const mine = grants.filter((g) => g.direction === 'grantor')
    const theirs = grants.filter((g) => g.direction === 'grantee')
    return h('div', { class: 'em-body' },
      callout({ tone: 'warn', icon: 'shield', title: t('emergency.note.title'), body: t('emergency.note.body') }),
      h('div', { class: 'em-sec' }, t('emergency.contacts')),
      mine.length ? h('div', { class: 'em-card' }, ...mine.map((g) => row(g, () => to({ k: 'grant', id: g.id })))) : h('p', { class: 'em-empty' }, t('emergency.none')),
      ...(write ? [h('button', { class: 'em-add', type: 'button', onclick: () => to({ k: 'add' }) }, icon('plus', 15), t('emergency.add'))] : []),
      h('p', { class: 'em-foot' }, t('emergency.foot')),
      ...(theirs.length ? [h('div', { class: 'em-sec' }, t('emergency.asGrantee')), h('div', { class: 'em-card' }, ...theirs.map((g) => (state(g) === 'invited' ? inviteRow(g) : row(g, () => to({ k: 'grant', id: g.id })))))] : []))
  }

  function addView() {
    const email = h('input', { type: 'email', required: true, autocomplete: 'off', placeholder: 'name@example.com' })
    const emailF = field({ label: t('emergency.email'), icon: 'mail', input: email })
    let days = 7
    const wait = segmented<string>({ label: t('emergency.wait'), value: '7', onChange: (v) => { days = Number(v) },
      options: ['1', '3', '7', '14', '30'].map((d) => ({ value: d, label: d === '1' ? t('emergency.waitOpt1') : t('emergency.waitOpt', { n: d }) })) })
    const send = h('button', { class: 'primary', type: 'submit' }, t('emergency.invite'))
    const form = h('form', { class: 'em-form card-form' },
      callout({ tone: 'info', icon: 'mail', title: t('emergency.addNote.title'), body: t('emergency.addNote.body') }),
      emailF.el, h('div', { class: 'field' }, h('div', { class: 't-label' }, t('emergency.wait')), wait),
      h('div', { class: 'em-actions' },
        h('button', { type: 'button', onclick: () => to({ k: 'list' }) }, t('emergency.cancel')),
        send))
    form.addEventListener('submit', (e) => { e.preventDefault(); void busy(send, [], () => invite(email.value.trim(), days)) })
    queueMicrotask(() => email.focus())
    return form
  }

  function backBtn() { return h('button', { class: 'em-back', type: 'button', onclick: () => to({ k: 'list' }) }, icon('back', 14), t('emergency.back')) }

  function grantView(g?: EmergencyGrant) {
    if (!g) return h('div', {}, backBtn())
    const s = state(g)
    const who = h('div', { class: 'em-person' }, av(g.email), h('div', {}, h('b', {}, g.email), pill(g)))
    const parts: Node[] = [backBtn()]
    if (g.direction === 'grantor') {
      if (s === 'accepted' && !write) {
        parts.push(who, h('p', { class: 'em-foot' }, t('emergency.meta.accepted', { wait: t('emergency.waitMeta', { n: g.waitDays }) })), h('div', { class: 'em-info' }, h('p', {}, t('emergency.noPlan'))))
      } else if (s === 'accepted') {
        let seen = false
        let keyFp = ''
        let repin: string | undefined
        const fp = h('div', { class: 'em-info em-num' }, h('small', {}, t('emergency.safety.loading')))
        const ok = h('input', { type: 'checkbox', disabled: true, 'aria-label': t('emergency.safety.matches') })
        const go = h('button', { class: 'primary', type: 'button', disabled: true }, t('emergency.confirm'))
        const sync = () => { go.disabled = !(seen && ok.checked) }
        const show = (digits: string, fpr: string, warn?: string) => {
          const grp = fpGroups(digits)
          keyFp = fpr; seen = true; ok.checked = false; ok.disabled = false; sync()
          fp.replaceChildren(...(warn ? [h('p', { class: 'error', role: 'alert' }, warn)] : []), h('b', {}, t('emergency.safety.title', { email: g.email })),
            h('div', { class: 'shr-groups', 'aria-label': grp.join(' ') }, ...grp.map((x) => h('span', {}, x))),
            h('small', {}, t('emergency.safety.help', { email: g.email })))
        }
        ok.addEventListener('change', sync)
        go.addEventListener('click', () => void hold(rest(go), async () => {
          go.disabled = true
          try {
            const codes = await confirmWithSafety(ctx.pass, g.id, seen, ok.checked, keyFp, repin)
            await vaultsMoved()
            toast(t('emergency.confirmed', { email: g.email }))
            view = codes ? { k: 'list' } : { k: 'grant', id: g.id } // without codes: the contact's page asks for them
            await draw()
          } catch (e) {
            const pe = peerError(e)
            if (pe?.code === 'peer_key_changed') { repin = g.email; show(pe.newDigits, pe.newKeyFp, t('emergency.safety.changed', { email: g.email })); go.textContent = t('emergency.safety.trustNew') }
            else if (pe?.code === 'compare_required') show(pe.digits, pe.keyFp)
            else { fail(e); sync() }
          }
        }))
        void (async () => {
          try { const sf = await ctx.pass.emergencySafety(g.id); show(sf.digits, sf.key_fp) } catch (e) { fp.replaceChildren(); fail(e) }
        })()
        parts.push(who, h('div', { class: 'em-info' }, h('div', {}, h('b', {}, t('emergency.confirm.title', { email: g.email })), h('p', {}, t('emergency.confirm.body')))),
          fp, h('label', { class: 'shr-match' }, ok, t('emergency.safety.matches')), go)
      } else if (s === 'requested') {
        const n = daysLeft(g)
        const title = g.mailPending ? t('emergency.mailPending') : n === 0 ? t('emergency.opensSoon') : n === 1 ? t('emergency.opensIn1') : t('emergency.opensIn', { n })
        const deny = h('button', { class: 'primary', type: 'button' }, t('emergency.deny'))
        const allow = h('button', { type: 'button' }, t('emergency.allow'))
        const decide = (yes: boolean) => () => act(async () => { await ctx.pass.emergencyDecide(g.id, yes); toast(t(yes ? 'emergency.allowed' : 'emergency.denied', { email: g.email })) })
        deny.addEventListener('click', () => void busy(deny, rest(deny), decide(false)))
        allow.addEventListener('click', () => void busy(allow, rest(allow), decide(true)))
        parts.push(
          h('div', { class: 'em-person' }, av(g.email), h('div', {}, h('b', {}, t('emergency.asked', { email: g.email })), h('small', {}, requestLine(g)))),
          h('div', { class: 'em-info' }, icon('clock', 18), h('div', {}, h('b', {}, title), ...(g.mailPending ? [] : [h('p', {}, t('emergency.opensOn', { date: fmtDay(opensAt(g)) }))]))),
          h('p', { class: 'em-foot' }, t('emergency.emailsDaily', { n: g.waitDays, email: g.email })),
          deny, allow,
          ...codesCard(g))
      } else if (s === 'released') {
        parts.push(
          h('div', { class: 'em-person' }, av(g.email), h('div', {}, h('b', {}, t('emergency.open.head', { email: g.email })), pill(g))),
          h('div', { class: 'em-info' }, icon('eye', 18), h('div', {}, h('b', {}, t('emergency.open.title')), h('p', {}, t('emergency.open.body')))),
          askButton('danger', t('emergency.revoke'), { title: t('emergency.revoke.q', { email: g.email }), body: t('emergency.revoke.body'), ok: t('emergency.revoke') },
            async () => { await ctx.pass.emergencyDecide(g.id, false); toast(t('emergency.revoked', { email: g.email })) }, { k: 'list' }),
          ...codesCard(g))
      } else {
        parts.push(who, h('p', { class: 'em-foot' }, t('emergency.meta.' + s, { wait: t('emergency.waitMeta', { n: g.waitDays }) })), ...(s === 'active' ? codesCard(g) : []))
      }
    } else {
      parts.push(who, h('div', { class: 'em-sec' }, t('emergency.yourAccess')))
      if (s === 'active') {
        const ask = h('button', { class: 'primary', type: 'button' }, t('emergency.request'))
        ask.addEventListener('click', () => void busy(ask, rest(ask), () => act(async () => { await ctx.pass.emergencyRequest(g.id); toast(t('emergency.requested')) }, { k: 'grant', id: g.id })))
        parts.push(!write ? h('div', { class: 'em-info' }, h('p', {}, t('emergency.noPlan'))) : ask)
      } else if (s === 'requested') {
        const n = daysLeft(g)
        const ready = canOpen(g)
        const wait = g.mailPending ? t('emergency.mailPending') : n === 0 ? t('emergency.waitingNow') : n === 1 ? t('emergency.waiting1') : t('emergency.waiting', { n })
        const open = ready
          ? h('button', { class: 'primary', type: 'button', onclick: () => to({ k: 'open', id: g.id }) }, t('emergency.open'))
          : h('button', { type: 'button', disabled: true }, g.mailPending ? t('emergency.open') : t('emergency.opensOnDay', { date: fmtDay(opensAt(g)) }))
        parts.push(h('div', { class: 'em-info' }, icon('clock', 18), h('div', {}, h('p', {}, wait), h('small', {}, requestLine(g)))), open)
      } else if (s === 'accepted') {
        const box = h('div', { class: 'em-info em-num' }, h('small', {}, t('emergency.safety.loading')))
        void ctx.pass.emergencySafety(g.id).then((sf) => {
          const grp = fpGroups(sf.digits)
          box.replaceChildren(h('b', {}, t('emergency.safety.theirs', { email: g.email })),
            h('div', { class: 'shr-groups', 'aria-label': grp.join(' ') }, ...grp.map((x) => h('span', {}, x))),
            h('small', {}, t('emergency.safety.theirsHelp', { email: g.email })))
        }, (e) => { box.replaceChildren(); fail(e) })
        parts.push(box, h('p', { class: 'em-foot' }, t('emergency.meta.accepted', { wait: t('emergency.waitMeta', { n: g.waitDays }) })))
      } else if (s === 'released') {
        parts.push(h('button', { class: 'primary', type: 'button', onclick: () => to({ k: 'open', id: g.id }) }, t('emergency.open')))
      } else {
        parts.push(h('p', { class: 'em-foot' }, t('emergency.meta.' + s, { wait: t('emergency.waitMeta', { n: g.waitDays }) })))
      }
    }
    return h('div', { class: 'em-body' }, ...parts, ...endButton(g))
  }

  function openView(g?: EmergencyGrant) {
    if (!g) return h('div', {}, backBtn())
    const box = h('div', { class: 'em-body' }, backBtn(), h('p', { class: 'em-foot' }, t('emergency.loading')))
    void (async () => {
      try {
        const vaults = (await ctx.pass.emergencyOpen(g.id)) as EmergencyVault[]
        box.replaceChildren(backBtn(), h('p', { class: 'em-ro' }, icon('eye', 14), t('emergency.readonly')),
          ...(vaults.length ? vaults.map((v) => vaultView(v, g.email)) : [h('p', { class: 'em-empty' }, t('emergency.noVaults'))]))
      } catch (e) { box.querySelector('p')?.remove(); fail(e) }
    })()
    return box
  }

  function vaultView(v: EmergencyVault, owner: string) {
    return h('section', { class: 'em-vault' }, h('div', { class: 'em-sec' }, v.name),
      v.items.length ? h('div', { class: 'em-card' }, ...v.items.map((r) => itemView(r, owner))) : h('p', { class: 'em-empty' }, t('emergency.noItems')))
  }

  const SECRET = new Set(['hidden', 'password', 'pin', 'ssh_private', 'concealed', 'totp', 'otp'])
  function fieldRow(name: string, value: string, secret: boolean) {
    const val = h('span', { class: 'em-val' }, secret ? '••••••••' : value)
    const btn = h('button', { class: 'em-reveal', type: 'button' }, t('emergency.reveal'))
    let shown = false
    btn.addEventListener('click', () => { shown = !shown; val.textContent = shown ? value : '••••••••'; btn.textContent = t(shown ? 'emergency.hide' : 'emergency.reveal') })
    return h('div', { class: 'em-field' }, h('span', { class: 'em-k' }, name), val, ...(secret ? [btn] : []))
  }

  /** An included one-time code, live and with copy. The setup key is there only when no code can be made from it, behind Show. */
  function codeRow(name: string, stored: string) {
    const key = normalizeTotp(stored)
    const box = h('div', {}, h('div', { class: 'em-field' }, h('span', { class: 'em-k' }, name)))
    void ctx.pass.totp(key).then(
      () => box.replaceChildren(totpField(ctx, key, (code) => copyText(ctx.pass, code, t('item.code'), true), name)),
      () => box.replaceChildren(fieldRow(name, stored, true)))
    return box
  }

  function itemView({ item, held, account }: EmergencyItem, owner: string) {
    const row = (f: Field) => (f.kind === 'otp' || f.kind === 'totp' || /^\s*otpauth(-migration)?:\/\//i.test(f.value) ? codeRow(f.name, f.value) : fieldRow(f.name, f.value, SECRET.has(f.kind)))
    const extras = storedExtras({ ...item, totp: undefined })
    return h('div', { class: 'em-item' }, h('b', {}, item.title || t('emergency.untitled')),
      ...(item.urls ?? []).map((u) => h('small', {}, u)),
      ...(item.fields ?? []).filter((f) => f.value).map(row),
      ...(account ? [h('small', {}, t('emergency.accountLogin'))] : []),
      ...(item.totp ? [codeRow(t('item.code'), item.totp)] : []),
      ...(held && !account ? [h('small', {}, t('emergency.codes.held', { owner }))] : []),
      ...(item.sections ?? []).flatMap((s) => {
        const rows = s.fields.filter((f) => f.value).map(row)
        return rows.length ? [...(s.name ? [h('small', {}, s.name)] : []), ...rows] : []
      }),
      ...(item.notes ? [h('p', { class: 'em-notes' }, item.notes)] : []),
      ...(extras.length ? [h('small', {}, t('emergency.alsoStored', { names: extras.join(', ') }))] : []))
  }

  void draw()
  return root
}
