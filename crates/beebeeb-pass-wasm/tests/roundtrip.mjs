// Node test: envelope round trip + a mock-server sync through the fetch driver.
// Run: wasm-pack build crates/beebeeb-pass-wasm --target nodejs --out-dir pkg-node && node crates/beebeeb-pass-wasm/tests/roundtrip.mjs
import assert from "node:assert/strict";
import { createRequire } from "node:module";
const { PassSession } = createRequire(import.meta.url)("../pkg-node/beebeeb_pass_wasm.js");

const master = new Uint8Array(32).fill(7);
const vaults = new Map(), itemsByVault = new Map();
let rev = 0;
const bulkPosts = [], putPosts = [];
let bulkMode = "ok"; // "ok" | "404" | "405" | "501"
let bumpNext = false;
const fetchDriver = async (method, path, body) => {
  const b = body ? JSON.parse(body) : null;
  const u = new URL(path, "http://x"); const p = u.pathname.split("/").slice(3);
  const json = (status, o) => ({ status, body: JSON.stringify(o) });
  if (p[0] === "vaults" && p.length === 1) {
    if (method === "POST") { vaults.set(b.id, { ...b, role: "owner", revision: ++rev }); itemsByVault.set(b.id, new Map()); return json(201, { id: b.id, revision: rev }); }
    return json(200, { vaults: [...vaults.values()] });
  }
  const vid = p[1];
  const items = itemsByVault.get(vid);
  if (!items) return json(404, {});
  if (p[2] === "items" && p.length === 3 && method === "GET") return json(200, { revision: rev, items: [...items.entries()].map(([id, r]) => ({ id, ...r })) });
  if (p[2] === "items" && p[3] === "bulk" && method === "POST") {
    bulkPosts.push({ vid, n: b.items.length });
    if (bulkMode !== "ok") return json(Number(bulkMode), { error: "no_bulk" });
    // Another device saved the first entry's item meanwhile: its bulk base is stale.
    if (bumpNext) { bumpNext = false; const first = items.get(b.items[0].id); if (first) items.set(b.items[0].id, { ...first, revision: ++rev }); }
    const results = [];
    for (const e of b.items) {
      const cur = items.get(e.id);
      if ((cur?.revision ?? 0) !== e.base_revision) {
        results.push({ id: e.id, status: "rejected", error: "revision_conflict", current_revision: cur?.revision ?? 0 });
        continue;
      }
      const r = ++rev;
      items.set(e.id, { revision: r, deleted: false, ciphertext: e.ciphertext });
      results.push({ id: e.id, status: cur ? "updated" : "created", revision: r });
    }
    return json(200, { revision: rev, results });
  }
  if (p[2] === "items") {
    const id = p[3], cur = items.get(id);
    if (method === "PUT") {
      putPosts.push({ vid, id });
      if ((cur?.revision ?? 0) !== b.base_revision) return json(409, { current_revision: cur?.revision ?? 0 });
      items.set(id, { revision: ++rev, deleted: false, ciphertext: b.ciphertext }); return json(200, { revision: rev });
    }
    if (method === "DELETE") { items.set(id, { revision: ++rev, deleted: true }); return json(200, { revision: rev }); }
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

// Import: bulk batches, cross-vault dedupe, and the fallbacks.
const csvRows = (n, prefix) =>
  "name,url,username,password\n" +
  Array.from({ length: n }, (_, i) => `${prefix} ${i},https://${prefix.toLowerCase().replace(/\s+/g, "")}${i}.example.com,user${i},pw${i}`).join("\n") + "\n";
const bytesOf = (text) => new TextEncoder().encode(text);
const imp = new PassSession(master, fetchDriver);

// 450 items go in with 3 bulk requests (200 + 200 + 50), no single writes.
const { id: bulkVid } = await imp.createVault("Bulk", "key");
bulkPosts.length = 0; putPosts.length = 0;
const big = await imp.importCommit(bulkVid, "chrome-csv", bytesOf(csvRows(450, "BulkSite")), undefined);
assert.equal(big.imported, 450);
assert.deepEqual(big.failed, []);
assert.equal(bulkPosts.length, 3);
assert.equal(bulkPosts.reduce((a, b) => a + b.n, 0), 450);
assert.equal(bulkPosts.every((b) => b.vid === bulkVid && b.n <= 200), true);
assert.ok(bulkPosts[0].n === 200 && bulkPosts[1].n === 200 && bulkPosts[2].n === 50);
assert.equal(putPosts.length, 0);
assert.equal(itemsByVault.get(bulkVid).size, 450);

// A conflict in one joined item: the bulk answer refuses it, the single write merges and saves it.
const { id: confVid } = await imp.createVault("Conflict", "key");
const confCsv = csvRows(3, "Conf");
const firstConf = await imp.importCommit(confVid, "chrome-csv", bytesOf(confCsv), undefined);
assert.equal(firstConf.imported, 3);
const pulledConf = await imp.pullItems(confVid, 0);
const bRow = pulledConf.items.find((r) => r.item && r.item.title === "Conf 1");
assert.ok(bRow);
// Another device saves the item after this import's pull: the bulk write conflicts on that row.
bumpNext = true;
bulkPosts.length = 0; putPosts.length = 0;
const secondConf = await imp.importCommit(confVid, "chrome-csv", bytesOf(confCsv.replace("pw1", "pw1-new")), undefined);
assert.equal(secondConf.imported, 0);
assert.equal(secondConf.updated, 1);
assert.equal((secondConf.here ?? 0) + 0, 2);
assert.deepEqual(secondConf.failed, []);
assert.equal(bulkPosts.length, 1);
assert.equal(bulkPosts[0].n, 1);
assert.equal(putPosts.filter((p) => p.vid === confVid).length > 0, true);
const afterConf = await imp.pullItems(confVid, 0);
const finalB = afterConf.items.find((r) => r.id === bRow.id);
assert.equal(finalB.deleted, false);
assert.equal(finalB.item.fields.find((f) => f.name === "Password").value, "pw1-new");

// A server without the bulk route (404, 405, 501): every item goes one by one.
for (const mode of ["404", "405", "501"]) {
  const { id: v } = await imp.createVault("NoBulk " + mode, "key");
  bulkMode = mode; bulkPosts.length = 0; putPosts.length = 0;
  const r = await imp.importCommit(v, "chrome-csv", bytesOf(csvRows(5, "NoBulk" + mode)), undefined);
  assert.equal(r.imported, 5);
  assert.deepEqual(r.failed, []);
  assert.equal(bulkPosts.length, 1);
  assert.equal(putPosts.filter((p) => p.vid === v).length, 5);
  assert.equal(itemsByVault.get(v).size, 5);
  bulkMode = "ok";
}

// An item that sits in another own vault is matched there and not added into the target vault.
const { id: crossA } = await imp.createVault("Cross A", "key");
const { id: crossB } = await imp.createVault("Cross B", "key");
const crossCsv = csvRows(3, "CrossItem");
bulkPosts.length = 0; putPosts.length = 0;
const inA = await imp.importCommit(crossA, "chrome-csv", bytesOf(crossCsv), undefined);
assert.equal(inA.imported, 3);
assert.equal(bulkPosts.length, 1);
bulkPosts.length = 0; putPosts.length = 0;
const inB = await imp.importCommit(crossB, "chrome-csv", bytesOf(crossCsv), undefined);
assert.equal(inB.imported, 0);
assert.equal((inB.here ?? 0) + (inB.updated ?? 0), 3);
assert.deepEqual(inB.failed, []);
assert.equal(bulkPosts.every((b) => b.vid === crossA), true);
assert.equal(itemsByVault.get(crossB).size, 0);
assert.equal(itemsByVault.get(crossA).size, 3);

console.log("ok");
