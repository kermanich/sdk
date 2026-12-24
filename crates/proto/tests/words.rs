//! Every variant that is new since the last push needs a higher `FORMAT`: see `kermanich_proto::words`.
use kermanich_proto::{each_message, sample, words::messages};
use std::collections::BTreeSet;

#[test]
fn a_new_word_needs_a_new_format() {
    let mut all = BTreeSet::new();
    fn add<T: serde::de::DeserializeOwned>(all: &mut BTreeSet<String>, name: &str) {
        let variants = sample::words::<T>().into_iter().filter(|w| !w.contains('.'));
        all.extend(variants.map(|w| format!("{name} {w}")));
    }
    each_message!(add, &mut all);
    messages().check(&all);
}
