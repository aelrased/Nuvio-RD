//! Per-language translation tables for the GTK4 shell.
//!
//! Each file is a sorted list of `(key, translation)` pairs: keys are the Arabic UI source
//! strings (plus the short navigation keys used by `tr`). Lookup is a binary search.

pub mod pt;
pub mod pt_pt;
pub mod ar;
pub mod bn;
pub mod bg;
pub mod hr;
pub mod cs;
pub mod nl;
pub mod en;
pub mod fr;
pub mod de;
pub mod el;
pub mod he;
pub mod hu;
pub mod id;
pub mod it;
pub mod pl;
pub mod ro;
pub mod ru;
pub mod sk;
pub mod es;
pub mod ta;
pub mod tr;
pub mod uk;
pub mod ur;
pub mod nb;
pub mod ja;
pub mod vi;
pub mod zh;
