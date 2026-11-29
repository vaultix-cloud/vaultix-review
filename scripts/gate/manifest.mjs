// First scoped delivery enforcement. Existing unowned kernel code stays visible;
// every new kernel source after P0, and the whole client scope, needs an owner.
import { spawnSync } from "node:child_process";
import { existsSync, lstatSync, readFileSync } from "node:fs";
import { posix, resolve } from "node:path";
import { parseDocument } from "../../kernel/contracts/documents/src/registry.ts";
import { mutations } from "./feature-mutations.mjs";

export const coverageStart = "c4df7f0244d8de1c9de520765d514c914f72b7df";
const manifestPath = path => /^features\/[a-z][a-z0-9-]*\.feature\.json$/.test(path);
const sourcePath = path => /^kernel\/.*\.(rs|ts|svelte)$/.test(path) && !path.includes("/tests/") && !path.endsWith(".test.ts");
const matches = (file, glob) => posix.matchesGlob(file, glob);
function git(root, args, allowMissing = false) {
  const result = spawnSync("git", args, { cwd: root, encoding: "utf8", windowsHide: true, maxBuffer: 16 * 1024 * 1024 });
  if (result.status !== 0 && !allowMissing) throw new Error("Feature ownership requires readable local git history.");
  return result.status === 0 ? result.stdout : null;
}
const paths = text => (text ?? "").split("\0").filter(Boolean);
const issue = (kind, fields) => ({ kind, ...fields });
const invalid = () => issue("manifest_invalid", { feature: "signed-in-secret-use", problems: [{ path: "features", expected: "valid manifests with unique flows, existing owners and executable mutations" }] });
const answerKind = file => /ceiling/i.test(file) ? "ceiling" : /baseline/i.test(file) ? "baseline" : /snapshot/i.test(file) ? "snapshot" : /golden/i.test(file) ? "golden" : "assertion";
const answer = file => issue("answer_edit", { edits: [{ file, what: answerKind(file) }] });
const lines = text => text.split(/\r?\n/).map(line => line.trim()).filter(line => line && !line.startsWith("//"));
function retained(before, after, allowAppend = false) {
  const expected = lines(before), actual = lines(after);
  // Preserve the accepted program, not merely its assertion tokens: keeping an
  // assertion behind a new `return` or `if false` must fail too. New tests may be
  // appended. Refactoring accepted proof requires a separately reviewed guard
  // change; a commit-message reason alone never authorizes weakening it.
  return (allowAppend || expected.length === actual.length) && expected.every((line, index) => actual[index] === line);
}
function acceptance(file, text) {
  if (answerKind(file) !== "assertion") return text;
  if (/\/tests\/|\.test\.mjs$|proof\.mjs$|\/p1-flow\.mjs$/.test(file)) return text;
  const at = text.indexOf("#[cfg(test)]");
  return at < 0 ? "" : text.slice(at);
}
function jsonRatchet(before, after, ceiling) {
  if (typeof before === "number") return typeof after === "number" && (ceiling ? after <= before : after === before);
  if (Array.isArray(before)) return Array.isArray(after) && before.every(value => after.some(next => JSON.stringify(next) === JSON.stringify(value)));
  if (before && typeof before === "object") return after && typeof after === "object" && !Array.isArray(after) && Object.keys(before).every(key => Object.hasOwn(after, key) && jsonRatchet(before[key], after[key], ceiling));
  return before === after;
}
function answerRetained(file, before, after, reason) {
  if (retained(before, after, file.endsWith(".rs"))) return true;
  const kind = answerKind(file);
  if (!reason || !["ceiling", "baseline"].includes(kind)) return false;
  try { return Boolean(jsonRatchet(JSON.parse(before), JSON.parse(after), kind === "ceiling")); } catch { return false; }
}
/** Strict structural AND referential validation. Does not execute a manifest command. */
export function validateManifests(documents, files, knownMutations = mutations) {
  const names = new Set(), flows = new Set(), problems = [];
  for (const document of documents) {
    const parsed = parseDocument(document);
    if (!parsed.ok || parsed.id !== "vaultix.feature.v1") { problems.push(invalid()); continue; }
    if (names.has(document.name)) problems.push(invalid());
    names.add(document.name);
    const capabilities = new Set(), ownFlows = new Set();
    for (const capability of document.capabilities) {
      if (capabilities.has(capability.id)) problems.push(invalid());
      capabilities.add(capability.id);
      for (const flow of capability.flows) {
        // The first runtime is intentionally specific. A later feature supplies its
        // own real runtime and mutation harness; it cannot silently reuse P1 proof.
        if (flow.id !== "p1-flow" || JSON.stringify(flow.command) !== JSON.stringify({ program: "node", args: ["scripts/gate/p1-flow.mjs"] })
          || flows.has(flow.id) || flow.mutations.some(id => !knownMutations[id])) problems.push(invalid());
        flows.add(flow.id); ownFlows.add(flow.id);
      }
    }
    if (document.owns.some(glob => !files.some(file => matches(file, glob)))) problems.push(invalid());
    if (document.parity?.some(row => !capabilities.has(row.capability) || !ownFlows.has(row.proof))) problems.push(invalid());
  }
  return problems;
}

