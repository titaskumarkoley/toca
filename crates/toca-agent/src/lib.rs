//! The pilot: look, plan, act, check. `pilot` is the flight loop, `reflex` answers simple
//! requests without a model, `settle` waits for the screen, `logbook` records.
#![forbid(unsafe_code)]

pub mod logbook;
pub mod pilot;
pub mod reflex;
pub mod settle;

pub use logbook::Logbook;
pub use pilot::{
    Budget, FlightEvent, FlightOptions, FlightReport, Operator, Outcome, TierPolicy, Verdict, fly,
};
pub use toca_safety::{PhysicalApproval, Policy, ReviewRequest};
