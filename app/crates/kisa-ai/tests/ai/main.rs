//! Runs small shell scripts in place of the real tools, and a server on this computer in place of
//! OpenCode's service. No real tool is ever started: the scripts' folder is the whole `PATH`.

#![cfg(unix)]

mod categorization;
mod generation;
mod mail_privacy;
mod processes;
mod styles;
mod support;
