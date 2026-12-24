package io.github.kermanich.env;

import java.time.Duration;
import java.util.List;
import java.util.Map;
import java.util.concurrent.CompletableFuture;

/** Against ../fake, which says what ../talk.jsonl says. The real program is tested with the same file. */
public final class Talk {
  static void is(Object got, Object want) {
    if (!want.equals(got)) throw new AssertionError(got + ", not " + want);
  }

  static void fails(String code, Runnable r) {
    try {
      r.run();
    } catch (KermanichException e) {
      is(e.code(), code);
      return;
    }
    throw new AssertionError("no " + code);
  }

  public static void main(String[] a) {
    Object all = Json.read("{\"a\\u00e9\\n\\\"\": [1, -2.5, true, null, {}, []], \"b\": \"\\\\\"}");
    is(Json.read(Json.write(all)), all);
    is(((Map<?, ?>) all).get("a\u00e9\n\"").toString(), "[1, -2.5, true, null, {}, []]");
    for (String bad : List.of("", "{", "[1,]", "{\"a\" 1}", "\"a", "1 2")) {
      try {
        Json.read(bad);
      } catch (IllegalArgumentException e) {
        continue;
      }
      throw new AssertionError("this is no JSON: " + bad);
    }

    System.setProperty("kermanich.program", a[0] + "-is-not-there");
    fails("NoProgram", () -> Env.take("shop"));
    System.setProperty("kermanich.program", a[0]);
    Env env = Env.take("shop", null, Duration.ofSeconds(5));
    is(env.namespace() + " " + env.name() + " " + env.commit(), "/test/shop-1 shop-1 c");
    env.patch("Service/web", Map.of("copies", 2, "env.LOG", "debug"));
    fails("BadSpec", () -> env.patch("Service/web", Map.of("wrong", 1)));
    is(env.address("Service/web").getPort(), 8080);
    is(env.secret("Secret/word", "word"), "open sesame");
    is(env.logs("Service/web"), "it began\n");
    env.reset();
    // Two questions at once, and the second one is answered first.
    var one = CompletableFuture.supplyAsync(() -> env.address("Service/web", 1).getPort());
    is(env.address("Service/web", 2).getPort(), 2);
    is(one.join(), 1);
    env.give();
    env.close();
    fails("Gone", () -> env.logs("Service/ends-you"));
    // The next one gets a new program. Nobody gives this one back, and the process ends all the same.
    is(Env.take("shop").name(), "shop-1");
    System.out.println("ok");
  }
}
