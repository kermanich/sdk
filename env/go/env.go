// Package env gives each test an environment of its own, from a pool of kermanich.
//
//	e, err := env.Take(ctx, "shop", env.Options{})
//	if err != nil {
//		t.Fatal(err)
//	}
//	defer e.Give()
//	web, err := e.Address(ctx, "Service/web", 0) // 127.0.0.1:50123
//
// The program kermanich does the work, signed in to an installation for tests. This package only talks to
// `kermanich env serve`. Its input is the claim: everything goes back as soon as this process ends.
package env

import (
	"bufio"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"os"
	"os/exec"
	"strconv"
	"sync"
	"time"
)

const protocol = 1

// Error says what went wrong, and what to do. Code stays the same in all releases and languages.
type Error struct {
	Code string `json:"code"`
	Text string `json:"text"`
	Fix  string `json:"fix"`
}

func (e *Error) Error() string {
	if e.Fix == "" {
		return fmt.Sprintf("%s (%s)", e.Text, e.Code)
	}
	return fmt.Sprintf("%s (%s)\n  next: %s", e.Text, e.Code, e.Fix)
}

// CodeOf is the code of an error of this package, or empty.
func CodeOf(err error) string {
	var e *Error
	if errors.As(err, &e) {
		return e.Code
	}
	return ""
}

type fields map[string]any
type answer struct {
	ID    uint64          `json:"id"`
	Is    json.RawMessage `json:"is"`
	Error *Error          `json:"error"`
}

// program is `kermanich env serve`.
type program struct {
	in      io.WriteCloser
	writing sync.Mutex
	m       sync.Mutex
	last    uint64
	waiting map[uint64]chan answer
	gone    bool
}

var (
	one     *program
	oneLock sync.Mutex
)

var errGone = &Error{"Gone", "`kermanich env serve` has ended", "see what it wrote above"}

// get gives the one program for all environments of this process.
func get(ctx context.Context) (*program, error) {
	oneLock.Lock()
	defer oneLock.Unlock()
	if one != nil && !one.isGone() {
		return one, nil
	}
	p, err := start()
	if err != nil {
		return nil, err
	}
	var hello struct {
		Protocol int    `json:"protocol"`
		Version  string `json:"version"`
	}
	if err := p.ask(ctx, fields{"call": "hello"}, &hello); err != nil {
		p.in.Close()
		return nil, err
	}
	if hello.Protocol != protocol {
		p.in.Close()
		return nil, &Error{"OtherVersion", "kermanich " + hello.Version + " speaks another version of this protocol", "take a library and a program of the same release"}
	}
	one = p
	return p, nil
}

func start() (*program, error) {
	name := os.Getenv("KERMANICH_PROGRAM")
	if name == "" {
		name = "kermanich"
	}
	c := exec.Command(name, "env", "serve")
	c.Stderr = os.Stderr
	in, err := c.StdinPipe()
	if err != nil {
		return nil, err
	}
	out, err := c.StdoutPipe()
	if err != nil {
		return nil, err
	}
	if err := c.Start(); err != nil {
		return nil, &Error{"NoProgram", fmt.Sprintf("%s does not start: %v", name, err), "install kermanich, or name it in KERMANICH_PROGRAM"}
	}
	p := &program{in: in, waiting: map[uint64]chan answer{}}
	go func() {
		r := bufio.NewReader(out)
		for {
			line, err := r.ReadBytes('\n')
			if err != nil {
				break
			}
			var a answer
			if json.Unmarshal(line, &a) != nil {
				continue
			}
			p.m.Lock()
			who := p.waiting[a.ID]
			delete(p.waiting, a.ID)
			p.m.Unlock()
			if who != nil {
				who <- a
			}
		}
		p.m.Lock()
		p.gone = true
		for _, who := range p.waiting {
			close(who)
		}
		p.waiting = nil
		p.m.Unlock()
		_ = c.Wait()
	}()
	return p, nil
}

func (p *program) isGone() bool {
	p.m.Lock()
	defer p.m.Unlock()
	return p.gone
}

