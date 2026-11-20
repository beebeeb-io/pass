// Must be the first import of capture.ts: e2e/lib/app.ts reads E2E_MAILPIT_URL when it loads.
process.env.E2E_MAILPIT_URL ??= `http://localhost:${process.env.PASS_PORT_MAILPIT ?? 8026}`
export {}
