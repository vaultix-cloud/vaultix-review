// Real consumer acceptance. The mutation mode copies tracked source and shares only
// a separate Cargo cache. Compilation errors, timeouts and missing DBs are failures
// of this check, never evidence that the acceptance assertions caught a mutation.
import { spawnSync } from "node:child_process";
import { copyFileSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { mutations } from "./feature-mutations.mjs";
import { removeCopy } from "../lib/mutation-copy.mjs";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const id = process.argv[2] === "--mutation" ? process.argv[3] : undefined;
const args = ["test", "--locked", "-p", "vaultixd", "--test", "auth"];
let copy;
function cargo(cwd, args, env = process.env) {
  const result = spawnSync("cargo", args, { cwd, env, encoding: "utf8", windowsHide: true, maxBuffer: 8 * 1024 * 1024, timeout: 600000 });
  const output = `${result.stdout ?? ""}${result.stderr ?? ""}`;
  process.stdout.write(output);
  if (result.error || result.signal) throw new Error("Cargo did not complete normally; no mutation result is valid.");
  return { status: result.status, output };
}
function build(cwd, env) {
  if (cargo(cwd, ["build", "--locked", "-p", "vx-client", "-p", "vaultixd", "--bins"], env).status !== 0 || cargo(cwd, [...args, "--no-run"], env).status !== 0) throw new Error("The acceptance binaries must compile before running the flow.");
}
function run(cwd, env) {
  const result = cargo(cwd, [...args, "--", "--test-threads=1"], env);
  if (/skipped:|test exceeded|budget exceeded/i.test(result.output)) throw new Error("Skipped or timed-out acceptance is not a flow result.");
  return result;
}
try {
  if (!process.env.VX_TEST_DATABASE_URL) throw new Error("P1 acceptance requires the gate's real disposable Postgres.");
  if (!id) {
    build(resolve(root, "kernel"), process.env);
    const result = run(resolve(root, "kernel"), process.env);
    if (result.status !== 0 || !/test result: ok\. 3 passed; 0 failed;/.test(result.output)) throw new Error("All three real auth and signed-in use journeys must pass.");
  } else {
    const mutation = mutations[id];
    if (!mutation) throw new Error("No executable mutation is registered for this id.");
    const cache = resolve(root, ".cache"); mkdirSync(cache, { recursive: true });
    copy = mkdtempSync(resolve(cache, "p1-flow-"));
    const listed = spawnSync("git", ["ls-files", "-z", "--", "kernel"], { cwd: root, encoding: "utf8", windowsHide: true, maxBuffer: 16 * 1024 * 1024 });
    if (listed.status !== 0) throw new Error("Cannot read the tracked kernel source for mutation proof.");
    for (const file of listed.stdout.split("\0").filter(Boolean)) {
      const from = resolve(root, file), to = resolve(copy, file);
      if (!relative(copy, to).startsWith(`kernel`) || lstatSync(from).isSymbolicLink()) throw new Error("Mutation copies require regular kernel files.");
      mkdirSync(dirname(to), { recursive: true }); copyFileSync(from, to);
    }
    const env = { ...process.env, CARGO_TARGET_DIR: resolve(root, ".cache/p1-flow-target") };
    const cwd = resolve(copy, "kernel");
    // Cargo may consider a same-named package fresh across successive source copies.
    // Keep dependency artifacts, but never reuse the two packages we mutate.
    if (cargo(cwd, ["clean", "-p", "vaultixd", "-p", "vx-client"], env).status !== 0) throw new Error("Cannot isolate the mutation baseline artifacts.");
    build(cwd, env);
    const baseline = run(cwd, env);
    if (baseline.status !== 0 || !/test result: ok\. 3 passed; 0 failed;/.test(baseline.output)) throw new Error("The unmodified copy must pass before planting a bug.");
    const file = resolve(copy, mutation.file), before = readFileSync(file, "utf8");
    if (before.split(mutation.before).length !== 2) throw new Error("The mutation must change exactly one source site.");
    writeFileSync(file, before.replace(mutation.before, () => mutation.after));
    build(cwd, env);
    const broken = run(cwd, env);
    if (broken.status !== 101 || !broken.output.includes(`test ${mutation.test} ... FAILED`) || !mutation.evidence.test(broken.output)) throw new Error("Mutation survived or failed without the expected acceptance assertion.");
    console.log(`Caught ${id}: compiled code failed ${mutation.test} at its acceptance assertion.`);
  }
} catch (error) {
  console.error(error.message); process.exitCode = 1;
} finally {
  if (copy) {
    // Resolve and verify the final deletion target, then refuse links in removeCopy.
    const local = relative(resolve(root, ".cache"), resolve(copy));
    if (!/^p1-flow-[A-Za-z0-9]+$/.test(local)) throw new Error("Refusing cleanup outside this mutation copy.");
    removeCopy(copy);
  }
}
