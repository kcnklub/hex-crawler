//! Headless playtesting: play many seeded games with a policy in the explorer's seat, audit
//! every step, and report outcomes.

pub mod invariant;
pub mod policy;

pub use invariant::Violation;
pub use policy::Decision;
