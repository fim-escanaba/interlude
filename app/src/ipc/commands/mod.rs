//! Commands the frontend calls (`command(name, args)` in `web/src/lib/ipc.ts`).
//! Keep these thin: read the state, call into a plain-Rust module, return.

pub mod ads;
pub mod app;
pub mod audio;
pub mod control;
pub mod ducking;
pub mod mixer;
pub mod plays;
pub mod schedule;
