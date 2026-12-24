package io.github.kermanich.env;

/** What went wrong, and what to do. The code stays the same in all releases and languages. */
public final class KermanichException extends RuntimeException {
  private static final long serialVersionUID = 1;
  private final String code;
  private final String text;
  private final String fix;

  KermanichException(String code, String text, String fix) {
    super(text + " (" + code + ")" + (fix.isEmpty() ? "" : "\n  next: " + fix));
    this.code = code;
    this.text = text;
    this.fix = fix;
  }

  /** Such as NoEnvironment: none was free in time. */
  public String code() { return code; }

  public String text() { return text; }

  /** What to do next. May be empty. */
  public String fix() { return fix; }
}
