package env

import (
	"context"
	"path/filepath"
	"testing"
	"time"
)

// Against ../fake, which says what ../talk.jsonl says. The real program is tested with the same file.
func TestItSaysAndUnderstandsWhatTheProgramDoes(t *testing.T) {
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	fake, _ := filepath.Abs("../fake")
	t.Setenv("KERMANICH_PROGRAM", fake+"-is-not-there")
	if _, err := Take(ctx, "shop", Options{}); CodeOf(err) != "NoProgram" {
		t.Fatal(err)
	}
	t.Setenv("KERMANICH_PROGRAM", fake)
	good := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	e, err := Take(ctx, "shop", Options{Wait: 5 * time.Second})
	good(err)
	if e.Namespace != "/test/shop-1" || e.Name != "shop-1" || e.Commit != "c" {
		t.Fatalf("%+v", e)
	}
	good(e.Patch(ctx, "Service/web", Set{"copies": 2, "env.LOG": "debug"}))
	if err := e.Patch(ctx, "Service/web", Set{"wrong": 1}); CodeOf(err) != "BadSpec" {
		t.Fatal(err)
	}
	is := func(want string) func(string, error) {
		return func(got string, err error) {
			t.Helper()
			good(err)
			if got != want {
				t.Fatalf("%q, not %q", got, want)
			}
		}
	}
	is("127.0.0.1:8080")(e.Address(ctx, "Service/web", 0))
	is("open sesame")(e.Secret(ctx, "Secret/word", "word"))
	is("it began\n")(e.Logs(ctx, "Service/web"))
	good(e.Reset(ctx))
	// Two questions at once, and the second one is answered first.
	other := make(chan string)
	go func() {
		at, _ := e.Address(ctx, "Service/web", 1)
		other <- at
	}()
	is("127.0.0.1:2")(e.Address(ctx, "Service/web", 2))
	if at := <-other; at != "127.0.0.1:1" {
		t.Fatal(at)
	}
	good(e.Give())
	good(e.Give())
	if _, err := e.Logs(ctx, "Service/ends-you"); CodeOf(err) != "Gone" {
		t.Fatal(err)
	}
	e, err = Take(ctx, "shop", Options{})
	good(err)
	good(e.Give())
	over, stop := context.WithCancel(ctx)
	stop()
	if _, err := Take(over, "shop", Options{}); err != context.Canceled {
		t.Fatal(err)
	}
}
