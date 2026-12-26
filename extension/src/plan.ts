import type { PlanInfo, PlanState } from '../../ui/src/pass/types.ts'

/** The plans page of the account: the only place with this address. */
export const PLANS_URL = 'https://app.beebeeb.io/settings/billing?view=change'
/** Worker -> card: the save was refused because the plan ended. */
export const PLAN_ENDED = 'plan_ended'

type HasPlan = { plan?(ask?: boolean): Promise<PlanInfo | null> } // optional: the small fakes in the tests have none

/** What is known now, without a request: `(await pass.plan?.())?.state ?? 'full'`; an error is 'full' too. */
export async function planOf(pass: HasPlan): Promise<PlanState> {
  try { return (await pass.plan?.())?.state ?? 'full' } catch { return 'full' }
}

/** Can Pass keep something now: unlocked, and the plan is full. */
export async function canSave(pass: HasPlan & { state(): Promise<string> }): Promise<boolean> {
  try { return (await pass.state()) === 'unlocked' && (await planOf(pass)) === 'full' } catch { return false }
}
