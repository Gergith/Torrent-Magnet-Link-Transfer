//! Everything Torrent Link Relay does apart from its window: pairing, discovery on the
//! home network, encrypted transfer, the queue, and handing links to the
//! torrent app. It has no GUI dependency, so a headless server can reuse it.

pub mod discovery;
pub mod engine;
pub mod intake;
pub mod link;
pub mod opener;
pub mod secure;
pub mod store;
mod wire;

pub use engine::{Engine, Snapshot};
pub use intake::Intake;
pub use link::Link;
pub use opener::{App, DefaultAppOpener, OpenTarget, Opener, WatchFolder};
pub use store::{Item, Kind, Role, Status};
