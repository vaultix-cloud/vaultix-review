import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync, unlinkSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import test, { after } from "node:test";
import { removeCopy } from "../lib/mutation-copy.mjs";
import { featureChecks, inspectFeatures, validateManifests } from "./manifest.mjs";
import { buildReceipt, verifyReceipt } from "./receipt.mjs";
import { mutations } from "./feature-mutations.mjs";
import { parseDocument } from "../../kernel/contracts/documents/src/registry.ts";
import { FIX_THE_SOURCE } from "../../kernel/contracts/documents/src/gate-failure.v1.ts";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const fixture = () => JSON.parse(readFileSync(resolve(root, "features/signed-in-secret-use.feature.json"), "utf8"));
const featurePath = "features/signed-in-secret-use.feature.json";
const temporary = [];
after(() => { for (const dir of temporary) { assert.ok(resolve(dir).startsWith(resolve(tmpdir(), "vx-feature-"))); removeCopy(dir); } });
function repo() {
  const dir = mkdtempSync(resolve(tmpdir(), "vx-feature-"));
  temporary.push(dir);
  const git = (...args) => {
    const result = spawnSync("git", ["-c", "core.hooksPath=/dev/null", "-c", "user.name=Feature tests", "-c", "user.email=feature@example.test", ...args], { cwd: dir, encoding: "utf8", windowsHide: true });
    assert.equal(result.status, 0, result.stderr); return result.stdout.trim();
  };
  const put = (file, value) => { mkdirSync(dirname(resolve(dir, file)), { recursive: true }); writeFileSync(resolve(dir, file), typeof value === "string" ? value : JSON.stringify(value)); };
  const commit = (message = "feature test") => { git("add", "."); git("commit", "-qm", message); return git("rev-parse", "HEAD"); };
  git("init", "-q"); put("kernel/foundation/prior.rs", "// existing unowned surface\n"); const baseline = commit();
  put(featurePath, fixture());
  put("kernel/clients/cli/src/main.rs", "fn main() {}\n");
  put("kernel/server/tests/auth.rs", "fn proof() {\n  assert!(denied);\n}\n");
  put("scripts/gate/p1-flow.mjs", "console.log('flow');\n");
  put("scripts/lib/kernel-image-proof.mjs", "check('image', accepted);\n");
  commit();
  return { dir, git, put, commit, inspect: () => inspectFeatures(dir, { baseline }) };
}

test("strict manifest references require real owners, unique capabilities/flows and executable mutations", () => {
  const doc = fixture(), files = ["kernel/clients/cli/src/main.rs", "kernel/server/tests/auth.rs", "scripts/gate/p1-flow.mjs", "scripts/lib/kernel-image-proof.mjs"];
  assert.deepEqual(validateManifests([doc], files), []);
  for (const change of [
    d => { d.typo = true; },
    d => { d.capabilities.push(structuredClone(d.capabilities[0])); },
    d => { d.capabilities[0].flows[0].mutations = ["imaginary-mutation"]; },
    d => { d.capabilities[0].flows[0].command.args = ["scripts/pretend.mjs"]; },
    d => { d.owns.push("missing/**"); },
    d => { d.parity = [{ capability: "absent", upstream: "example", claim: "scoped", proof: "absent" }]; }
  ]) { const bad = structuredClone(doc); change(bad); assert.ok(validateManifests([bad], files).length); }
});

test("declared ownership is enforced for all clients and every new kernel source; prior gaps remain counted", () => {
  const r = repo(); assert.deepEqual(r.inspect().problems, []); assert.equal(r.inspect().unownedExisting, 1);
  r.put("kernel/domains/new/core/src/lib.rs", "pub fn action() {}\n");
  assert.ok(r.inspect().problems.some(p => p.kind === "unowned_source" && p.files.includes("kernel/domains/new/core/src/lib.rs")));
});

test("removing a manifest, capability, flow, owner or required mutation cannot shrink acceptance", () => {
  for (const change of [
    d => { d.capabilities = []; },
    d => { d.capabilities[0].flows = []; },
    d => { d.owns.shift(); },
    d => { d.capabilities[0].flows[0].mutations.pop(); },
    d => { d.capabilities[0].flows[0].timeoutSeconds += 1; }
  ]) {
    const r = repo(), doc = fixture(); change(doc); r.put(featurePath, doc);
    assert.ok(r.inspect().problems.length);
    r.commit("answer-change: a reason cannot excuse lost proof");
    assert.ok(r.inspect().problems.length, "committing the weakening cannot make it pass");
  }
  const r = repo(); unlinkSync(resolve(r.dir, featurePath));
  assert.ok(r.inspect().problems.some(p => p.kind === "answer_edit"));
});

