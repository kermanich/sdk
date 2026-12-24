// Against ../fake, which says what ../talk.jsonl says. The real program is tested with the same file.
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { KermanichError, take } from "./index.js";

const fake = fileURLToPath(new URL("../fake", import.meta.url));
const code = (code) => (e) => e instanceof KermanichError && e.code === code;

test("it says and understands what the program does", async () => {
  process.env.KERMANICH_PROGRAM = `${fake}-is-not-there`;
  await assert.rejects(take("shop"), code("NoProgram"));
  process.env.KERMANICH_PROGRAM = fake;
  const env = await take("shop", { wait: "5s" });
  assert.deepEqual([env.namespace, env.name, env.commit], ["/test/shop-1", "shop-1", "c"]);
  await env.patch({ "Service/web": { copies: 2, "env.LOG": "debug" } });
  await assert.rejects(env.patch({ "Service/web": { wrong: 1 } }), code("BadSpec"));
  assert.equal(String(await env.address("Service/web")), "127.0.0.1:8080");
  assert.equal(await env.secret("Secret/word", "word"), "open sesame");
  assert.equal(await env.logs("Service/web"), "it began\n");
  await env.reset();
  // Two questions at once, and the second one is answered first.
  const both = await Promise.all([1, 2].map((port) => env.address("Service/web", port)));
  assert.deepEqual(both.map((a) => a.port), [1, 2]);
  await env.give();
  await env.give();
  await assert.rejects(env.logs("Service/ends-you"), code("Gone"));
  // The next one gets a new program.
  await (await take("shop")).give();
});
test("a process that forgets to give ends all the same", async () => {
  const script = `import { take } from ${JSON.stringify(new URL("./index.js", import.meta.url).href)};
    console.log((await take("shop")).name);`;
  const out = await new Promise((resolve, reject) => {
    const o = { env: { ...process.env, KERMANICH_PROGRAM: fake }, timeout: 10_000 };
    execFile(process.execPath, ["--input-type=module", "-e", script], o, (e, out) => (e ? reject(e) : resolve(out)));
  });
  assert.equal(out, "shop-1\n");
});
