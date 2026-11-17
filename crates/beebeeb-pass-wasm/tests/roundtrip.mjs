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

const item = { type: "login", title: "Example", fields: [{ id: crypto.randomUUID(), name: "pw", kind: "hidden", value: "hunter2" }],
  urls: ["https://example.com"], notes: "n", created: 1, updated: 1 };

const s = new PassSession(master, fetchDriver);
const { id: vid } = await s.createVault("Personal", "key");
const iid = PassSession.newId();

// Pure envelope round trip, wrong ids fail (AAD binding).
const env = s.sealItem(vid, iid, item);
assert.equal(env[0], 1);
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
console.log("ok");
