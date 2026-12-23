// Node test: envelope round trip + a mock-server sync through the fetch driver.
// Run: wasm-pack build crates/beebeeb-pass-wasm --target nodejs --out-dir pkg-node && node crates/beebeeb-pass-wasm/tests/roundtrip.mjs
import assert from "node:assert/strict";
import { createRequire } from "node:module";
const { PassSession } = createRequire(import.meta.url)("../pkg-node/beebeeb_pass_wasm.js");

const master = new Uint8Array(32).fill(7);
const vaults = new Map(), items = new Map();
let rev = 0;
const fetchDriver = async (method, path, body) => {
  const b = body ? JSON.parse(body) : null;
  const u = new URL(path, "http://x"); const p = u.pathname.split("/").slice(3);
  const json = (status, o) => ({ status, body: JSON.stringify(o) });
  if (p[0] === "vaults" && p.length === 1) {
    if (method === "POST") { vaults.set(b.id, { ...b, role: "owner", revision: ++rev }); return json(201, { id: b.id, revision: rev }); }
    return json(200, { vaults: [...vaults.values()] });
  }
  if (p[2] === "items" && p.length === 3) return json(200, { revision: rev, items: [...items.entries()].map(([id, r]) => ({ id, ...r })) });
  if (p[2] === "items") {
    const id = p[3], cur = items.get(id);
    if (method === "PUT") {
      if ((cur?.revision ?? 0) !== b.base_revision) return json(409, { current_revision: cur?.revision ?? 0 });
      items.set(id, { revision: ++rev, deleted: false, ciphertext: b.ciphertext }); return json(200, { revision: rev });
    }
    items.set(id, { revision: ++rev, deleted: true }); return json(200, { revision: rev });
  }
  return json(404, {});
};

const item = { v: 2, type: "login", title: "Example", fields: [{ id: crypto.randomUUID(), name: "pw", kind: "hidden", value: "hunter2" }],
  urls: ["https://example.com"], notes: "n", created: 1, updated: 1,
  tags: [], favorite: false, pinned: false, passkeys: [], attachments: [], sections: [] };

const s = new PassSession(master, fetchDriver);
const { id: vid } = await s.createVault("Personal", "key");
const iid = PassSession.newId();

// Pure envelope round trip, wrong ids fail (AAD binding).
const env = s.sealItem(vid, iid, item);
assert.equal(env[0], 2);
assert.deepEqual(s.openItem(vid, iid, env), item);
assert.throws(() => s.openItem(vid, PassSession.newId(), env));

// Sync through the driver; a second session from the same master reads it back.
const r1 = await s.saveItem(vid, iid, item, 0);
await assert.rejects(s.saveItem(vid, iid, item, 0), /conflict:/);
const s2 = new PassSession(master, fetchDriver);
const list = await s2.listVaults();
assert.equal(list[0].name, "Personal");
const pulled = await s2.pullItems(vid, 0);
assert.deepEqual(pulled.items[0].item, item);
assert.equal(pulled.items[0].revision, r1);
await s2.deleteItem(vid, iid, r1);
assert.equal((await s.pullItems(vid, 0)).items[0].deleted, true);
// A different master cannot open the vault.
await assert.rejects(new PassSession(new Uint8Array(32).fill(9), fetchDriver).listVaults());

// Auth: signed out + locked until signIn and unlock; lock drops the keys, unlock restores them.
const calls = [];
const authFetch = async (method, path, body, token) => {
  calls.push({ path, token });
  if (path.startsWith("/v1/opaque/login-start")) return { status: 401, body: "{}" };
  return fetchDriver(method, path, body);
};
const so = PassSession.signedOut(authFetch);
assert.equal(so.isSignedIn(), false);
assert.equal(so.isUnlocked(), false);
assert.throws(() => so.unlock(master), /wrong_state/);
await assert.rejects(so.listVaults(), /locked/);
// Wrong credentials: core maps 401 on login-start to one code; nothing is signed in. No token leaks on the login leg.
await assert.rejects(so.signIn("a@b.co", "pw"), /invalid_credentials/);
assert.equal(calls[0].path, "/v1/opaque/login-start");
assert.equal(calls[0].token, undefined);
assert.equal(so.isSignedIn(), false);
await assert.rejects(so.signIn("not-an-email", "pw"), /invalid_input/);
await assert.rejects(so.verifySecondFactor("123456"), /wrong_state/);

const t = new PassSession(master, fetchDriver);
assert.equal(t.isSignedIn() && t.isUnlocked(), true);
const { id: v2 } = await t.createVault("Work", "briefcase");
t.lock();
assert.equal(t.isUnlocked(), false);
assert.equal(t.isSignedIn(), true);
await assert.rejects(t.listVaults(), /locked/);
assert.throws(() => t.sealItem(v2, PassSession.newId(), item));
assert.throws(() => t.unlock(new Uint8Array(5)), /32 bytes/);
t.unlock(master);
assert.equal((await t.listVaults()).some((v) => v.name === "Work"), true);
t.signOut();
assert.equal(t.isSignedIn(), false);
assert.throws(() => t.unlock(master), /wrong_state/);
console.log("ok");
