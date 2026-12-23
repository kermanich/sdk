//! Whether an installation is one for tests. `kermanich setup --test` chooses it, and nothing changes it later.
//! It stands in several places that no single hand can write, and only if all of them say "test" does it count:
//! `core/spec15-test-environments.md`, section 3.
use kermanich_model::Value;
use serde::{Deserialize, Serialize};

pub const TEST: &str = "test";
/// How the identity in the store of a test installation begins. No other one begins so: they begin with an ID.
pub const IDENTITY: &str = "test-";

/// What one of the places says.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Says {
    Test,
    #[default]
    Production,
    /// Counts like production everywhere. The text is for people.
    Unclear(String),
}
impl Says {
    pub fn is_test(&self) -> bool {
        *self == Says::Test
    }
    /// `installation.yaml`. A file from before this field is one of production.
    pub fn of_file(v: &Value) -> Says {
        match v.get("mode") {
            None | Some(Value::Null) => Says::Production,
            Some(m) => Says::of_word(m.as_text().unwrap_or("something that is no text")),
        }
    }
    /// How machines say it. Empty: production, or an agent that does not know the word yet.
    pub fn of_word(w: &str) -> Says {
        match w {
            "" => Says::Production,
            TEST => Says::Test,
            other => Says::Unclear(format!("`mode` is `{other}`, and only `{TEST}` is known")),
        }
    }
    pub fn of_identity(i: Option<&str>) -> Says {
        match i {
            Some(i) if i.starts_with(IDENTITY) => Says::Test,
            Some(_) => Says::Production,
            None => Says::Unclear("the store has no identity yet".into()),
        }
    }
    pub fn word(&self) -> &'static str {
        if self.is_test() { TEST } else { "" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_one_word_means_test() {
        let file = |v: Value| Says::of_file(&Value::map([("installation", "lab".into()), ("mode", v)]));
        assert_eq!(Says::of_file(&Value::map([("installation", "lab".into())])), Says::Production);
        assert_eq!(file("test".into()), Says::Test);
        for odd in
            [Value::from("Test"), "production".into(), "test ".into(), Value::Bool(true), Value::Int(1)]
        {
            assert!(matches!(file(odd.clone()), Says::Unclear(_)), "{odd:?}");
        }
        assert_eq!(Says::of_identity(Some("test-01-02")), Says::Test);
        assert_eq!(Says::of_identity(Some("01-02")), Says::Production);
        assert!(!Says::of_identity(None).is_test());
    }
}
