//! Time, also in a browser, where the page has the clock.

#[cfg(not(target_arch = "wasm32"))]
pub use std::{thread::sleep, time::Instant};

#[cfg(target_arch = "wasm32")]
pub use crate::web::{sleep, Instant};
