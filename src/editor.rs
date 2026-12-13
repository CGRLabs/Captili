//! Annotation editor.
//!
//! Nothing is left here. The maths moved to `captili-image` and the window wiring
//! to `captili-editor`, both of which build on any OS — which is what let the
//! Linux shell open an editor at all. This module survives as the name the rest
//! of the app already uses, so `use editor::{…}` call sites did not have to
//! change when the code moved out from under them.
//!
//! `captili_editor` itself re-exports `captili_image`, so the geometry, the
//! compositing and the window callbacks all arrive through this one line.
pub use captili_editor::*;
