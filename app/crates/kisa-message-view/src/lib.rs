//! What Kisa and its message view say to each other, and where a message may go.
//!
//! On Linux a message is drawn by a program of its own, the binary of this crate. Rune cannot host
//! another toolkit's view there, and Kisa has to start, and say what is missing, on a system without
//! WebKitGTK.
//!
//! The program is given documents and input on its standard input and answers on its standard output.
//! It never sees anything but the messages on screen: no account, no credential, no database.

#[cfg(target_os = "linux")]
pub mod fence;
pub mod navigation;
pub mod protocol;
