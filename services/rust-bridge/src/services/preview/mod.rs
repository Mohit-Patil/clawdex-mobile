//! Shows a web page of this computer on the phone, through a port of its own.

mod discovery;
mod proxy;
mod rewrite;
mod session;
mod shell;
#[cfg(test)]
mod tests;

pub(crate) use proxy::preview_entry_handler;
pub(crate) use session::*;