func (p *program) ask(ctx context.Context, q fields, is any) error {
	who := make(chan answer, 1)
	p.m.Lock()
	if p.gone {
		p.m.Unlock()
		return errGone
	}
	p.last++
	id := p.last
	p.waiting[id] = who
	p.m.Unlock()
	q["id"] = id
	line, err := json.Marshal(q)
	if err != nil {
		p.forget(id)
		return err
	}
	p.writing.Lock()
	_, err = p.in.Write(append(line, '\n'))
	p.writing.Unlock()
	if err != nil {
		p.forget(id)
		return errGone
	}
	select {
	case a, ok := <-who:
		switch {
		case !ok:
			return errGone
		case a.Error != nil:
			return a.Error
		case is == nil:
			return nil
		}
		return json.Unmarshal(a.Is, is)
	case <-ctx.Done():
		p.forget(id)
		return ctx.Err()
	}
}

func (p *program) forget(id uint64) {
	p.m.Lock()
	delete(p.waiting, id)
	p.m.Unlock()
}

// Options say how to take one.
type Options struct {
	// Namespace of the pool. Not needed when its name is unique.
	Namespace string
	// Wait for a free one, for a patch to serve and for a reset. Default: 10 minutes.
	Wait time.Duration
}

func (o Options) wait(q fields) fields {
	if o.Wait > 0 {
		q["wait"] = fmt.Sprintf("%ds", max(1, int(o.Wait.Seconds())))
	}
	return q
}

// Env belongs to this test alone, until Give.
type Env struct {
	// Namespace, such as /test/shop-1.
	Namespace string `json:"env"`
	Name      string `json:"name"`
	// Commit from which its files come.
	Commit string `json:"commit"`
	p      *program
	o      Options
}

// Take takes an environment from this pool, and waits until one is free.
func Take(ctx context.Context, pool string, o Options) (*Env, error) {
	p, err := get(ctx)
	if err != nil {
		return nil, err
	}
	q := o.wait(fields{"call": "take", "pool": pool})
	if o.Namespace != "" {
		q["namespace"] = o.Namespace
	}
	// Nobody would give back one that comes after the caller has gone away. So the answer is waited for in any case.
	e := &Env{p: p, o: o}
	done := make(chan error, 1)
	go func() { done <- p.ask(context.Background(), q, e) }()
	select {
	case err := <-done:
		if err != nil {
			return nil, err
		}
		return e, nil
	case <-ctx.Done():
		go func() {
			if <-done == nil {
				_ = e.Give()
			}
		}()
		return nil, ctx.Err()
	}
}

// Set is a list of fields with their new values, such as {"image": "…", "env.MODE": "test"}. nil takes a field away.
type Set map[string]any

// Patch lays other values over an object, and waits until it serves with them.
func (e *Env) Patch(ctx context.Context, object string, set Set) error {
	return e.p.ask(ctx, e.o.wait(fields{"call": "patch", "env": e.Namespace, "object": object, "set": set}), nil)
}

// Address is where this test reaches a service or a database there. port is 0, unless it has several.
func (e *Env) Address(ctx context.Context, object string, port int) (string, error) {
	q := fields{"call": "address", "env": e.Namespace, "object": object}
	if port != 0 {
		q["port"] = port
	}
	var at struct {
		Host string `json:"host"`
		Port int    `json:"port"`
	}
	if err := e.p.ask(ctx, q, &at); err != nil {
		return "", err
	}
	return net.JoinHostPort(at.Host, strconv.Itoa(at.Port)), nil
}

// Secret is the value that the programs there get.
func (e *Env) Secret(ctx context.Context, object, key string) (string, error) {
	var is struct {
		Value string `json:"value"`
	}
	err := e.p.ask(ctx, fields{"call": "secret", "env": e.Namespace, "object": object, "key": key}, &is)
	return is.Value, err
}

// Logs are the last lines of its programs, for the report of a test that failed.
func (e *Env) Logs(ctx context.Context, object string) (string, error) {
	var is struct {
		Text string `json:"text"`
	}
	err := e.p.ask(ctx, fields{"call": "logs", "env": e.Namespace, "object": object}, &is)
	return is.Text, err
}

// Reset makes it as it was when it was taken: disks, files and patches. Between two tests of one file.
func (e *Env) Reset(ctx context.Context) error {
	return e.p.ask(ctx, e.o.wait(fields{"call": "reset", "env": e.Namespace}), nil)
}

// Give gives it back. Twice does no harm.
func (e *Env) Give() error {
	return e.p.ask(context.Background(), fields{"call": "give", "env": e.Namespace}, nil)
}
