package io.github.kermanich.env;

import java.io.BufferedReader;
import java.io.BufferedWriter;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.OutputStreamWriter;
import java.io.Writer;
import java.nio.charset.StandardCharsets;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.CompletionException;

/** `kermanich env serve`. Its input is the claim: it ends with this process, whatever happens. */
final class Program {
  private static final long PROTOCOL = 1;
  private static Program one;

  private final Writer to;
  private final Map<Long, CompletableFuture<Object>> waiting = new HashMap<>();
  private long last;
  private boolean gone;

  /** One for all environments of this process. */
  static synchronized Program get() {
    if (one != null && !one.isGone()) return one;
    Program p = new Program();
    Map<?, ?> hello = p.ask(Map.of("call", "hello"));
    if (!Long.valueOf(PROTOCOL).equals(hello.get("protocol"))) {
      throw new KermanichException("OtherVersion", "kermanich " + hello.get("version") + " speaks another version of this protocol",
          "take a library and a program of the same release");
    }
    one = p;
    return p;
  }

  private Program() {
    String name = System.getProperty("kermanich.program", System.getenv().getOrDefault("KERMANICH_PROGRAM", "kermanich"));
    Process c;
    try {
      c = new ProcessBuilder(name, "env", "serve").redirectError(ProcessBuilder.Redirect.INHERIT).start();
    } catch (IOException e) {
      throw new KermanichException("NoProgram", name + " does not start: " + e.getMessage(),
          "install kermanich, or name it in KERMANICH_PROGRAM");
    }
    to = new BufferedWriter(new OutputStreamWriter(c.getOutputStream(), StandardCharsets.UTF_8));
    BufferedReader from = new BufferedReader(new InputStreamReader(c.getInputStream(), StandardCharsets.UTF_8));
    Thread t = new Thread(() -> read(from), "kermanich");
    // It keeps no process alive.
    t.setDaemon(true);
    t.start();
  }

  private void read(BufferedReader from) {
    try {
      for (String line = from.readLine(); line != null; line = from.readLine()) answered(line);
    } catch (IOException e) {
      // The same as the end.
    }
    synchronized (this) {
      gone = true;
      waiting.values().forEach(w -> w.completeExceptionally(ended()));
      waiting.clear();
    }
  }

  private void answered(String line) {
    Map<?, ?> a;
    CompletableFuture<Object> who;
    try {
      a = (Map<?, ?>) Json.read(line);
      synchronized (this) {
        who = waiting.remove(a.get("id"));
      }
    } catch (IllegalArgumentException | ClassCastException e) {
      return;
    }
    if (who == null) return;
    if (a.get("error") instanceof Map<?, ?> e) {
      who.completeExceptionally(new KermanichException(text(e, "code"), text(e, "text"), text(e, "fix")));
    } else {
      who.complete(a.get("is"));
    }
  }

  private synchronized boolean isGone() { return gone; }

  private static KermanichException ended() {
    return new KermanichException("Gone", "`kermanich env serve` has ended", "see what it wrote above");
  }

  static String text(Map<?, ?> m, String key) { return m.get(key) instanceof String s ? s : ""; }

  Map<?, ?> ask(Map<String, ?> question) {
    CompletableFuture<Object> answer = new CompletableFuture<>();
    Map<String, Object> q = new LinkedHashMap<>(question);
    synchronized (this) {
      if (gone) throw ended();
      q.put("id", ++last);
      String line = Json.write(q);
      waiting.put(last, answer);
      try {
        to.write(line + "\n");
        to.flush();
      } catch (IOException e) {
        waiting.remove(last);
        throw ended();
      }
    }
    try {
      return (Map<?, ?>) answer.join();
    } catch (CompletionException e) {
      if (e.getCause() instanceof KermanichException k) throw new KermanichException(k.code(), k.text(), k.fix());
      throw e;
    }
  }
}
