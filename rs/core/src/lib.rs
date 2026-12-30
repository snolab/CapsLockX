pub mod acc_model;
#[cfg(test)]
mod acc_model_test;
pub mod access;
pub mod agent;
pub mod audio_capture;
pub mod bindings;
pub mod calls;
pub mod cloud_stt;
#[cfg(not(target_arch = "wasm32"))]
pub mod control;
#[cfg(not(target_arch = "wasm32"))]
pub mod effects;
pub mod engine;
#[cfg(test)]
mod engine_test;
pub mod excerpt;
pub mod hit;
#[cfg(not(target_arch = "wasm32"))]
pub mod hold;
pub mod hotstring;
pub mod human;
pub mod rhythm;
pub mod js;
pub mod key_code;
pub mod llm_client;
pub mod local_gguf;
pub mod local_llm;
#[cfg(feature = "stt")]
pub mod local_sherpa;
#[cfg(feature = "stt")]
pub mod local_whisper;
pub mod modules;
pub mod on_time;
pub mod pages;
pub mod platform;
pub mod programs;
#[cfg(not(target_arch = "wasm32"))]
pub mod plugin;
#[cfg(not(target_arch = "wasm32"))]
pub mod script;
pub mod state;
pub mod stt_corrector;
pub mod task_manager;
pub mod tts;

#[cfg(test)]
pub mod test_platform;

pub use engine::{ClxEngine, CoreResponse};
pub use key_code::{KeyCode, Modifiers};
pub use platform::Platform;
pub use state::{ClxConfig, ClxState, SpeedConfig};
