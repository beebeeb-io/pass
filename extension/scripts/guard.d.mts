export const PROD_API: string
export function isLocalHost(host: string): boolean
export function isLocalUrl(u: string): boolean
export function checkApiUrl(env?: Record<string, string | undefined>): any
export function assertLocalBuild(dir: string): any
