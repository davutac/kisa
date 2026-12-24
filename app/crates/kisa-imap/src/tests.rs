//! Sessions against a scripted server that speaks the protocol over an in-memory stream, or over
//! TLS on this computer. No test reaches a real mail server.

mod closing;
mod connecting;
mod expunging;
mod fetching;
mod hostile;
mod log;
mod roles;
mod server;
mod status;
mod storing;
mod uid_validity;
mod watching;
