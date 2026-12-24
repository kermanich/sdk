// An environment of its own for each test, from a pool of kermanich. The program `kermanich` does the work: this file only
// talks to `kermanich env serve`. Its input is the claim, so everything goes back as soon as this process ends.
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";

const PROTOCOL = 1;

/** What went wrong, and what to do. `code` stays the same in all releases and languages. */
export class KermanichError extends Error {
  constructor(code, text, fix = "") {
    super(fix ? `${text} (${code})\n  next: ${fix}` : `${text} (${code})`);
    this.name = "KermanichError";
    Object.assign(this, { code, text, fix });
  }
}

class Program {
  #waiting = new Map();
  #last = 0;
  #child;
  constructor() {
    const name = process.env.KERMANICH_PROGRAM || "kermanich";
    this.#child = spawn(name, ["env", "serve"], { stdio: ["pipe", "pipe", "inherit"] });
    this.#child.on("error", (e) => this.#end(new KermanichError("NoProgram", `${name} does not start: ${e.message}`,
      "install kermanich, or name it in KERMANICH_PROGRAM")));
    this.#child.stdin.on("error", () => {}); // it has ended, and `close` says so
    const lines = createInterface({ input: this.#child.stdout });
    lines.on("line", (line) => {
      let a;
      try { a = JSON.parse(line); } catch { return; }
      const who = this.#waiting.get(a.id);
      if (!who) return;
      this.#waiting.delete(a.id);
      this.#hold();
      if (a.error) who.reject(new KermanichError(a.error.code, a.error.text, a.error.fix));
      else who.resolve(a.is);
    });
    lines.on("close", () => this.#end(new KermanichError("Gone", "`kermanich env serve` has ended", "see what it wrote above")));
    this.#hold();
  }
  /** It keeps this process alive only while somebody waits for an answer. */
  #hold() {
    const how = this.#waiting.size > 0 ? "ref" : "unref";
    this.#child[how]();
    this.#child.stdin[how]?.();
    this.#child.stdout[how]?.();
  }
  #end(error) {
    this.gone ??= error;
    for (const who of this.#waiting.values()) who.reject(this.gone);
    this.#waiting.clear();
    this.#hold();
  }
  ask(question) {
    if (this.gone) return Promise.reject(this.gone);
    return new Promise((resolve, reject) => {
      const id = ++this.#last;
      this.#waiting.set(id, { resolve, reject });
      this.#hold();
      this.#child.stdin.write(`${JSON.stringify({ id, ...question })}\n`);
    });
  }
}

let one;
/** One for all environments of this process. */
async function program() {
  if (!one || one.program.gone) {
    const p = new Program();
    one = { program: p, hello: p.ask({ call: "hello" }) };
  }
  const { program: p, hello } = one;
  const { protocol, version } = await hello;
  if (protocol !== PROTOCOL) {
    throw new KermanichError("OtherVersion", `kermanich ${version} speaks another version of this protocol`,
      "take a library and a program of the same release");
  }
  return p;
}

/** Takes an environment from this pool, and waits until one is free. */
export async function take(pool, { namespace, wait } = {}) {
  const p = await program();
  return new Env(p, await p.ask({ call: "take", pool, namespace, wait }), wait);
}

/** An environment that belongs to this test alone, until `give`. */
export class Env {
  #program;
  #wait;
  constructor(program, is, wait) {
    this.#program = program;
    this.#wait = wait;
    this.namespace = is.env;
    this.name = is.name;
    this.commit = is.commit;
  }
  #ask(call, more = {}) {
    return this.#program.ask({ call, env: this.namespace, ...more });
  }
  async patch(changes) {
    for (const [object, set] of Object.entries(changes)) await this.#ask("patch", { object, set, wait: this.#wait });
  }
  async address(object, port) {
    const { host, port: at } = await this.#ask("address", { object, port });
    return { host, port: at, toString: () => `${host}:${at}` };
  }
  async secret(object, key) {
    return (await this.#ask("secret", { object, key })).value;
  }
  async logs(object) {
    return (await this.#ask("logs", { object })).text;
  }
  async reset() {
    await this.#ask("reset", { wait: this.#wait });
  }
  async give() {
    await this.#ask("give");
  }
  async [Symbol.asyncDispose ?? Symbol.for("Symbol.asyncDispose")]() {
    await this.give();
  }
}
