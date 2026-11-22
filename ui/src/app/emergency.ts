// PM-24 / PM-24b: emergency access. Trusted contacts (grantor) and access to someone else's vaults (grantee).
import { h, icon, toast } from './dom.ts'
import { avatar, callout, field, pill as uiPill, segmented } from './ui.ts'
import type { Ctx, Panel } from './ctx.ts'
import type { EmergencyGrant, Item } from '../pass.ts'
import { t } from '../i18n.ts'
import { fpGroups } from './share.ts'
import { peerError } from '../pass/share.ts'

/** The confirm step: the grantor must have seen the safety number and said it matches, else nothing is sent. */
export async function confirmWithSafety(pass: Pick<Ctx['pass'], 'emergencyConfirm'>, id: string, seen: boolean, matches: boolean, keyFp: string, repinEmail?: string): Promise<void> {
  if (!seen || !matches || !keyFp) throw new Error(t('emergency.safety.required'))
  await pass.emergencyConfirm(id, true, keyFp, repinEmail)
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
const fmt = (ms: number) => new Date(ms).toLocaleString(undefined, { day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit' })
const fmtDay = (ms: number) => new Date(ms).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' })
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
  const date = fmt(g.waitStartedAt ?? g.requestedAt ?? Date.now())
  const open = fmtDay(opensAt(g))
  return g.direction === 'grantor' ? t('emergency.mailedYou', { date, open }) : t('emergency.mailedThem', { email: g.email, date, open })
}

export function emergencyPanel(ctx: Ctx, _panel?: Panel): HTMLElement {
  const root = h('div', { class: 'em' })
  let view: { k: 'list' } | { k: 'grant'; id: string } | { k: 'add' } | { k: 'open'; id: string } = { k: 'list' }
  const err = h('div', { class: 'error', role: 'alert', hidden: true })
  const fail = (e: unknown) => { err.hidden = false; err.textContent = ctx.fail(e) }

  async function draw() {
    err.hidden = true
    let grants: EmergencyGrant[]
    try { grants = await ctx.pass.emergencyList() } catch (e) { root.replaceChildren(head(), err); fail(e); return }
    grants = grants.map((g) => (g.email ? g : { ...g, email: t('emergency.unknownContact') }))
    const body =
      view.k === 'add' ? addView()
      : view.k === 'grant' ? grantView(grants.find((g) => g.id === (view as { id: string }).id))
      : view.k === 'open' ? openView((view as { id: string }).id)
      : listView(grants)
    root.replaceChildren(head(), err, body)
  }
  const to = (v: typeof view) => { view = v; void draw() }
  const act = async (fn: () => Promise<void>, next: typeof view = { k: 'list' }) => { try { await fn(); view = next; await draw() } catch (e) { fail(e) } }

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

  /** A grant someone offered me that I have not answered: not a link to a detail view, it carries the Accept button. */
  function inviteRow(g: EmergencyGrant) {
    const btn = h('button', { class: 'primary sm', type: 'button' }, t('emergency.accept'))
    btn.addEventListener('click', async () => {
      btn.disabled = true
      try {
        if (!ctx.pass.emergencyAccept) throw new Error(t('emergency.acceptHere'))
        await ctx.pass.emergencyAccept(g.id)
        toast(t('emergency.accepted'))
        await draw()
      } catch (e) { btn.disabled = false; fail(e) }
    })
    return h('div', { class: 'em-row em-invite' },
      av(g.email), h('span', { class: 'em-who' }, h('b', {}, g.email), h('small', {}, t('emergency.meta.invitedYou', { wait: t('emergency.waitMeta', { n: g.waitDays }) }))), btn)
  }

  function listView(grants: EmergencyGrant[]) {
    const mine = grants.filter((g) => g.direction === 'grantor')
    const theirs = grants.filter((g) => g.direction === 'grantee')
    return h('div', { class: 'em-body' },
      callout({ tone: 'warn', icon: 'shield', title: t('emergency.note.title'), body: t('emergency.note.body') }),
      h('div', { class: 'em-sec' }, t('emergency.contacts')),
      mine.length ? h('div', { class: 'em-card' }, ...mine.map((g) => row(g, () => to({ k: 'grant', id: g.id })))) : h('p', { class: 'em-empty' }, t('emergency.none')),
      h('button', { class: 'em-add', type: 'button', onclick: () => to({ k: 'add' }) }, icon('plus', 15), t('emergency.add')),
      h('p', { class: 'em-foot' }, t('emergency.foot')),
      ...(theirs.length ? [h('div', { class: 'em-sec' }, t('emergency.asGrantee')), h('div', { class: 'em-card' }, ...theirs.map((g) => (state(g) === 'invited' ? inviteRow(g) : row(g, () => to({ k: 'grant', id: g.id })))))] : []))
  }

  function addView() {
    const email = h('input', { type: 'email', required: true, autocomplete: 'off', placeholder: 'name@example.com' })
    const emailF = field({ label: t('emergency.email'), icon: 'mail', input: email })
    let days = 7
    const wait = segmented<string>({ label: t('emergency.wait'), value: '7', onChange: (v) => { days = Number(v) },
      options: ['1', '3', '7', '14', '30'].map((d) => ({ value: d, label: d === '1' ? t('emergency.waitOpt1') : t('emergency.waitOpt', { n: d }) })) })
    const form = h('form', { class: 'em-form card-form' },
      emailF.el, h('div', { class: 'field' }, h('div', { class: 't-label' }, t('emergency.wait')), wait),
      h('div', { class: 'em-actions' },
        h('button', { type: 'button', onclick: () => to({ k: 'list' }) }, t('emergency.cancel')),
        h('button', { class: 'primary', type: 'submit' }, t('emergency.invite'))))
    form.addEventListener('submit', (e) => { e.preventDefault(); void invite(email.value.trim(), days) })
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
      if (s === 'accepted') {
        let seen = false
        let keyFp = ''
        let repin: string | undefined
        const fp = h('div', { class: 'em-info' }, h('small', {}, t('emergency.safety.loading')))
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
        go.addEventListener('click', async () => {
          go.disabled = true
          try {
            await confirmWithSafety(ctx.pass, g.id, seen, ok.checked, keyFp, repin)
            toast(t('emergency.confirmed', { email: g.email })); view = { k: 'list' }; await draw()
          } catch (e) {
            const pe = peerError(e)
            if (pe?.code === 'peer_key_changed') { repin = g.email; show(pe.newDigits, pe.newKeyFp, t('emergency.safety.changed', { email: g.email })); go.textContent = t('emergency.safety.trustNew') }
            else if (pe?.code === 'compare_required') show(pe.digits, pe.keyFp)
            else { fail(e); sync() }
          }
        })
        void (async () => {
          try { const sf = await ctx.pass.emergencySafety(g.id); show(sf.digits, sf.key_fp) } catch (e) { fp.replaceChildren(); fail(e) }
        })()
        parts.push(who, h('div', { class: 'em-info' }, h('b', {}, t('emergency.confirm.title', { email: g.email })), h('p', {}, t('emergency.confirm.body'))),
          fp, h('label', {}, ok, t('emergency.safety.matches')), go)
      } else if (s === 'requested') {
        const n = daysLeft(g)
        const title = g.mailPending ? t('emergency.mailPending') : n === 0 ? t('emergency.opensSoon') : n === 1 ? t('emergency.opensIn1') : t('emergency.opensIn', { n })
        parts.push(
          h('div', { class: 'em-person' }, av(g.email), h('div', {}, h('b', {}, t('emergency.asked', { email: g.email })), h('small', {}, requestLine(g)))),
          h('div', { class: 'em-info' }, icon('clock', 18), h('div', {}, h('b', {}, title), ...(g.mailPending ? [] : [h('p', {}, t('emergency.opensOn', { date: fmtDay(opensAt(g)) }))]))),
          h('p', { class: 'em-foot' }, t('emergency.emailsDaily', { n: g.waitDays, email: g.email })),
          h('button', { class: 'primary', type: 'button', onclick: () => void act(async () => { await ctx.pass.emergencyDecide(g.id, false); toast(t('emergency.denied', { email: g.email })) }) }, t('emergency.deny')),
          h('button', { type: 'button', onclick: () => void act(async () => { await ctx.pass.emergencyDecide(g.id, true); toast(t('emergency.allowed', { email: g.email })) }) }, t('emergency.allow')))
      } else {
        parts.push(who, h('p', { class: 'em-foot' }, t('emergency.meta.' + s, { wait: t('emergency.waitMeta', { n: g.waitDays }) })))
      }
    } else {
      parts.push(who, h('div', { class: 'em-sec' }, t('emergency.yourAccess')))
      if (s === 'active') {
        parts.push(h('button', { class: 'primary', type: 'button', onclick: () => void act(async () => { await ctx.pass.emergencyRequest(g.id); toast(t('emergency.requested')) }, { k: 'grant', id: g.id }) }, t('emergency.request')))
      } else if (s === 'requested') {
        const n = daysLeft(g)
        const ready = canOpen(g)
        const wait = g.mailPending ? t('emergency.mailPending') : n === 0 ? t('emergency.waitingNow') : n === 1 ? t('emergency.waiting1') : t('emergency.waiting', { n })
        const open = ready
          ? h('button', { class: 'primary', type: 'button', onclick: () => to({ k: 'open', id: g.id }) }, t('emergency.open'))
          : h('button', { type: 'button', disabled: true }, g.mailPending ? t('emergency.open') : t('emergency.opensOnDay', { date: fmtDay(opensAt(g)) }))
        parts.push(h('div', { class: 'em-info' }, icon('clock', 18), h('div', {}, h('p', {}, wait), h('small', {}, requestLine(g)))), open)
      } else if (s === 'accepted') {
        const box = h('div', { class: 'em-info' }, h('small', {}, t('emergency.safety.loading')))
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
    return h('div', { class: 'em-body' }, ...parts)
  }

  function openView(id: string) {
    const box = h('div', { class: 'em-body' }, backBtn(), h('p', { class: 'em-foot' }, t('emergency.loading')))
    void (async () => {
      try {
        const vaults = (await ctx.pass.emergencyOpen(id)) as unknown as { id: string; name: string; items?: { id: string; item: Item }[] }[]
        box.replaceChildren(backBtn(), h('p', { class: 'em-ro' }, icon('eye', 14), t('emergency.readonly')),
          ...(vaults.length ? vaults.map(vaultView) : [h('p', { class: 'em-empty' }, t('emergency.noVaults'))]))
      } catch (e) { box.querySelector('p')?.remove(); fail(e) }
    })()
    return box
  }

  function vaultView(v: { id: string; name: string; items?: { id: string; item: Item }[] }) {
    const items = v.items ?? []
    return h('section', { class: 'em-vault' }, h('div', { class: 'em-sec' }, v.name),
      items.length ? h('div', { class: 'em-card' }, ...items.map((r) => itemView(r.item))) : h('p', { class: 'em-empty' }, t('emergency.noItems')))
  }

  const SECRET = new Set(['password', 'pin', 'ssh_private', 'concealed', 'totp'])
  function itemView(item: Item) {
    const fields = (item.fields ?? []).filter((f) => f.value)
    return h('div', { class: 'em-item' }, h('b', {}, item.title || t('emergency.untitled')),
      ...(item.urls?.length ? [h('small', {}, item.urls[0]!)] : []),
      ...fields.map((f) => {
        const secret = SECRET.has(f.kind)
        const val = h('span', { class: 'em-val' }, secret ? '••••••••' : f.value)
        const btn = h('button', { class: 'em-reveal', type: 'button' }, t('emergency.reveal'))
        let shown = false
        btn.addEventListener('click', () => { shown = !shown; val.textContent = shown ? f.value : '••••••••'; btn.textContent = t(shown ? 'emergency.hide' : 'emergency.reveal') })
        return h('div', { class: 'em-field' }, h('span', { class: 'em-k' }, f.name), val, ...(secret ? [btn] : []))
      }),
      ...(item.notes ? [h('p', { class: 'em-notes' }, item.notes)] : []))
  }

  void draw()
  return root
}