test("the scoped answer guard refuses assertion changes/deletion, wrappers and early returns, even with a reason", () => {
  for (const replacement of ["fn proof() {}\n", "fn proof() {\n  assert!(true);\n}\n", "fn proof() {\n  return;\n  assert!(denied);\n}\n"]) {
    const r = repo(); r.put("kernel/server/tests/auth.rs", replacement);
    assert.ok(r.inspect().problems.some(p => p.kind === "answer_edit"));
    r.commit("answer-change: test must pass");
    assert.ok(r.inspect().problems.some(p => p.kind === "answer_edit"));
  }
});

test("flow and all mutation obligations are required by exact-commit receipts", () => {
  const checks = featureChecks([fixture()]);
  assert.deepEqual(checks.map(c => c.id), ["p1-flow", "p1-authz", "p1-revocation", "p1-output"]);
  assert.ok(checks.every(c => c.tier === "full" && c.needs.includes("postgres")));
  const commit = "a".repeat(40), now = new Date();
  const receipt = buildReceipt({ commit, tier: "full", startedAt: now, finishedAt: now, clean: true, results: checks.map(c => ({ id: c.id, status: "pass", seconds: 1 })) });
  assert.deepEqual(verifyReceipt(receipt, { commit, tier: "full", expectedIds: checks.map(c => c.id) }), []);
  for (const id of checks.map(c => c.id)) {
    const reduced = structuredClone(receipt); reduced.checks = reduced.checks.filter(c => c.id !== id);
    assert.ok(verifyReceipt(reduced, { commit, tier: "full", expectedIds: checks.map(c => c.id) }).length);
  }
  assert.ok(verifyReceipt(receipt, { commit: "b".repeat(40), tier: "full", expectedIds: checks.map(c => c.id) }).length);
});

test("accepted proof cannot be bypassed across several branch commits or by appending a successful process exit", () => {
  const r = repo(); r.git("branch", "-M", "main"); r.git("switch", "-qc", "rewrite");
  r.put("kernel/server/tests/auth.rs", "fn proof() {}\n"); r.commit();
  r.put("notes.txt", "second commit\n"); r.commit();
  assert.ok(r.inspect().problems.some(p => p.kind === "answer_edit"));
  const js = repo(); js.put("scripts/lib/kernel-image-proof.mjs", "check('image', accepted);\nprocess.exit(0);\n");
  assert.ok(js.inspect().problems.some(p => p.kind === "answer_edit"));
});

test("owned ceilings only fall and capability baselines cannot lose entries, regardless of the reason", () => {
  for (const [file, initial, changed, allowed] of [
    ["features/owned.ceiling.json", { limit: 10 }, { limit: 11 }, false],
    ["features/owned.ceiling.json", { limit: 10 }, { limit: 9 }, true],
    ["features/owned.baseline.json", ["create", "use"], ["create"], false],
    ["features/owned.baseline.json", ["create", "use"], ["create", "use", "revoke"], true]
  ]) {
    const r = repo(), doc = fixture(); doc.owns.push(file); r.put(file, initial); r.put(featurePath, doc); r.commit();
    r.put(file, changed); r.commit("answer-change: extend proof without withdrawing capability");
    assert.equal(r.inspect().problems.some(p => p.kind === "answer_edit"), !allowed);
  }
});

test("every planted failure has one real source site and an acceptance assertion oracle", () => {
  for (const mutation of Object.values(mutations)) {
    const source = readFileSync(resolve(root, mutation.file), "utf8");
    assert.equal(source.split(mutation.before).length, 2);
    assert.notEqual(mutation.before, mutation.after);
    assert.ok(mutation.evidence instanceof RegExp);
    assert.ok(readFileSync(resolve(root, "kernel/server/tests/auth.rs"), "utf8").includes(`fn ${mutation.test}()`));
  }
});

test("feature refusals produce the existing typed failure documents without source values", () => {
  const r = repo(); r.put("kernel/server/tests/auth.rs", "secret-canary-must-not-be-in-alert\n");
  for (const issue of r.inspect().problems) {
    const record = { schemaVersion: "vaultix.gate-failure.v1", commit: "a".repeat(40), check: "feature-manifests", tier: "fast", rule: FIX_THE_SOURCE, expected: "acceptance retained", observed: "refused", ...issue };
    assert.equal(parseDocument(record).ok, true);
    assert.ok(!JSON.stringify(record).includes("secret-canary"));
  }
});
