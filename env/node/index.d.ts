/** What went wrong, and what to do. `code` stays the same in all releases and languages. */
export class KermanichError extends Error {
  readonly code: string;
  readonly text: string;
  readonly fix: string;
}
export interface Options {
  /** Of the pool. Not needed when its name is unique. */
  namespace?: string;
  /** How long to wait for a free one, for a patch to serve and for a reset, such as "30s". Default: "10m". */
  wait?: string;
}
export interface Address {
  readonly host: string;
  readonly port: number;
  /** `127.0.0.1:50123` */
  toString(): string;
}
type Json = string | number | boolean | null | Json[] | { [key: string]: Json };

/** Takes an environment from this pool, and waits until one is free. */
export function take(pool: string, options?: Options): Promise<Env>;

/** An environment that belongs to this test alone, until `give`. */
export class Env {
  private constructor();
  /** Its namespace, such as /test/shop-1. */
  readonly namespace: string;
  readonly name: string;
  /** The commit from which its files come. */
  readonly commit: string;
  /**
   * Lays other values over objects, and waits until they serve with them:
   * `{ "Service/payments": { image: "…", "env.MODE": "test" } }`. `null` takes a field away.
   */
  patch(changes: Record<string, Record<string, Json>>): Promise<void>;
  /** Where this test reaches a service or a database there. The port is needed only if it has several. */
  address(object: string, port?: number): Promise<Address>;
  /** The value that the programs there get. */
  secret(object: string, key: string): Promise<string>;
  /** The last lines of its programs, for the report of a test that failed. */
  logs(object: string): Promise<string>;
  /** As it was when it was taken: disks, files and patches. Between two tests of one file. */
  reset(): Promise<void>;
  /** Gives it back. Twice does no harm. */
  give(): Promise<void>;
  [Symbol.asyncDispose](): Promise<void>;
}
