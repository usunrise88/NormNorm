//! Normalization rules. Each rule is a method on `Engine` that either claims a span of the
//! input (writing its replacement through `Engine::emit`) or returns `None` and changes nothing.

mod datetime;
mod latin;
mod misc;
mod number;
mod phone;
mod word;
