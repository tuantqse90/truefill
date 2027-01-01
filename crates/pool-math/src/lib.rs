//! What the order book simulator reads of its venue crate, and nothing else. See Cargo.toml.

/// The two limits and the unit `clmm::math` takes from here, as they stand in the original.
pub mod univ4 {
    pub const PIPS_DENOMINATOR: u32 = 1_000_000;
    pub const MIN_TICK: i32 = -887_272;
    pub const MAX_TICK: i32 = 887_272;
}

pub mod clmm {
    /// An exact copy: do not edit, not even to format it. Parts of it are only used by code that is not here.
    #[allow(dead_code)]
    pub mod math;
}
