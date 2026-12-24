package io.github.kermanich.env;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/** As much JSON as the lines of `kermanich env serve` need, so that a test gets no other library through this one. */
final class Json {
  private final String s;
  private int at;

  private Json(String s) { this.s = s; }

  /** Map, List, String, Double, Long, Boolean or null. */
  static Object read(String s) {
    Json j = new Json(s);
    Object v = j.value();
    j.space();
    if (j.at != s.length()) throw j.odd();
    return v;
  }

  static String write(Object v) {
    StringBuilder b = new StringBuilder();
    write(v, b);
    return b.toString();
  }

  private static void write(Object v, StringBuilder b) {
    if (v instanceof Map<?, ?> m) {
      String before = "{";
      for (Map.Entry<?, ?> e : m.entrySet()) {
        b.append(before);
        text(String.valueOf(e.getKey()), b);
        write(e.getValue(), b.append(':'));
        before = ",";
      }
      b.append(m.isEmpty() ? "{}" : "}");
    } else if (v instanceof Iterable<?> l) {
      b.append('[');
      String before = "";
      for (Object x : l) {
        write(x, b.append(before));
        before = ",";
      }
      b.append(']');
    } else if (v == null || v instanceof Boolean || v instanceof Integer || v instanceof Long || v instanceof Double) {
      b.append(v);
    } else if (v instanceof CharSequence) {
      text(v.toString(), b);
    } else {
      throw new IllegalArgumentException("a value is a text, a number, true, false, null, a List or a Map, and not " + v.getClass());
    }
  }

  private static void text(String s, StringBuilder b) {
    b.append('"');
    for (char c : s.toCharArray()) {
      if (c == '"' || c == '\\') b.append('\\').append(c);
      else if (c < ' ') b.append(String.format("\\u%04x", (int) c));
      else b.append(c);
    }
    b.append('"');
  }

  private IllegalArgumentException odd() { return new IllegalArgumentException("no JSON at " + at); }

  private void space() {
    while (at < s.length() && " \t\r\n".indexOf(s.charAt(at)) >= 0) at++;
  }

  private char next() {
    if (at >= s.length()) throw odd();
    return s.charAt(at++);
  }

  /** The next character that is no space, if it is this one. */
  private boolean is(char c) {
    space();
    boolean yes = at < s.length() && s.charAt(at) == c;
    if (yes) at++;
    return yes;
  }

  private void must(char c) {
    if (!is(c)) throw odd();
  }

  private Object value() {
    if (is('{')) {
      Map<String, Object> m = new LinkedHashMap<>();
      if (is('}')) return m;
      do {
        must('"');
        String k = text();
        must(':');
        m.put(k, value());
      } while (is(','));
      must('}');
      return m;
    }
    if (is('[')) {
      List<Object> l = new ArrayList<>();
      if (is(']')) return l;
      do l.add(value()); while (is(','));
      must(']');
      return l;
    }
    if (is('"')) return text();
    int from = at;
    while (at < s.length() && ",]} \t\r\n".indexOf(s.charAt(at)) < 0) at++;
    String w = s.substring(from, at);
    switch (w) {
      case "true": return true;
      case "false": return false;
      case "null": return null;
      default:
        try {
          return Long.valueOf(w);
        } catch (NumberFormatException e) {
          return Double.valueOf(w);
        }
    }
  }

  private String text() {
    StringBuilder b = new StringBuilder();
    for (char c = next(); c != '"'; c = next()) {
      if (c != '\\') {
        b.append(c);
        continue;
      }
      char e = next();
      int known = "\"\\/bfnrt".indexOf(e);
      if (known >= 0) {
        b.append("\"\\/\b\f\n\r\t".charAt(known));
      } else if (e == 'u' && at + 4 <= s.length()) {
        b.append((char) Integer.parseInt(s.substring(at, at + 4), 16));
        at += 4;
      } else {
        throw odd();
      }
    }
    return b.toString();
  }
}
