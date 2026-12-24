//! Against `sdk/env/fake`, which says what `sdk/env/talk.jsonl` says. The real program is tested with the same file.
use kermanich_env::{Options, take, take_with};
use std::time::Duration;

/// One test, because the process has one program.
#[test]
fn it_says_and_understands_what_the_program_does() {
    // SAFETY: nothing else runs here yet.
    unsafe {
        std::env::set_var("KERMANICH_PROGRAM", concat!(env!("CARGO_MANIFEST_DIR"), "/no-such-program"));
    }
    assert_eq!(take("shop").err().unwrap().code, "NoProgram");
    unsafe {
        std::env::set_var("KERMANICH_PROGRAM", concat!(env!("CARGO_MANIFEST_DIR"), "/../../env/fake"));
    }
    let o = Options { wait: Some(Duration::from_secs(5)), ..Options::default() };
    let e = take_with("shop", o).unwrap();
    assert_eq!((&*e.namespace, &*e.name, &*e.commit), ("/test/shop-1", "shop-1", "c"));
    e.patch("Service/web", &[("copies", 2.into()), ("env.LOG", "debug".into())]).unwrap();
    let f = e.patch("Service/web", &[("wrong", 1.into())]).unwrap_err();
    assert_eq!((&*f.code, &*f.text), ("BadSpec", "there is no field wrong"));
    assert_eq!(e.address("Service/web").unwrap().to_string(), "127.0.0.1:8080");
    assert_eq!(e.secret("Secret/word", "word").unwrap(), "open sesame");
    assert_eq!(e.logs("Service/web").unwrap(), "it began\n");
    e.reset().unwrap();
    // Two questions at once, and the second one is answered first.
    let (one, two) = std::thread::scope(|s| {
        let a = s.spawn(|| e.address_of("Service/web", Some(1)).unwrap().port());
        let b = s.spawn(|| e.address_of("Service/web", Some(2)).unwrap().port());
        (a.join().unwrap(), b.join().unwrap())
    });
    assert_eq!((one, two), (1, 2));
    e.give().unwrap();
    // It ends, and nobody waits for ever.
    let e = take("shop").unwrap();
    assert_eq!(e.logs("Service/ends-you").unwrap_err().code, "Gone");
}
