package io.github.kermanich.env;

import java.net.InetSocketAddress;
import java.time.Duration;
import java.util.HashMap;
import java.util.Map;

/**
 * An environment that belongs to this test alone, until it is closed.
 *
 * <pre>{@code
 * try (Env env = Env.take("shop")) {
 *   env.patch("Service/payments", Map.of("env.MODE", "test"));
 *   InetSocketAddress web = env.address("Service/web"); // 127.0.0.1:50123
 * }
 * }</pre>
 *
 * The program {@code kermanich} does the work, signed in to an installation for tests. This library only talks to
 * {@code kermanich env serve}. Everything goes back as soon as this process ends.
 */
public final class Env implements AutoCloseable {
  private final Program program;
  private final Duration wait;
  private final Map<?, ?> is;

  private Env(Program program, Duration wait, Map<?, ?> is) {
    this.program = program;
    this.wait = wait;
    this.is = is;
  }

  /** Takes an environment from this pool, and waits up to 10 minutes until one is free. */
  public static Env take(String pool) { return take(pool, null, null); }

  /**
   * @param namespace of the pool. null: its name is unique
   * @param wait how long to wait for a free one, for a patch to serve and for a reset. null: 10 minutes
   */
  public static Env take(String pool, String namespace, Duration wait) {
    Program p = Program.get();
    Map<String, Object> q = waits(wait);
    q.put("call", "take");
    q.put("pool", pool);
    q.put("namespace", namespace);
    return new Env(p, wait, p.ask(q));
  }

  private static Map<String, Object> waits(Duration wait) {
    Map<String, Object> q = new HashMap<>();
    if (wait != null) q.put("wait", Math.max(1, wait.toSeconds()) + "s");
    return q;
  }

  private Map<?, ?> ask(String call, Map<String, Object> q) {
    q.put("call", call);
    q.put("env", namespace());
    return program.ask(q);
  }

  /** Such as /test/shop-1. */
  public String namespace() { return Program.text(is, "env"); }

  public String name() { return Program.text(is, "name"); }

  /** The commit from which its files come. */
  public String commit() { return Program.text(is, "commit"); }

  /**
   * Lays other values over an object, and waits until it serves with them. A path is one of {@code kermanich patch},
   * such as image or env.MODE. null takes a field away.
   */
  public void patch(String object, Map<String, ?> set) {
    Map<String, Object> q = waits(wait);
    q.put("object", object);
    q.put("set", set);
    ask("patch", q);
  }

  /** Where this test reaches a service or a database there. */
  public InetSocketAddress address(String object) { return address(object, 0); }

  /** For an object with several ports. */
  public InetSocketAddress address(String object, int port) {
    Map<String, Object> q = new HashMap<>();
    q.put("object", object);
    if (port != 0) q.put("port", port);
    Map<?, ?> at = ask("address", q);
    return new InetSocketAddress(Program.text(at, "host"), ((Long) at.get("port")).intValue());
  }

  /** The value that the programs there get. */
  public String secret(String object, String key) {
    return Program.text(ask("secret", new HashMap<>(Map.of("object", object, "key", key))), "value");
  }

  /** The last lines of its programs, for the report of a test that failed. */
  public String logs(String object) {
    return Program.text(ask("logs", new HashMap<>(Map.of("object", object))), "text");
  }

  /** As it was when it was taken: disks, files and patches. Between two tests of one class. */
  public void reset() { ask("reset", waits(wait)); }

  /** Gives it back. Twice does no harm. */
  public void give() { ask("give", new HashMap<>()); }

  @Override
  public void close() { give(); }
}
