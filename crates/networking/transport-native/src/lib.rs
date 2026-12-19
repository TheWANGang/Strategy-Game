//! Native backend for the `transport` abstraction.
//!
//! This crate is the shim between the native `webrtc` stack, a native
//! WebSocket client, and the traits in `transport`. `mesh` never depends on
//! this crate; the native app constructs the backend and hands it over.
//!
//! The shim is not implemented yet. The public surface will be a type that
//! implements [`transport::Transport`].
