//! The messages that kermanich programs send each other, and the framing that carries them.
pub mod approval;
pub mod backup;
pub mod care;
#[cfg(feature = "cases")]
pub mod cases;
pub mod change;
pub mod ci;
pub mod client;
pub mod cloud;
pub mod cluster;
pub mod disk;
pub mod engine;
pub mod env;
pub mod exchange;
pub mod health;
pub mod join;
pub mod look;
pub mod mode;
pub mod network;
pub mod node;
pub mod numbers;
pub mod proof;
#[cfg(feature = "sample")]
pub mod sample;
pub mod secrets;
pub mod signin;
pub mod tls;
pub mod version;
pub mod web;
pub mod wire;
pub mod words;

use serde::{Deserialize, Serialize};

/// Every error a program gives another: a fixed code, one sentence, and a fix when we know one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{text}")]
pub struct Fault {
    pub code: String,
    pub text: String,
    #[serde(default)]
    pub fix: String,
}
impl Fault {
    pub fn new(code: &str, text: impl Into<String>) -> Fault {
        Fault { code: code.into(), text: text.into(), fix: String::new() }
    }
    pub fn fix(mut self, fix: impl Into<String>) -> Fault {
        self.fix = fix.into();
        self
    }
}

pub type BoxFuture<'a, T> = std::pin::Pin<Box<dyn Future<Output = T> + Send + 'a>>;