/** Compare the checkout to both its parent and HEAD. This catches committed edits,
 * dirty edits and removal of a whole manifest. No mutable ratchet file to recapture. */
export function inspectFeatures(root, { baseline = coverageStart } = {}) {
  const files = [...new Set(paths(git(root, ["ls-files", "--cached", "--others", "--exclude-standard", "-z"])))].filter(file => existsSync(resolve(root, file)));
  const manifests = files.filter(manifestPath), documents = [], problems = [];
  for (const file of manifests) {
    try {
      if (lstatSync(resolve(root, file)).isSymbolicLink()) throw new Error();
      const doc = JSON.parse(readFileSync(resolve(root, file), "utf8"));
      if (file !== `features/${doc.name}.feature.json`) throw new Error();
      documents.push(doc);
    } catch { problems.push(invalid()); }
  }
  problems.push(...validateManifests(documents, files));
  const baseFiles = paths(git(root, ["ls-tree", "-rz", "--name-only", baseline]));
  const owned = file => documents.some(doc => Array.isArray(doc.owns) && doc.owns.some(glob => typeof glob === "string" && matches(file, glob)));
  const source = files.filter(sourcePath);
  const uncovered = source.filter(file => !owned(file));
  const required = uncovered.filter(file => file.startsWith("kernel/clients/cli/src/") || !baseFiles.includes(file));
  if (required.length) problems.push(issue("unowned_source", { files: required.slice(0, 50) }));
  for (const file of files.filter(owned)) if (lstatSync(resolve(root, file)).isSymbolicLink()) problems.push(invalid());
  const reason = /(?:^|\n)answer-change: \S[^\n]*/.test(git(root, ["log", "-1", "--format=%B"]));
  const mainBase = git(root, ["merge-base", "HEAD", "refs/heads/main"], true)?.trim();
  for (const revision of new Set(["HEAD^", "HEAD", ...(mainBase ? [mainBase] : [])])) {
    const previousFiles = paths(git(root, ["ls-tree", "-rz", "--name-only", revision], true));
    for (const file of previousFiles.filter(manifestPath)) {
      const before = JSON.parse(git(root, ["show", `${revision}:${file}`]));
      const after = documents.find(doc => doc.name === before.name);
      if (!after || !parseDocument(after).ok) { problems.push(answer(file)); continue; }
      const capabilities = new Map(after.capabilities.map(cap => [cap.id, cap]));
      const lost = before.owns.some(glob => !after.owns.includes(glob)) || before.capabilities.some(cap => {
        const next = capabilities.get(cap.id);
        return !next || cap.flows.some(flow => {
          const following = next.flows.find(item => item.id === flow.id);
          return !following || following.kind !== flow.kind || JSON.stringify(following.command) !== JSON.stringify(flow.command)
            || following.timeoutSeconds > flow.timeoutSeconds || flow.mutations.some(id => !following.mutations.includes(id));
        });
      }) || (before.parity ?? []).some(row => !(after.parity ?? []).some(next => JSON.stringify(next) === JSON.stringify(row)));
      if (lost) problems.push(answer(file));
      for (const path of previousFiles.filter(path => before.owns.some(glob => matches(path, glob)))) {
        const oldText = git(root, ["show", `${revision}:${path}`]);
        const oldAcceptance = acceptance(path, oldText);
        if (!oldAcceptance) continue;
        const newAcceptance = existsSync(resolve(root, path)) ? acceptance(path, readFileSync(resolve(root, path), "utf8")) : "";
        if (!answerRetained(path, oldAcceptance, newAcceptance, reason)) problems.push(answer(path));
      }
    }
  }
  return { documents, problems, unownedExisting: uncovered.length - required.length };
}

/** Flow and mutation ids join the SAME registry/receipt as every other gate check.
 * All declared flows run on every full gate; changes cannot get a stale partial pass. */
export function featureChecks(documents) {
  return documents.flatMap(doc => doc.capabilities.flatMap(cap => cap.flows.flatMap(flow => [
    { id: flow.id, title: `${doc.title}: ${flow.id}`, tier: "full", command: flow.command, timeoutSeconds: flow.timeoutSeconds,
      serial: "cargo", needs: ["postgres"], after: ["kernel-client-build"], expect: "the declared feature flow passes against the real client, server and store" },
    ...flow.mutations.map(id => ({ id, title: `${flow.id}: ${id}`, tier: "full", command: { program: "node", args: ["scripts/gate/p1-flow.mjs", "--mutation", id] },
      timeoutSeconds: 1800, serial: "cargo", needs: ["postgres"], after: [flow.id], expect: "the planted failure compiles and is caught by the declared real feature flow" }))
  ])));
}
