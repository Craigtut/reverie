//! Reverie's node over device links, shared by the desktop and mobile apps:
//! saved pairings on disk, the device key, the pairing controller the
//! WebView drives, and viewer terminals. Each app wraps these in its own
//! commands. No Tauri, workspace, PTY or speech code lives here.
mod device_views;
pub use device_views::PeerSnapshot;
pub mod installation;
pub mod pairing;
pub mod previews;
pub mod private_files;
pub mod qr;
pub mod routes;
pub mod store;
pub mod terminal;

pub use installation::{Installation, KeyStore, Local, Opened, Recovery, machine_id};
pub use pairing::Pairing;
pub use routes::SavedRoutes;
